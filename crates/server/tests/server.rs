//! Runs the real server and talks to it the way the app does.

mod common;

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

use common::{TestServer, data, id, proof};
use plainshell_sync::{Error, Server};
use plainshell_vault::{Auth, Host, HostId, Link, Secret, SignIn, Vault};

const PASSWORD: &str = "correct horse battery";

fn password() -> Secret {
    Secret::new(PASSWORD.into())
}

fn add(vault: &mut Vault, name: &str) {
    let host = Host {
        id: HostId::new(),
        name: name.into(),
        address: "example.com".into(),
        port: 22,
        username: "admin".into(),
        auth: Auth::Interactive,
        group: None,
        tags: vec![],
    };
    vault.update(|c| c.upsert_host(host)).unwrap();
}

fn sign_in(client: &Server, path: &Path) -> Vault {
    let prepared = SignIn::prepare(&client.start("Anna").unwrap(), &password()).unwrap();
    let device = id(2);
    let answer = client
        .sign_in("anna", prepared.proof().expose(), device)
        .unwrap();
    let link = Link {
        server: client.address().into(),
        account: "anna".into(),
        device,
        token: Secret::new(answer.token),
    };
    let account = prepared.open(&answer.data).unwrap();
    Vault::create_from(path, account, link, "laptop").unwrap()
}

/// What the app does in a round.
fn sync(client: &Server, vault: &mut Vault) {
    let token = vault.link().unwrap().token.clone();
    let have = vault.version().unwrap();
    if let Some(data) = client.get(token.expose(), have).unwrap() {
        vault.receive(&data).unwrap();
    }
    if let Some(sent) = vault.outgoing().unwrap() {
        let after = sent.after.unwrap();
        client
            .put(token.expose(), after, sent.version, &sent.data)
            .unwrap();
        vault.sent(sent).unwrap();
    }
}

#[test]
fn from_one_computer_to_another() {
    let mut server = TestServer::open();
    let client = server.client();
    let dir = tempfile::tempdir().unwrap();

    let mut a = Vault::create(&dir.path().join("a"), &password()).unwrap();
    add(&mut a, "very-secret-host");
    let sent = a.first_upload(id(1), "desktop").unwrap();
    let proof = a.password_change().proof(&password()).unwrap();
    let token = client
        .create(
            "Anna",
            proof.expose(),
            id(1),
            None,
            sent.version,
            &sent.data,
        )
        .unwrap();
    let link = Link {
        server: client.address().into(),
        account: "anna".into(),
        device: id(1),
        token: Secret::new(token.clone()),
    };
    a.start_sync(link, sent).unwrap();

    let mut b = sign_in(&client, &dir.path().join("b"));
    assert_eq!(b.contents().hosts, a.contents().hosts);
    add(&mut b, "from-b");
    sync(&client, &mut b);
    // The server may restart at any time.
    server.stop();
    server.start();
    let client = server.client();
    sync(&client, &mut a);
    assert_eq!(a.contents().hosts, b.contents().hosts);
    assert_eq!(a.contents().hosts.len(), 2);

    server.stop();
    let files: Vec<_> = std::fs::read_dir(server.data()).unwrap().collect();
    assert_eq!(files.len(), 1, "everything is in the database");
    for file in files {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        for needle in ["very-secret", "desktop", PASSWORD, proof.expose(), &token] {
            let shown = bytes.windows(needle.len()).any(|w| w == needle.as_bytes());
            assert!(!shown, "{needle}");
        }
    }
}

/// An account with a made-up vault. Gives the token.
fn account(client: &Server, name: &str, device: u128) -> String {
    client
        .create(name, &proof(1), id(device), None, id(100), &data(b"one"))
        .unwrap()
}

#[test]
fn the_second_one_has_to_merge_first() {
    let server = TestServer::open();
    let client = server.client();
    let a = account(&client, "anna", 1);
    let b = client.sign_in("anna", &proof(1), id(2)).unwrap();
    assert_eq!(b.data, data(b"one"));

    client.put(&a, id(100), id(101), &data(b"two")).unwrap();
    let late = client.put(&b.token, id(100), id(102), &data(b"three"));
    assert!(matches!(late, Err(Error::Conflict)));
    let newest = client.get(&b.token, id(100)).unwrap();
    assert_eq!(newest, Some(data(b"two")));
    client
        .put(&b.token, id(101), id(102), &data(b"three"))
        .unwrap();
    // Nothing new.
    assert_eq!(client.get(&b.token, id(102)).unwrap(), None);
    // A version that the server never had.
    assert_eq!(client.get(&a, id(999)).unwrap(), Some(data(b"three")));
}

