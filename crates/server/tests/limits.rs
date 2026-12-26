//! Who can have an account, how often someone can guess, and what the owner of a server can do.

mod common;

use std::{
    io::{Read, Write},
    net::TcpStream,
    process::{Command, Output},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use common::{TestServer, data, id, proof};
use plainshell_server::{Config, Store};
use plainshell_sync::{Error, Server, protocol::SignUp};

const MINUTE: u64 = 60;
const DAY: u64 = 24 * 60 * MINUTE;

/// A server whose clock only moves when told to.
fn with_clock(change: impl FnOnce(&mut Config)) -> (TestServer, Arc<AtomicU64>) {
    let time = Arc::new(AtomicU64::new(1_800_000_000));
    let clock = time.clone();
    let server = TestServer::with(|config| {
        config.clock = Arc::new(move || clock.load(Ordering::SeqCst));
        change(config);
    });
    (server, time)
}

fn invite(server: &TestServer) -> String {
    let store = Store::open(server.data(), server.config.clock.clone()).unwrap();
    store.invite().unwrap()
}

fn create(client: &Server, name: &str, code: Option<&str>) -> Result<String, Error> {
    client.create(name, &proof(1), id(1), code, id(100), &data(b"one"))
}

#[test]
fn a_code_works_once() {
    let (server, _) = with_clock(|_| ());
    let client = server.client();
    let code = invite(&server);
    assert!(matches!(
        create(&client, "anna", None),
        Err(Error::NotInvited)
    ));
    let wrong = create(&client, "anna", Some("aaaaa-aaaaa-aaaaa-aaaaa"));
    assert!(matches!(wrong, Err(Error::NotInvited)));

    // However someone copies it.
    let typed = format!(" {} ", code.to_uppercase().replace('-', " "));
    create(&client, "anna", Some(&typed)).unwrap();
    let again = create(&client, "ben", Some(&code));
    assert!(matches!(again, Err(Error::NotInvited)));

    let second = invite(&server);
    assert_ne!(code, second);
    let taken = create(&client, "anna", Some(&second));
    assert!(matches!(taken, Err(Error::NameTaken)));
    create(&client, "ben", Some(&second)).unwrap();
}

#[test]
fn a_code_expires() {
    let (server, time) = with_clock(|_| ());
    let client = server.client();
    let (one, two) = (invite(&server), invite(&server));
    time.fetch_add(7 * DAY - 1, Ordering::SeqCst);
    create(&client, "anna", Some(&one)).unwrap();
    time.fetch_add(1, Ordering::SeqCst);
    let late = create(&client, "ben", Some(&two));
    assert!(matches!(late, Err(Error::NotInvited)));
}

#[test]
fn nobody_can_join_a_closed_server() {
    let (mut server, _) = with_clock(|_| ());
    let code = invite(&server);
    create(&server.client(), "anna", Some(&code)).unwrap();
    let code = invite(&server);
    server.stop();
    server.config.sign_up = SignUp::Closed;
    server.start();
    let client = server.client();
    assert_eq!(client.about().unwrap().sign_up, SignUp::Closed);
    let refused = create(&client, "ben", Some(&code));
    assert!(matches!(refused, Err(Error::SignUpClosed)));
    client.sign_in("anna", &proof(1), id(2)).unwrap();
}

#[test]
fn an_open_server_has_limits() {
    let (server, time) = with_clock(|config| {
        config.sign_up = SignUp::Open;
        config.max_accounts = 7;
    });
    let client = server.client();
    create(&client, "user-0", None).unwrap();
    // Only accounts count, not tries.
    for _ in 0..10 {
        let taken = create(&client, "user-0", None);
        assert!(matches!(taken, Err(Error::NameTaken)));
    }
    for n in 1..5 {
        create(&client, &format!("user-{n}"), None).unwrap();
    }
    let sixth = create(&client, "user-5", None);
    assert!(matches!(sixth, Err(Error::TooManyTries)));
    time.fetch_add(DAY, Ordering::SeqCst);
    for n in 5..7 {
        create(&client, &format!("user-{n}"), None).unwrap();
    }
    let full = create(&client, "user-7", None);
    assert!(matches!(full, Err(Error::SignUpClosed)));
}

/// Sends a request that the app would never send. Gives the status.
fn raw(server: &TestServer, request: &str, headers: &str, body: &str) -> u16 {
    let address = server.address();
    let mut stream = TcpStream::connect(address.trim_start_matches("http://")).unwrap();
    let length = body.len();
    let text = format!(
        "{request} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: {length}\r\n\
         {headers}\r\n{body}"
    );
    stream.write_all(text.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer.split(' ').nth(1).unwrap().parse().unwrap()
}

fn sign_in_from(server: &TestServer, from: &str, account: &str, n: u8) -> u16 {
    let (proof, device) = (proof(n), id(9));
    let body = format!(r#"{{"account":"{account}","proof":"{proof}","device":"{device}"}}"#);
    let headers = format!("X-Forwarded-For: {from}\r\n");
    raw(server, "POST /v1/sign-in", &headers, &body)
}

#[test]
fn guessing_is_slowed_down() {
    let (server, time) = with_clock(|config| {
        config.sign_up = SignUp::Open;
        config.trust_proxy = true;
    });
    create(&server.client(), "anna", None).unwrap();
    let guess = |from: &str, n| sign_in_from(&server, from, "anna", n);
    for _ in 0..9 {
        assert_eq!(guess("192.0.2.1", 2), 401);
    }
    // Being right neither counts nor starts over.
    assert_eq!(guess("192.0.2.1", 1), 200);
    assert_eq!(guess("192.0.2.1", 2), 401);
    assert_eq!(guess("192.0.2.1", 1), 429);
    // Whatever the visitor claims, the proxy adds the real address at the end.
    assert_eq!(guess("203.0.113.5, 192.0.2.1", 1), 429);
    assert_eq!(guess("192.0.2.1, 203.0.113.5", 1), 200);
    time.fetch_add(15 * MINUTE, Ordering::SeqCst);
    assert_eq!(guess("192.0.2.1", 1), 200);

    // One household has a whole network of these addresses.
    for n in 0..10 {
        assert_eq!(guess(&format!("2001:db8:0:1::{n}"), 2), 401);
    }
    assert_eq!(guess("2001:db8:0:1:ffff::1", 1), 429);
    assert_eq!(guess("2001:db8:0:2::1", 1), 200);

    // Trying one password with many names does not help either.
    for n in 0..50 {
        let name = format!("user-{n}");
        assert_eq!(sign_in_from(&server, "198.51.100.1", &name, 2), 401);
    }
    assert_eq!(guess("198.51.100.1", 1), 429);
}

#[test]
fn a_made_up_address_does_not_help() {
    let (server, _) = with_clock(|config| config.sign_up = SignUp::Open);
    create(&server.client(), "anna", None).unwrap();
    for n in 0..10 {
        let from = format!("192.0.2.{n}");
        assert_eq!(sign_in_from(&server, &from, "anna", 2), 401);
    }
    assert_eq!(sign_in_from(&server, "192.0.2.99", "anna", 1), 429);
}

#[test]
fn a_stolen_computer_cannot_guess_either() {
    let (server, _) = with_clock(|config| config.sign_up = SignUp::Open);
    let client = server.client();
    let token = create(&client, "anna", None).unwrap();
    let change = |n| {
        let new = data(b"new");
        client.change_password(&token, &proof(n), &proof(3), id(100), id(101), &new)
    };
    for _ in 0..5 {
        assert!(matches!(change(2), Err(Error::WrongSignIn)));
        let delete = client.delete_account(&token, &proof(2));
        assert!(matches!(delete, Err(Error::WrongSignIn)));
    }
    assert!(matches!(change(1), Err(Error::TooManyTries)));
    let delete = client.delete_account(&token, &proof(1));
    assert!(matches!(delete, Err(Error::TooManyTries)));
    // Syncing goes on.
    assert_eq!(client.get(&token, id(100)).unwrap(), None);
}

#[test]
fn too_large() {
    let (server, _) = with_clock(|config| {
        config.sign_up = SignUp::Open;
        config.vault_limit = 100_000;
    });
    let client = server.client();
    let token = create(&client, "anna", None).unwrap();
    let put = |length| {
        let mut data = data(b"");
        data.resize(length, 1);
        client.put(&token, id(100), id(101), &data)
    };
    for length in [100_001, 110_000, 500_000] {
        assert!(matches!(put(length), Err(Error::TooLarge)), "{length}");
    }
    put(100_000).unwrap();
    // Messages without a vault have no reason to be long.
    let long = format!(r#"{{"account":"{}"}}"#, "a".repeat(50_000));
    assert_eq!(raw(&server, "POST /v1/start", "", &long), 413);
}

#[test]
fn rubbish() {
    let (server, _) = with_clock(|config| config.sign_up = SignUp::Open);
    let client = server.client();
    let token = create(&client, "anna", None).unwrap();
    for data in [&b""[..], b"TRVAULT\0", &[1; 500]] {
        let put = client.put(&token, id(100), id(101), data);
        assert!(matches!(put, Err(Error::Answer(422))));
        let create = client.create("ben", &proof(1), id(1), None, id(100), data);
        assert!(matches!(create, Err(Error::Answer(422))));
    }
    let post = |path: &str, body: &str| raw(&server, &format!("POST /v1/{path}"), "", body);
    assert_eq!(post("start", r#"{"account":"../x"}"#), 422);
    assert_eq!(post("start", r#"{"account":"anna"}"#), 200);
    for body in [
        "",
        "{",
        r#"{"account":"#,
        "[1]",
        "\u{0}",
        r#"{"account":7}"#,
    ] {
        assert_eq!(post("start", body), 400, "{body}");
    }
    let header = |value: &str| {
        let header = format!("Authorization: {value}\r\n");
        raw(&server, "GET /v1/devices", &header, "")
    };
    for value in ["", "Bearer", "Bearer ", "Bearer ' OR 1=1 --", &token] {
        assert_eq!(header(value), 401, "{value}");
    }
    assert_eq!(header(&format!("Bearer {token}")), 200);
}

fn settings<'a>(pairs: &'a [(&'a str, &'a str)]) -> Result<Config, String> {
    Config::read(|name| {
        let name = name.strip_prefix("PLAINSHELL_SERVER_").unwrap();
        let pair = pairs.iter().find(|(key, _)| *key == name)?;
        Some(pair.1.to_string())
    })
}

#[test]
fn settings_have_usual_values() {
    let usual = settings(&[]).unwrap();
    assert_eq!(usual.listen.to_string(), "127.0.0.1:8470");
    assert_eq!(usual.data.to_str(), Some("data"));
    assert_eq!(usual.sign_up, SignUp::Invitation);
    assert!(!usual.trust_proxy);
    assert_eq!((usual.vault_limit, usual.max_accounts), (5_242_880, 1000));
    let own = settings(&[
        ("LISTEN", "0.0.0.0:80"),
        ("DATA", "/data"),
        ("SIGN_UP", "open"),
        ("TRUST_PROXY", "true"),
        ("VAULT_LIMIT", "1000"),
        ("MAX_ACCOUNTS", "3"),
    ])
    .unwrap();
    assert_eq!(own.listen.to_string(), "0.0.0.0:80");
    assert_eq!(own.data.to_str(), Some("/data"));
    assert_eq!(own.sign_up, SignUp::Open);
    assert!(own.trust_proxy);
    assert_eq!((own.vault_limit, own.max_accounts), (1000, 3));
}

#[test]
fn a_wrong_setting_stops_the_start() {
    let error = |name, value| settings(&[(name, value)]).err().unwrap();
    assert_eq!(
        error("SIGN_UP", "opn"),
        "PLAINSHELL_SERVER_SIGN_UP is \u{201c}opn\u{201d}. Use closed, invitation or open."
    );
    assert_eq!(
        error("TRUST_PROXY", "yes"),
        "PLAINSHELL_SERVER_TRUST_PROXY is \u{201c}yes\u{201d}. Use true or false."
    );
    for (name, value) in [
        ("LISTEN", "8470"),
        ("VAULT_LIMIT", "5 MB"),
        ("MAX_ACCOUNTS", "-1"),
        ("DATA", ""),
    ] {
        assert!(error(name, value).contains(name));
    }
}

/// Runs the program itself.
fn run(server: &TestServer, arguments: &[&str], sign_up: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_plainshell-server"))
        .args(arguments)
        .env("PLAINSHELL_SERVER_DATA", server.data())
        .env("PLAINSHELL_SERVER_SIGN_UP", sign_up)
        .output()
        .unwrap()
}

#[test]
fn commands_of_the_owner() {
    let mut server = TestServer::with(|_| ());
    let output = |arguments: &[&str]| {
        let output = run(&server, arguments, "invitation");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    // While the server runs.
    let code = output(&["invite"]);
    let code = code.lines().next().unwrap();
    let client = server.client();
    let token = create(&client, "anna", Some(code)).unwrap();
    create(
        &client,
        "ben",
        Some(output(&["invite"]).lines().next().unwrap()),
    )
    .unwrap();
    let accounts = output(&["accounts"]);
    assert!(accounts.contains("anna") && accounts.contains("ben"));

    let backup = server.dir.path().join("backup.db");
    output(&["backup", backup.to_str().unwrap()]);
    // For a computer that cannot see the server's folder, such as one around a container.
    let printed = run(&server, &["backup", "-"], "invitation");
    assert!(printed.status.success());
    let whole = printed.stdout == std::fs::read(&backup).unwrap();
    assert!(whole);
    let left = std::fs::read_dir(server.data()).unwrap();
    let left = left.map(|file| file.unwrap().file_name().into_string().unwrap());
    assert!(left.into_iter().all(|name| name.starts_with("sync.db")));
    output(&["remove", "Anna"]);
    assert!(!output(&["accounts"]).contains("anna"));
    assert!(matches!(client.get(&token, id(1)), Err(Error::SignedOut)));

    for (arguments, sign_up) in [
        (&["remove", "anna"][..], "invitation"),
        (&["remove"], "invitation"),
        (&["backup", backup.to_str().unwrap()], "invitation"),
        (&["rubbish"], "invitation"),
        (&["invite", "too", "much"], "invitation"),
        (&["serve"], "opn"),
    ] {
        let output = run(&server, arguments, sign_up);
        assert!(!output.status.success(), "{arguments:?}");
        assert!(!output.stderr.is_empty(), "{arguments:?}");
    }

    server.stop();
    let restored = server.dir.path().join("restored");
    std::fs::create_dir(&restored).unwrap();
    std::fs::copy(&backup, restored.join("sync.db")).unwrap();
    server.config.data = restored;
    server.start();
    let have = server.client().get(&token, id(1)).unwrap();
    assert_eq!(have, Some(data(b"one")));
}
