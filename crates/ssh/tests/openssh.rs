//! Runs against a real OpenSSH server on this machine. CI starts one; see `ci.yml`.

use std::{
    env, fs,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use async_channel::Receiver;
use plainshell_ssh::{
    Command, DEFAULT_TIMEOUT, Event, Exit, Files, Output, SignIn, Target, Zeroizing,
    files::{Arrived, Copy, FileError, Kind},
    open_files, open_shell, run_command,
};

struct Screen(Arc<Mutex<Vec<u8>>>);

impl Output for Screen {
    fn write(&mut self, bytes: &[u8]) {
        self.0.lock().unwrap().extend_from_slice(bytes);
    }
}

fn target() -> Target {
    let var = |name: &str| env::var(name).unwrap_or_else(|_| panic!("set {name}"));
    Target {
        address: "127.0.0.1".into(),
        port: var("TEST_SSH_PORT").parse().unwrap(),
        username: var("TEST_SSH_USER"),
        sign_in: SignIn::Key {
            private: Zeroizing::new(fs::read_to_string(var("TEST_SSH_KEY")).unwrap()),
            passphrase: None,
        },
        known: None,
        timeout: DEFAULT_TIMEOUT,
    }
}

#[test]
#[ignore = "needs an OpenSSH server"]
fn a_shell_works() {
    let received = Arc::new(Mutex::new(Vec::new()));
    let (shell, events) = open_shell(target(), 91, 33, |_| Screen(received.clone()));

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

fn block_on<T>(work: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread().build();
    runtime.unwrap().block_on(work)
}

fn wait_connected(events: &Receiver<Event>) {
    let start = Instant::now();
    loop {
        assert!(start.elapsed() < Duration::from_secs(30), "took too long");
        match events.try_recv() {
            Ok(Event::UnknownServer { accept, .. }) => accept.send(true),
            Ok(Event::Connected) => return,
            Ok(Event::Ended(result)) => panic!("ended: {result:?}"),
            Ok(Event::Ask { .. }) => panic!("the key should be enough"),
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

fn start(command: &str) -> (Command, Receiver<Event>, impl Fn() -> String + use<>) {
    let printed = Arc::new(Mutex::new(Vec::new()));
    let (command, events) = run_command(target(), command.into(), Screen(printed.clone()));
    wait_connected(&events);
    let text = move || String::from_utf8_lossy(&printed.lock().unwrap()).into_owned();
    (command, events, text)
}

/// Runs a command to its end.
fn run(command: &str) -> (Exit, String) {
    let (command, events, text) = start(command);
    match block_on(events.recv()) {
        Ok(Event::Ended(result)) => assert_eq!(result, Ok(())),
        _ => panic!("expected the end"),
    }
    (command.exit().unwrap(), text())
}

#[test]
#[ignore = "needs an OpenSSH server"]
fn commands_work() {
    let several = "for i in 1 2; do\n  echo \"line $i\"\ndone\nls /nothing-here\nexit 7";
    let (exit, text) = run(several);
    assert_eq!(exit, Exit::Status(7));
    assert!(text.contains("line 1\nline 2\n"), "{text}");
    assert!(text.contains("nothing-here"), "{text}");

    // Its input is empty, and it has no terminal.
    assert_eq!(run("cat; echo end"), (Exit::Status(0), "end\n".into()));
    assert_eq!(run("test -t 0 || echo none").1, "none\n");
    assert_eq!(run("kill -KILL $$").0, Exit::Signal("KILL".into()));

    // The name makes this one easy to find.
    let mark = format!("{}", 1_000_000 + std::process::id());
    let (command, _events, text) = start(&format!("echo started; exec sleep {mark}"));
    let begun = Instant::now();
    while text().is_empty() {
        assert!(begun.elapsed() < Duration::from_secs(30), "took too long");
        std::thread::sleep(Duration::from_millis(10));
    }
    block_on(command.stop());
    let (_, left) = run(&format!("ps ax | grep '[s]leep {mark}' || echo gone"));
    assert_eq!(left, "gone\n");
}

fn copy(files: &Files, copy: Copy, replace: bool) -> Result<(), FileError> {
    let transfer = files.transfer(copy, replace, Arrived::default());
    let problems = block_on(transfer.finish())?;
    assert_eq!(problems, []);
    Ok(())
}

#[test]
#[ignore = "needs an OpenSSH server"]
fn files_work() {
    let (files, events) = open_files(target());
    wait_connected(&events);
    let here = tempfile::tempdir().unwrap();
    // Not a round number of blocks.
    let bytes: Vec<u8> = (0..20_000_003u32)
        .map(|i| (i ^ (i >> 7) ^ (i >> 15)) as u8)
        .collect();
    fs::create_dir_all(here.path().join("sent/deep")).unwrap();
    fs::write(here.path().join("sent/deep/large.bin"), &bytes).unwrap();
    fs::write(here.path().join("sent/caf\u{e9}.txt"), "hello").unwrap();

    let name = here.path().file_name().unwrap().to_str().unwrap();
    let name = format!("plainshell-test-{}", name.trim_start_matches('.'));
    let there = files.home().join(&name);
    let up = Copy::Upload {
        from: here.path().join("sent"),
        to: there.clone(),
    };
    let down = Copy::Download {
        from: there.clone(),
        to: here.path().join("back"),
    };
    copy(&files, up.clone(), false).unwrap();
    assert_eq!(copy(&files, up.clone(), false), Err(FileError::Exists));
    copy(&files, up, true).unwrap();
    copy(&files, down, false).unwrap();
    let back = here.path().join("back");
    assert!(fs::read(back.join("deep/large.bin")).unwrap() == bytes);
    assert_eq!(fs::read(back.join("caf\u{e9}.txt")).unwrap(), b"hello");

    block_on(files.rename(there.join("caf\u{e9}.txt"), "tea.txt")).unwrap();
    block_on(files.create_folder(&there, "new")).unwrap();
    let mut list = block_on(files.list(there.clone())).unwrap();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    let list: Vec<_> = list.iter().map(|e| (e.name.as_str(), e.kind)).collect();
    assert_eq!(
        list,
        [
            ("deep", Kind::Folder),
            ("new", Kind::Folder),
            ("tea.txt", Kind::File)
        ]
    );
    block_on(files.delete(there.clone())).unwrap();
    assert_eq!(block_on(files.list(there)), Err(FileError::NotFound));
}