#[test]
fn a_new_password_signs_out_the_others() {
    let server = TestServer::open();
    let client = server.client();
    let a = account(&client, "anna", 1);
    let b = client.sign_in("anna", &proof(1), id(2)).unwrap().token;
    let mut new = data(b"new");
    new[30] = 9;
    let change = |old: u8, after| {
        client.change_password(&a, &proof(old), &proof(2), id(after), id(101), &new)
    };

    assert!(matches!(change(3, 100), Err(Error::WrongSignIn)));
    assert!(matches!(change(1, 99), Err(Error::Conflict)));
    // Neither did anything.
    assert_eq!(client.get(&b, id(100)).unwrap(), None);
    assert!(client.sign_in("anna", &proof(2), id(3)).is_err());

    change(1, 100).unwrap();
    assert!(matches!(client.get(&b, id(100)), Err(Error::SignedOut)));
    assert_eq!(client.get(&a, id(100)).unwrap(), Some(new.clone()));
    let old = client.sign_in("anna", &proof(1), id(2));
    assert!(matches!(old, Err(Error::WrongSignIn)));
    assert_eq!(client.sign_in("anna", &proof(2), id(2)).unwrap().data, new);
    assert_eq!(client.start("anna").unwrap(), new[..40]);
}

#[test]
fn a_vault_with_another_password_needs_the_proof() {
    let server = TestServer::open();
    let client = server.client();
    let a = account(&client, "anna", 1);
    let mut other = data(b"other");
    other[30] = 9;
    let result = client.put(&a, id(100), id(101), &other);
    assert!(matches!(result, Err(Error::Answer(422))));
}

#[test]
fn a_lost_computer() {
    let server = TestServer::open();
    let client = server.client();
    let a = account(&client, "anna", 1);
    let b = client.sign_in("anna", &proof(1), id(2)).unwrap().token;
    let devices = client.devices(&a).unwrap();
    assert_eq!(
        devices.iter().map(|d| d.id).collect::<Vec<_>>(),
        [id(1), id(2)]
    );
    assert!(devices.iter().all(|d| d.seen > 1_700_000_000));

    client.sign_out(&a, id(2)).unwrap();
    client.sign_out(&a, id(2)).unwrap();
    for result in [
        client.get(&b, id(100)).map(drop),
        client.put(&b, id(100), id(101), &data(b"two")),
        client.devices(&b).map(drop),
        client.sign_out(&b, id(1)),
        client.delete_account(&b, &proof(1)),
    ] {
        assert!(matches!(result, Err(Error::SignedOut)));
    }
    assert_eq!(client.devices(&a).unwrap().len(), 1);
}

#[test]
fn signing_in_again_replaces_the_token() {
    let server = TestServer::open();
    let client = server.client();
    let old = account(&client, "anna", 1);
    let new = client.sign_in("anna", &proof(1), id(1)).unwrap().token;
    assert!(matches!(client.get(&old, id(100)), Err(Error::SignedOut)));
    assert_eq!(client.get(&new, id(100)).unwrap(), None);
    assert_eq!(client.devices(&new).unwrap().len(), 1);
}

#[test]
fn deleting_an_account() {
    let server = TestServer::open();
    let client = server.client();
    let a = account(&client, "anna", 1);
    let wrong = client.delete_account(&a, &proof(2));
    assert!(matches!(wrong, Err(Error::WrongSignIn)));
    assert_eq!(client.get(&a, id(100)).unwrap(), None);

    client.delete_account(&a, &proof(1)).unwrap();
    assert!(matches!(client.get(&a, id(100)), Err(Error::SignedOut)));
    let gone = client.sign_in("anna", &proof(1), id(1));
    assert!(matches!(gone, Err(Error::WrongSignIn)));
    account(&client, "anna", 1);
}

#[test]
fn accounts_are_apart() {
    let server = TestServer::open();
    let client = server.client();
    let anna = account(&client, "anna", 1);
    let ben = account(&client, "ben", 2);
    client.put(&anna, id(100), id(101), &data(b"two")).unwrap();
    assert_eq!(client.get(&ben, id(100)).unwrap(), None);
    client.sign_out(&anna, id(2)).unwrap();
    assert_eq!(client.devices(&ben).unwrap().len(), 1);
    client.delete_account(&anna, &proof(1)).unwrap();
    assert_eq!(client.get(&ben, id(100)).unwrap(), None);
}

