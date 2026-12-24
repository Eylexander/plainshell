//! Runs against a real OpenSSH server on this machine. CI starts one; see `ci.yml`.

use std::{
    env, fs,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use termirust_ssh::{DEFAULT_TIMEOUT, Event, Output, SignIn, Target, Zeroizing, open_shell};

struct Screen(Arc<Mutex<Vec<u8>>>);

impl Output for Screen {
    fn write(&mut self, bytes: &[u8]) {
        self.0.lock().unwrap().extend_from_slice(bytes);
    }
}

#[test]
#[ignore = "needs an OpenSSH server"]
fn works_with_openssh() {
    let var = |name: &str| env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    let target = Target {
        address: "127.0.0.1".into(),
        port: var("TEST_SSH_PORT").parse().unwrap(),
        username: var("TEST_SSH_USER"),
        sign_in: SignIn::Key {
            private: Zeroizing::new(fs::read_to_string(var("TEST_SSH_KEY")).unwrap()),
            passphrase: None,
        },
        known: None,
        timeout: DEFAULT_TIMEOUT,
    };
    let received = Arc::new(Mutex::new(Vec::new()));
    let (shell, events) = open_shell(target, 91, 33, |_| Screen(received.clone()));

    let start = Instant::now();
    loop {
        assert!(start.elapsed() < Duration::from_secs(30), "took too long");
        match events.try_recv() {
            Ok(Event::UnknownServer { accept, .. }) => accept.send(true),
            // The output is split, so that the echoed command does not match.
            Ok(Event::Connected) => {
                shell.send(b"stty size; echo \"$TERM\" fin''ished; exit\n".to_vec());
            }
            Ok(Event::Ended(result)) => {
                assert_eq!(result, Ok(()));
                break;
            }
            Ok(Event::Ask { .. }) => panic!("the key should be enough"),
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    let text = String::from_utf8_lossy(&received.lock().unwrap()).into_owned();
    assert!(text.contains("33 91"), "{text}");
    assert!(text.contains("xterm-256color finished"), "{text}");
}
