#[path = "support/client.rs"]
mod client;
mod support;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

use async_channel::Receiver;
use client::{target, wait};
use plainshell_ssh::{Command, Error, Event, Exit, Output, run_command};
use support::{Rules, TestServer, wait_until};

#[derive(Clone, Default)]
struct Text(Arc<Mutex<Vec<u8>>>);

impl Output for Text {
    fn write(&mut self, bytes: &[u8]) {
        self.0.lock().unwrap().extend_from_slice(bytes);
    }
}

impl Text {
    fn get(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

/// Waits for the start or the end, whichever comes first.
fn next(events: &Receiver<Event>) -> Option<Result<(), Error>> {
    loop {
        match wait(events.recv()).unwrap() {
            Event::UnknownServer { accept, .. } => accept.send(true),
            Event::Connected => return None,
            Event::Ended(result) => return Some(result),
            Event::Ask { .. } => panic!("the password should be enough"),
        }
    }
}

fn start(server: &TestServer, command: &str) -> (Command, Receiver<Event>, Text) {
    let text = Text::default();
    let (command, events) = run_command(target(server.port), command.into(), text.clone());
    assert_eq!(next(&events), None);
    (command, events, text)
}

/// Runs a command to its end.
fn run(server: &TestServer, command: &str) -> (Exit, String) {
    let (command, events, text) = start(server, command);
    assert_eq!(next(&events), Some(Ok(())));
    (command.exit().unwrap(), text.get())
}

#[test]
fn output_and_status_arrive() {
    let server = TestServer::password(client::PASSWORD);
    let (exit, text) = run(&server, "echo caf\u{e9}\\nand more");
    assert_eq!(exit, Exit::Status(0));
    assert_eq!(text, "caf\u{e9}\nand more\n");
    let (exit, text) = run(&server, "fail 3");
    assert_eq!(exit, Exit::Status(3));
    assert!(text.contains("to stdout\n") && text.contains("to stderr\n"));
    server.wait_until_idle();
}

#[test]
fn several_lines_are_sent_as_they_are() {
    let server = TestServer::password(client::PASSWORD);
    run(&server, "echo one\necho two");
    assert!(server.log().contains(&"exec echo one\necho two".into()));
}

#[test]
fn other_ways_to_end() {
    let server = TestServer::password(client::PASSWORD);
    assert_eq!(run(&server, "die KILL").0, Exit::Signal("KILL".into()));
    let strange = format!("die \x1b[2J{}", "x".repeat(100));
    let expected = format!("[2J{}", "x".repeat(29));
    assert_eq!(run(&server, &strange).0, Exit::Signal(expected));
    assert_eq!(run(&server, "vanish").0, Exit::Unknown);
}

#[test]
fn input_is_empty() {
    let server = TestServer::password(client::PASSWORD);
    let (exit, text) = run(&server, "input");
    assert_eq!(exit, Exit::Status(0));
    assert_eq!(text, "started\ninput: \"\"\n");
}

#[test]
fn the_banner_is_not_output() {
    let server = TestServer::start(Rules {
        password: Some(client::PASSWORD),
        banner: Some("Authorized use only\n"),
        ..Default::default()
    });
    assert_eq!(run(&server, "echo hi").1, "hi\n");
}

#[test]
fn a_refused_command_is_an_error() {
    let server = TestServer::start(Rules {
        password: Some(client::PASSWORD),
        no_commands: true,
        ..Default::default()
    });
    let (command, events) = run_command(target(server.port), "echo".into(), Text::default());
    assert_eq!(next(&events), Some(Err(Error::NoCommand)));
    assert_eq!(command.exit(), None);
}

#[test]
fn a_lost_connection_is_not_an_exit() {
    let server = TestServer::password(client::PASSWORD);
    let (command, events, _) = start(&server, "wait");
    server.cut();
    assert_eq!(next(&events), Some(Err(Error::Lost)));
    assert_eq!(command.exit(), None);
}

#[test]
fn stopping_asks_the_command_first() {
    let server = TestServer::password(client::PASSWORD);
    let (command, _events, text) = start(&server, "wait");
    wait_until("the start", || text.get().contains("started"));
    let started = Instant::now();
    wait(command.stop());
    assert!(started.elapsed() < Duration::from_millis(900));
    assert!(server.log().contains(&"signal TERM".into()));
    server.wait_until_idle();
}

#[test]
fn a_command_that_ignores_that_loses_its_connection() {
    let server = TestServer::password(client::PASSWORD);
    let (command, _events, text) = start(&server, "stubborn");
    wait_until("the start", || text.get().contains("started"));
    drop(command);
    server.wait_for_log("signal TERM");
    server.wait_until_idle();
}

#[test]
fn stopping_while_connecting() {
    // Accepts connections, but never says anything.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let (command, _events) = run_command(target(port), "echo".into(), Text::default());
    let started = Instant::now();
    wait(command.stop());
    assert!(started.elapsed() < Duration::from_millis(900));
}

/// Takes a while for each piece, and counts.
struct Slow(Arc<AtomicUsize>);

impl Output for Slow {
    fn write(&mut self, bytes: &[u8]) {
        std::thread::sleep(Duration::from_millis(20));
        self.0.fetch_add(bytes.len(), SeqCst);
    }
}

#[test]
fn endless_output_can_be_stopped() {
    let server = TestServer::password(client::PASSWORD);
    let read = Arc::new(AtomicUsize::new(0));
    let (command, events) = run_command(target(server.port), "forever".into(), Slow(read.clone()));
    assert_eq!(next(&events), None);
    wait_until("output", || read.load(SeqCst) > 100_000);
    wait(command.stop());
    let after = read.load(SeqCst);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(read.load(SeqCst), after);
    server.wait_until_idle();
}

struct Fast(Arc<AtomicUsize>);

impl Output for Fast {
    fn write(&mut self, bytes: &[u8]) {
        self.0.fetch_add(bytes.len(), SeqCst);
    }
}

#[test]
fn endless_output_can_be_stopped_when_it_is_read_quickly() {
    let server = TestServer::password(client::PASSWORD);
    let read = Arc::new(AtomicUsize::new(0));
    let (command, events) = run_command(target(server.port), "forever".into(), Fast(read.clone()));
    assert_eq!(next(&events), None);
    wait_until("output", || read.load(SeqCst) > 5_000_000);
    let started = Instant::now();
    wait(command.stop());
    println!("stopped after {:?}", started.elapsed());
    server.wait_until_idle();
    println!("idle after {:?}", started.elapsed());
}

/// Work on other connections decides which thread receives the data, and so whether the next piece
/// is already there each time one was written.
#[test]
fn endless_output_can_be_stopped_next_to_others() {
    let server = TestServer::password(client::PASSWORD);
    let start = |output: Box<dyn Output>| {
        let (command, events) = run_command(target(server.port), "forever".into(), Any(output));
        assert_eq!(next(&events), None);
        command
    };
    let others = [(); 2].map(|()| start(Box::new(Fast(Arc::default()))));
    for _ in 0..4 {
        let read = Arc::new(AtomicUsize::new(0));
        let command = start(Box::new(Slow(read.clone())));
        wait_until("output", || read.load(SeqCst) > 100_000);
        wait(command.stop());
    }
    drop(others);
    server.wait_until_idle();
}

struct Any(Box<dyn Output>);

impl Output for Any {
    fn write(&mut self, bytes: &[u8]) {
        self.0.write(bytes);
    }
}