#[test]
fn names() {
    let server = TestServer::open();
    let client = server.client();
    account(&client, " Anna.B-1_ ", 1);
    let create = |name: &str| {
        let result = client.create(name, &proof(1), id(1), None, id(100), &data(b""));
        result.unwrap_err()
    };
    assert!(matches!(create("anna.b-1_"), Error::NameTaken));
    for name in ["", "ab", "../../x", "anna b", "änna", &"a".repeat(33)] {
        assert!(matches!(create(name), Error::Name), "{name}");
        assert!(matches!(client.start(name), Err(Error::Name)), "{name}");
    }
}

#[test]
fn unknown_accounts_look_like_known_ones() {
    let server = TestServer::open();
    let client = server.client();
    account(&client, "anna", 1);
    let start = client.start("nobody").unwrap();
    assert_eq!(client.start("nobody").unwrap(), start);
    assert_ne!(client.start("somebody").unwrap(), start);
    assert!(SignIn::prepare(&start, &password()).is_ok());
    // Exactly what a real vault has, except for the salt.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vault");
    drop(Vault::create(&path, &password()).unwrap());
    assert_eq!(std::fs::read(path).unwrap()[..24], start[..24]);

    let unknown = client.sign_in("nobody", &proof(1), id(1)).err().unwrap();
    let wrong = client.sign_in("anna", &proof(2), id(1)).err().unwrap();
    assert_eq!(unknown.to_string(), wrong.to_string());
}

#[test]
fn addresses() {
    let address = |text| Server::new(text).map(|server| server.address().to_string());
    for (text, expected) in [
        ("sync.example.com", "https://sync.example.com"),
        (" https://Sync.example.com/ ", "https://sync.example.com"),
        (
            "https://example.com:8443/sync/",
            "https://example.com:8443/sync",
        ),
        ("http://127.0.0.1:1", "http://127.0.0.1:1"),
        ("http://localhost:8470", "http://localhost:8470"),
        ("http://[::1]:8470", "http://[::1]:8470"),
    ] {
        assert_eq!(address(text).unwrap(), expected);
    }
    for text in [
        "http://sync.example.com",
        "http://localhost.example.com",
        "http://127.0.0.1.example.com",
    ] {
        assert!(matches!(address(text), Err(Error::Insecure)), "{text}");
    }
    for text in [
        "",
        "  ",
        "ftp://example.com",
        "https://",
        "https:",
        "a b",
        "https://a@b.com",
        "x.com/?q",
    ] {
        assert!(matches!(address(text), Err(Error::Address)), "{text}");
    }
}

/// Reads all of it, because hanging up before the end counts as a broken connection.
fn whole_request(stream: &mut TcpStream) -> String {
    let mut text = String::new();
    let mut buffer = [0; 4096];
    loop {
        let read = stream.read(&mut buffer).unwrap_or(0);
        text += &String::from_utf8_lossy(&buffer[..read]);
        let length = |head: &str| -> Option<usize> {
            let head = head.to_lowercase();
            let (_, rest) = head.split_once("content-length:")?;
            rest.lines().next()?.trim().parse().ok()
        };
        let is_done = text
            .split_once("\r\n\r\n")
            .is_some_and(|(head, body)| body.len() >= length(head).unwrap_or(0));
        if read == 0 || is_done {
            return text;
        }
    }
}

/// Answers everything with the same text, and notes what was asked.
fn other_server(answer: &'static str) -> (Server, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(vec![]));
    let log = asked.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let text = whole_request(&mut stream);
            log.lock()
                .unwrap()
                .push(text.lines().next().unwrap_or_default().into());
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    (Server::new(&address).unwrap(), asked)
}

#[test]
fn not_a_sync_server() {
    for answer in [
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        "HTTP/1.1 200 OK\r\nContent-Length: 13\r\nConnection: close\r\n\r\n<html></html>",
        "HTTP/1.1 302 Found\r\nLocation: /elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    ] {
        let (client, asked) = other_server(answer);
        assert!(matches!(client.start("anna"), Err(Error::NotASyncServer)));
        assert!(matches!(client.about(), Err(Error::NotASyncServer)));
        // No redirect was followed.
        assert_eq!(asked.lock().unwrap().len(), 2, "{asked:?}");
    }
    let (client, _) =
        other_server("HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    assert!(matches!(client.about(), Err(Error::Answer(502))));
}

#[test]
fn nobody_is_there() {
    let mut server = TestServer::open();
    let client = server.client();
    assert_eq!(client.about().unwrap().version, env!("CARGO_PKG_VERSION"));
    server.stop();
    assert!(matches!(client.about(), Err(Error::Connection(_))));
}
