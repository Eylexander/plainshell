mod support;

use std::{
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

use async_channel::Receiver;
use plainshell_ssh::{
    DEFAULT_TIMEOUT, Error, Event, Identity, Output, Prompt, Shell, SignIn, Target, Zeroizing,
    open_shell,
};
use russh::keys::{Algorithm, EcdsaCurve, HashAlg, PrivateKey, ssh_key::LineEnding};
use support::{Rules, TestServer, USER, fingerprint, new_key, wait_until};

#[derive(Clone, Default)]
struct Screen(Arc<Mutex<Vec<u8>>>);

impl Output for Screen {
    fn write(&mut self, bytes: &[u8]) {
        self.0.lock().unwrap().extend_from_slice(bytes);
    }
}

impl Screen {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
    fn wait_for(&self, text: &str) {
        wait_until(text, || self.text().contains(text));
    }
}

struct Client {
    shell: Shell,
    events: Receiver<Event>,
    screen: Screen,
}

fn hidden(text: &str) -> Zeroizing<String> {
    Zeroizing::new(text.into())
}

fn password(text: &str) -> SignIn {
    SignIn::Password(Some(hidden(text)))
}

fn known(server: &TestServer) -> Option<Identity> {
    Some(Identity {
        algorithm: "ssh-ed25519".into(),
        fingerprint: server.fingerprint(),
    })
}

fn target(port: u16, sign_in: SignIn, known: Option<Identity>) -> Target {
    Target {
        address: "127.0.0.1".into(),
        port,
        username: USER.into(),
        sign_in,
        known,
        timeout: DEFAULT_TIMEOUT,
    }
}

fn open(target: Target) -> Client {
    let screen = Screen::default();
    let output = screen.clone();
    let (shell, events) = open_shell(target, 80, 24, |_| output);
    Client {
        shell,
        events,
        screen,
    }
}

/// Connects to a server that is already known.
fn sign_in(server: &TestServer, how: SignIn) -> Client {
    open(target(server.port, how, known(server)))
}

impl Client {
    fn next(&self) -> Event {
        let start = Instant::now();
        loop {
            match self.events.try_recv() {
                Ok(event) => return event,
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no event");
        }
    }
    fn connected(self) -> Self {
        match self.next() {
            Event::Connected => self,
            Event::Ended(result) => panic!("ended: {result:?}"),
            _ => panic!("unexpected question"),
        }
    }
    fn ended(&self) -> Result<(), Error> {
        match self.next() {
            Event::Ended(result) => result,
            Event::Connected => panic!("connected"),
            _ => panic!("unexpected question"),
        }
    }
    /// Answers a question and returns what it said.
    fn answer(&self, text: &str) -> (String, Vec<Prompt>) {
        match self.next() {
            Event::Ask {
                text: question,
                prompts,
                answer,
            } => {
                answer.send(vec![hidden(text)]);
                (question, prompts)
            }
            Event::Ended(result) => panic!("ended: {result:?}"),
            _ => panic!("expected a question"),
        }
    }
    fn run(&self, command: &str) {
        self.shell.send(format!("{command}\r").into_bytes());
    }
}

#[test]
fn saved_password() {
    let server = TestServer::password("hunter2");
    let client = sign_in(&server, password("hunter2")).connected();
    client.screen.wait_for("welcome");
    assert_eq!(
        server.log(),
        [
            "none admin",
            "password hunter2",
            "terminal xterm-256color 80x24"
        ]
    );
}

#[test]
fn missing_password_is_asked_for() {
    let server = TestServer::password("hunter2");
    let client = sign_in(&server, SignIn::Password(None));
    let (text, prompts) = client.answer("hunter2");
    assert_eq!(text, "");
    let expected = Prompt {
        text: "Password".into(),
        echo: false,
    };
    assert_eq!(prompts, [expected]);
    client.connected();
}

#[test]
fn wrong_password_asks_again_then_gives_up() {
    let server = TestServer::password("hunter2");
    let client = sign_in(&server, password("old"));
    assert_eq!(client.answer("typo").0, "That was not accepted. Try again.");
    client.answer("typo again");
    assert_eq!(client.ended(), Err(Error::Rejected("password")));
    server.wait_until_idle();
}

#[test]
fn saved_password_answers_a_prompt() {
    let server = TestServer::start(Rules {
        code: Some("hunter2"),
        ..Default::default()
    });
    sign_in(&server, password("hunter2")).connected();

    // Once it has been refused, the user answers.
    let client = sign_in(&server, password("old"));
    assert!(
        client
            .answer("hunter2")
            .0
            .starts_with("That was not accepted.")
    );
    client.connected();
}

#[test]
fn server_prompts() {
    let server = TestServer::start(Rules {
        code: Some("123456"),
        ..Default::default()
    });
    let client = sign_in(&server, SignIn::Interactive);
    let (text, prompts) = client.answer("123456");
    assert_eq!(text, "Second step\nLook at your phone.");
    assert_eq!(prompts[0].text, "Code");
    client.connected();
}

fn key_sign_in(key: &PrivateKey) -> SignIn {
    SignIn::Key {
        private: key.to_openssh(LineEnding::LF).unwrap(),
        passphrase: None,
    }
}

#[test]
fn private_keys_including_rsa() {
    let rsa = Algorithm::Rsa {
        hash: Some(HashAlg::Sha256),
    };
    for algorithm in [Algorithm::Ed25519, rsa] {
        let key = new_key(algorithm);
        let server = TestServer::start(Rules {
            key: Some(key.public_key().clone()),
            ..Default::default()
        });
        sign_in(&server, key_sign_in(&key)).connected();
        let other = new_key(Algorithm::Ed25519);
        let refused = sign_in(&server, key_sign_in(&other)).ended();
        assert_eq!(refused, Err(Error::Rejected("key")));
    }
}

#[test]
fn key_with_passphrase() {
    let key = new_key(Algorithm::Ed25519);
    let server = TestServer::start(Rules {
        key: Some(key.public_key().clone()),
        ..Default::default()
    });
    let locked = key.encrypt(&mut rand::rng(), "open sesame").unwrap();
    let how = |passphrase: &str| SignIn::Key {
        private: locked.to_openssh(LineEnding::LF).unwrap(),
        passphrase: Some(hidden(passphrase)),
    };
    sign_in(&server, how("open sesame")).connected();
    let result = sign_in(&server, how("wrong")).ended();
    assert!(matches!(result, Err(Error::Key(_))), "{result:?}");
}

#[test]
fn key_then_code() {
    let key = new_key(Algorithm::Ed25519);
    let server = TestServer::start(Rules {
        key: Some(key.public_key().clone()),
        code: Some("123456"),
        two_steps: true,
        ..Default::default()
    });
    let client = sign_in(&server, key_sign_in(&key));
    client.answer("123456");
    client.connected();
}

#[test]
fn unsupported_method_says_what_works() {
    let server = TestServer::start(Rules {
        key: Some(new_key(Algorithm::Ed25519).public_key().clone()),
        ..Default::default()
    });
    let error = sign_in(&server, password("hunter2")).ended().unwrap_err();
    assert_eq!(
        error.to_string(),
        "This server does not accept a password. It accepts: private key."
    );
    assert_eq!(server.log(), ["none admin"], "the password was not sent");
}

#[test]
fn unknown_server_is_asked_about_before_signing_in() {
    let server = TestServer::password("hunter2");
    let client = open(target(server.port, password("hunter2"), None));
    let Event::UnknownServer { identity, accept } = client.next() else {
        panic!("expected a question");
    };
    assert_eq!(Some(identity), known(&server));
    assert!(server.log().is_empty());
    accept.send(true);
    client.connected();
}

#[test]
fn refusing_an_unknown_server_sends_nothing() {
    let server = TestServer::password("hunter2");
    let client = open(target(server.port, password("hunter2"), None));
    let Event::UnknownServer { accept, .. } = client.next() else {
        panic!("expected a question");
    };
    accept.send(false);
    assert_eq!(client.ended(), Err(Error::Cancelled));
    server.wait_until_idle();
    assert!(server.log().is_empty());
}

#[test]
fn changed_server_is_refused_before_signing_in() {
    let server = TestServer::password("hunter2");
    let saved = Identity {
        algorithm: "ssh-ed25519".into(),
        fingerprint: "SHA256:other".into(),
    };
    let client = open(target(
        server.port,
        password("hunter2"),
        Some(saved.clone()),
    ));
    assert_eq!(
        client.ended(),
        Err(Error::ServerChanged {
            saved,
            offered: known(&server).unwrap(),
        })
    );
    server.wait_until_idle();
    assert!(server.log().is_empty());
}

#[test]
fn second_identity_raises_no_alarm() {
    let ecdsa = new_key(Algorithm::Ecdsa {
        curve: EcdsaCurve::NistP256,
    });
    let rsa = new_key(Algorithm::Rsa { hash: None });
    let keys = [ecdsa, rsa];
    let server = TestServer::start(Rules {
        password: Some("hunter2"),
        host_keys: [&[new_key(Algorithm::Ed25519)][..], &keys].concat(),
        ..Default::default()
    });
    for key in &keys {
        let known = Identity {
            algorithm: key.algorithm().to_string(),
            fingerprint: fingerprint(key),
        };
        open(target(server.port, password("hunter2"), Some(known))).connected();
    }
}

#[test]
fn typing_resizing_and_leaving() {
    let server = TestServer::password("hunter2");
    let client = sign_in(&server, password("hunter2")).connected();
    client.run("héllo");
    client.screen.wait_for("got: héllo");
    client.shell.resize(100, 30);
    server.wait_for_log("resize 100x30");
    client.run("exit");
    assert_eq!(client.ended(), Ok(()));
}

#[test]
fn large_output_arrives_whole() {
    const BYTES: usize = 20_000_000;
    let server = TestServer::password("hunter2");
    let client = sign_in(&server, password("hunter2")).connected();
    client.run(&format!("flood {BYTES}"));
    client.screen.wait_for("done\r\n");
    let count = client.screen.text().matches('x').count();
    assert_eq!(count, BYTES);
}

#[test]
fn interrupting_endless_output() {
    let server = TestServer::password("hunter2");
    let client = sign_in(&server, password("hunter2")).connected();
    client.run("forever");
    client.screen.wait_for("more");
    client.shell.send(vec![3]);
    client.screen.wait_for("^C");
}

#[test]
fn banner_is_shown_without_control_characters() {
    let server = TestServer::start(Rules {
        password: Some("hunter2"),
        banner: Some("Authorised \x1b[31muse only\n"),
        ..Default::default()
    });
    let client = sign_in(&server, password("hunter2")).connected();
    client.screen.wait_for("Authorised [31muse only\r\nwelcome");
}

#[test]
fn dropped_connection_is_not_a_normal_end() {
    let server = TestServer::password("hunter2");
    let client = sign_in(&server, password("hunter2")).connected();
    server.cut();
    assert_eq!(client.ended(), Err(Error::Lost));
}

#[test]
fn unreachable_places() {
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let refused = open(target(port, SignIn::Interactive, None)).ended();
    assert_eq!(refused, Err(Error::Refused(port)));

    let mut unknown = target(22, SignIn::Interactive, None);
    unknown.address = "no-such-host.invalid".into();
    let result = open(unknown).ended();
    assert_eq!(result, Err(Error::NotFound("no-such-host.invalid".into())));
}

#[test]
fn silent_server_times_out() {
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let mut target = target(port, SignIn::Interactive, None);
    target.timeout = Duration::from_millis(300);
    let client = open(target);
    let (mut stream, _) = silent.accept().unwrap();
    assert_eq!(client.ended(), Err(Error::TimedOut));
    // The app hung up too, so reading reaches the end.
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut sent = String::new();
    std::io::Read::read_to_string(&mut stream, &mut sent).unwrap();
    assert!(sent.starts_with("SSH-2.0-"));
}

#[test]
fn something_other_than_ssh() {
    let web = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = web.local_addr().unwrap().port();
    let client = open(target(port, SignIn::Interactive, None));
    let (mut stream, _) = web.accept().unwrap();
    std::io::Write::write_all(&mut stream, b"HTTP/1.1 400 Bad Request\r\n\r\n").unwrap();
    drop(stream);
    assert_eq!(client.ended(), Err(Error::NotSsh));
}

#[test]
fn dropping_the_shell_ends_everything() {
    let server = TestServer::password("hunter2");
    // While running.
    let client = sign_in(&server, password("hunter2")).connected();
    client.run("forever");
    client.screen.wait_for("more");
    drop(client.shell);
    server.wait_until_idle();

    // While a question about the server is open.
    let client = open(target(server.port, password("hunter2"), None));
    let question = client.next();
    assert!(matches!(question, Event::UnknownServer { .. }));
    drop(client.shell);
    server.wait_until_idle();

    // While a password is being asked for.
    let client = sign_in(&server, SignIn::Password(None));
    let question = client.next();
    assert!(matches!(question, Event::Ask { .. }));
    drop(client.shell);
    server.wait_until_idle();
}

/// Counts what arrives, and takes a while for each piece, as a terminal with a lot to draw would.
struct Slow(Arc<AtomicUsize>, Duration);

impl Output for Slow {
    fn write(&mut self, bytes: &[u8]) {
        std::thread::sleep(self.1);
        self.0.fetch_add(bytes.len(), SeqCst);
    }
}

#[test]
fn dropping_a_shell_that_prints_next_to_others() {
    let server = TestServer::password("hunter2");
    let start = |pause| {
        let read = Arc::new(AtomicUsize::new(0));
        let slow = Slow(read.clone(), pause);
        let target = target(server.port, password("hunter2"), known(&server));
        let (shell, events) = open_shell(target, 80, 24, |_| slow);
        shell.send(b"forever\r".to_vec());
        wait_until("output", || read.load(SeqCst) > 100_000);
        (shell, events)
    };
    let others = [(); 2].map(|()| start(Duration::ZERO));
    for _ in 0..4 {
        drop(start(Duration::from_millis(20)));
        wait_until("the end", || server.open_connections() == others.len());
    }
    drop(others);
    server.wait_until_idle();
}
