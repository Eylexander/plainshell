mod common;

use std::time::Duration;

use common::{
    Harness, connected, known,
    server::{Rules, TestServer, new_key},
};
use gpui_kit::{TestAppContext, test::TestWindowExt};
use plainshell_vault::Contents;
use russh::keys::{Algorithm, PrivateKey};

const SECOND: Duration = Duration::from_secs(1);

/// How many terminals the server has opened.
fn opened(server: &TestServer) -> usize {
    let log = server.log();
    log.iter().filter(|e| e.starts_with("terminal ")).count()
}

fn wait_welcomes(h: &mut Harness, count: usize) {
    h.wait_screens("another welcome", |shown| {
        shown[0].matches("welcome").count() == count && shown[0].trim_end().ends_with('$')
    });
}

fn rules(password: &'static str, key: &PrivateKey) -> Rules {
    Rules {
        password: Some(password),
        host_keys: vec![key.clone()],
        ..Default::default()
    }
}

#[gpui_kit::test]
async fn a_lost_connection_comes_back_by_itself(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    server.cut();
    h.wait_shown("stop-trying");
    h.pass(SECOND);
    wait_welcomes(&mut h, 2);
    assert!(!h.exists("stop-trying"));
    h.type_line("hello");
    h.wait_screen("got: hello");
}

#[gpui_kit::test]
async fn it_tries_until_the_server_is_back(cx: &mut TestAppContext) {
    let key = new_key(Algorithm::Ed25519);
    let server = TestServer::start(rules("hunter2", &key));
    let port = server.port;
    let (mut h, _) = connected(cx, &server).await;
    drop(server);
    h.wait_shown("stop-trying");
    for wait in [1, 2, 5] {
        h.pass(SECOND * wait);
        h.wait_until("another try to fail", |window| {
            let reason = window.try_find("session-ended");
            reason.is_some_and(|e| e.label().is_some_and(|text| text.contains("refused")))
        });
    }
    let server = TestServer::start_on(port, rules("hunter2", &key));
    h.pass(SECOND * 9);
    assert_eq!(opened(&server), 0, "it waits longer each time");
    h.pass(SECOND);
    wait_welcomes(&mut h, 2);
    let screen = h.screens().remove(0);
    let lines: Vec<_> = screen.lines().map(str::trim_end).collect();
    assert_eq!(&lines[..4], ["welcome", "$", "welcome", "$"]);
}

#[gpui_kit::test]
async fn it_does_not_ask_the_server_too_often(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    server.cut();
    h.wait_shown("stop-trying");
    h.pass(SECOND);
    wait_welcomes(&mut h, 2);
    // Lost again at once, so it waits longer.
    server.cut();
    h.wait_shown("stop-trying");
    h.pass(SECOND);
    assert!(h.exists("session-ended"));
    h.pass(SECOND);
    wait_welcomes(&mut h, 3);
    // After a while in use, it starts over.
    h.pass(SECOND * 60);
    server.cut();
    h.wait_shown("stop-trying");
    h.pass(SECOND);
    wait_welcomes(&mut h, 4);
}

#[gpui_kit::test]
async fn trying_again_can_be_stopped(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    server.cut();
    h.wait_shown("stop-trying");
    h.click("stop-trying");
    h.pass(SECOND * 60);
    assert!(!h.exists("stop-trying"));
    assert!(h.exists("session-ended"));
    assert_eq!(opened(&server), 1);
    h.press("enter");
    wait_welcomes(&mut h, 2);
}

#[gpui_kit::test]
async fn it_stops_when_the_server_was_deleted(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, host) = connected(cx, &server).await;
    server.cut();
    h.wait_shown("stop-trying");
    h.select(&host);
    h.click(format!("edit-{}", host.id));
    h.click("host-delete");
    h.settle();
    h.click("ok");
    h.pass(SECOND);
    h.click(("tab", 0usize));
    assert!(h.exists("session-ended"));
    assert!(!h.exists("stop-trying"));
    assert_eq!(opened(&server), 1);
}

#[gpui_kit::test]
async fn a_session_that_ended_stays_ended(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.type_line("exit");
    h.wait_shown("reconnect");
    assert!(!h.exists("stop-trying"));
    h.pass(SECOND * 60);
    assert!(h.exists("session-ended"));
    assert_eq!(opened(&server), 1);
}

#[gpui_kit::test]
async fn it_stops_when_the_server_turns_it_away(cx: &mut TestAppContext) {
    let key = new_key(Algorithm::Ed25519);
    let server = TestServer::start(rules("hunter2", &key));
    let port = server.port;
    let (mut h, _) = connected(cx, &server).await;
    drop(server);
    h.wait_shown("stop-trying");
    let changed = Rules {
        password: None,
        key: Some(key.public_key().clone()),
        ..rules("", &key)
    };
    let server = TestServer::start_on(port, changed);
    h.pass(SECOND);
    h.wait_until("a refusal", |window| {
        let reason = window.try_find("session-ended");
        reason.is_some_and(|e| {
            e.label()
                .is_some_and(|text| text.contains("does not accept"))
        })
    });
    assert!(!h.exists("stop-trying"));
    h.pass(SECOND * 60);
    assert_eq!(opened(&server), 0);
}

#[gpui_kit::test]
async fn it_leaves_questions_to_the_user(cx: &mut TestAppContext) {
    let key = new_key(Algorithm::Ed25519);
    let server = TestServer::start(rules("hunter2", &key));
    let port = server.port;
    let (mut h, _) = connected(cx, &server).await;
    drop(server);
    h.wait_shown("stop-trying");
    let _server = TestServer::start_on(port, rules("changed", &key));
    h.pass(SECOND);
    h.wait_shown("ask-0");
    h.pass(SECOND * 60);
    assert!(h.exists("ask-0"));
    h.type_line("changed");
    wait_welcomes(&mut h, 2);
}

#[gpui_kit::test]
async fn a_first_connection_that_fails_is_not_repeated(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (host, saved) = known(&server, "web", "hunter2");
    drop(server);
    let contents = Contents {
        hosts: vec![host.clone()],
        known_servers: vec![saved],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.connect(&host);
    h.wait_shown("reconnect");
    assert!(!h.exists("stop-trying"));
}
