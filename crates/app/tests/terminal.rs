mod common;

use common::{
    Harness, connected, known,
    server::{Rules, TestServer, new_key},
    shortcut,
};
use gpui_kit::{TestAppContext, VisualTestContext, px, size, test::TestWindowExt};
use plainshell_vault::{Auth, Contents, Host, KnownServer};

fn contents(host: &Host, saved: Option<KnownServer>) -> Contents {
    Contents {
        hosts: vec![host.clone()],
        known_servers: saved.into_iter().collect(),
        ..Default::default()
    }
}

#[gpui_kit::test]
async fn the_first_connection_asks_and_later_ones_do_not(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (host, saved) = known(&server, "web", "hunter2");
    let mut h = Harness::unlocked(cx, contents(&host, None)).await;
    h.connect(&host);
    h.wait_shown("server-accept");
    assert_eq!(h.label("server-fingerprint"), Some(server.fingerprint()));
    assert!(server.log().is_empty(), "nothing is sent before accepting");

    h.click("server-accept");
    h.wait_screen("welcome");
    h.type_line("hello");
    h.wait_screen("got: hello");

    h.press(shortcut::CLOSE);
    server.wait_until_idle();
    h.connect(&host);
    h.wait_screen("welcome");
    assert_eq!(h.saved().await.known_servers, [saved]);
}

#[gpui_kit::test]
async fn a_changed_server_is_blocked(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (host, saved) = known(&server, "web", "hunter2");
    let old = KnownServer {
        fingerprint: "SHA256:something-else".into(),
        ..saved.clone()
    };
    let mut h = Harness::unlocked(cx, contents(&host, Some(old.clone()))).await;
    h.connect(&host);
    h.wait_shown("server-changed");
    assert_eq!(h.label("saved-fingerprint"), Some(old.fingerprint));
    assert_eq!(h.label("offered-fingerprint"), Some(server.fingerprint()));

    // Pressing Enter tries again, but can never let it through.
    h.press("enter");
    h.wait_shown("server-changed");
    assert!(server.log().is_empty(), "nothing is sent");

    h.click("server-replace");
    h.settle();
    h.click("cancel");
    h.settle();
    assert!(h.exists("server-changed") && server.log().is_empty());

    h.click("server-replace");
    h.settle();
    h.click("ok");
    h.wait_screen("welcome");
    assert_eq!(h.saved().await.known_servers, [saved]);
}

#[gpui_kit::test]
async fn a_new_host_can_be_connected_at_once(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (host, _) = known(&server, "web", "");
    let mut h = Harness::unlocked(cx, Contents::default()).await;
    h.page("new-host");
    h.click("host-connect");
    assert!(h.exists("host-address-error"));
    h.fill("host-address", &host.address);
    h.fill("host-port", &host.port.to_string());
    h.fill("host-username", &host.username);
    h.fill("host-password", "hunter2");
    // Enter does the same as the main button.
    h.press("enter");
    h.wait_shown("server-accept");
    h.click("server-accept");
    h.wait_screen("welcome");
    // Typing goes straight to the terminal.
    h.type_line("hello");
    h.wait_screen("got: hello");
    let saved = h.saved().await;
    assert_eq!((saved.hosts.len(), saved.known_servers.len()), (1, 1));

    // One that is known already is only saved.
    let mut h = Harness::unlocked(cx, saved.clone()).await;
    h.select(&saved.hosts[0]);
    h.click(format!("edit-{}", saved.hosts[0].id));
    assert!(h.exists("host-save") && !h.exists("host-connect"));
}

#[gpui_kit::test]
async fn a_missing_password_is_asked_for(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut host, saved) = known(&server, "web", "");
    host.auth = Auth::Password(None);
    let mut h = Harness::unlocked(cx, contents(&host, Some(saved))).await;
    h.connect(&host);
    h.wait_shown("ask-0");
    // The field is ready to type in, and hides what is typed.
    h.ui(|window, cx| window.input("wrong", cx));
    let shown = h.ui(|window, _| window.find("ask-0").value().map(str::to_owned));
    assert_ne!(shown.as_deref(), Some("wrong"));
    h.press("enter");
    h.wait_shown("ask-text");
    assert_eq!(
        h.label("ask-text").as_deref(),
        Some("That was not accepted. Try again.")
    );
    h.type_line("hunter2");
    h.wait_screen("welcome");
    // Typing goes straight to the terminal.
    h.type_line("hello");
    h.wait_screen("got: hello");
}

#[gpui_kit::test]
async fn an_ended_session_keeps_its_text_and_reconnects(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.type_line("before");
    h.wait_screen("got: before");

    server.cut();
    h.wait_shown("reconnect");
    assert_eq!(
        h.label("session-ended").as_deref(),
        Some("The connection was lost.")
    );
    assert!(h.screens()[0].contains("got: before"));
    h.click("reconnect");
    h.wait_screens("a second welcome", |shown| {
        shown[0].matches("welcome").count() == 2
    });
    assert!(h.screens()[0].contains("got: before"));
    assert!(!h.exists("session-ended"));

    h.type_line("exit");
    h.wait_shown("reconnect");
    assert_eq!(
        h.label("session-ended").as_deref(),
        Some("The session has ended.")
    );
    h.press("enter");
    h.wait_screens("a third welcome", |shown| {
        shown[0].matches("welcome").count() == 3
    });
}

#[gpui_kit::test]
async fn keys_the_window_normally_uses_reach_the_server(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    for (key, bytes) in [
        ("tab", "\t"),
        ("shift-tab", "\x1b[Z"),
        ("ctrl-c", "\x03"),
        ("escape", "\x1b"),
        ("up", "\x1b[A"),
        ("ctrl-r", "\x12"),
        ("ctrl-l", "\x0c"),
        ("ctrl-f", "\x06"),
    ] {
        h.press(key);
        server.wait_for_log(&format!("typed {bytes:?}"));
    }
    // One at a time, as the server may get what is typed quickly in one piece.
    for text in ["é", "@"] {
        h.ui(|window, cx| window.input(text, cx));
        server.wait_for_log(&format!("typed {text:?}"));
    }
}

#[gpui_kit::test]
async fn the_server_knows_the_real_size(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    let sizes = |kind: &str| -> Vec<(u32, u32)> {
        let log = server.log();
        let sizes = log.iter().filter_map(|e| e.strip_prefix(kind));
        let parse = |s: &str| {
            let (cols, rows) = s.split_once('x').unwrap();
            (cols.parse().unwrap(), rows.parse().unwrap())
        };
        sizes.map(parse).collect()
    };
    let first = sizes("terminal xterm-256color ")[0];
    assert!(first.0 > 40 && first.1 > 15, "{first:?}");
    assert!(sizes("resize ").is_empty());

    let window = h.window;
    VisualTestContext::from_window(window, &h.cx).simulate_resize(size(px(1200.), px(900.)));
    h.wait_until("the new size", |_| !sizes("resize ").is_empty());
    let last = *sizes("resize ").last().unwrap();
    assert!(last.0 > first.0 && last.1 > first.1, "{first:?} {last:?}");
}

#[gpui_kit::test]
async fn an_update_that_never_ends_still_shows(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.type_line("hold");
    h.wait_screen("held");
}

#[gpui_kit::test]
async fn a_failed_connection_says_why(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (host, saved) = known(&server, "web", "hunter2");
    let port = server.port;
    drop(server);
    let mut h = Harness::unlocked(cx, contents(&host, Some(saved))).await;
    h.connect(&host);
    h.wait_shown("reconnect");
    let reason = h.label("session-ended").unwrap();
    assert!(
        reason.contains(&format!("refused the connection on port {port}")),
        "{reason}"
    );

    h.click("session-edit");
    assert!(h.exists("host-address"));
    h.click("host-cancel");
    assert!(h.exists("reconnect"), "back where it was");
    h.click("session-close");
    h.settle();
    assert!(h.exists("new-host"));
}

#[gpui_kit::test]
async fn cancelling_a_question_ends_the_connection(cx: &mut TestAppContext) {
    let server = TestServer::start(Rules {
        password: Some("hunter2"),
        host_keys: vec![new_key(russh::keys::Algorithm::Ed25519)],
        ..Default::default()
    });
    let (host, saved) = known(&server, "web", "");
    let host = Host {
        auth: Auth::Password(None),
        ..host
    };

    let mut h = Harness::unlocked(cx, contents(&host, None)).await;
    h.connect(&host);
    h.wait_shown("server-accept");
    h.click("session-close");
    h.settle();
    server.wait_until_idle();
    assert!(h.exists("new-host"));

    h.connect(&host);
    h.wait_shown("server-accept");
    h.click("server-accept");
    h.wait_shown("ask-0");
    h.click("session-close");
    h.settle();
    server.wait_until_idle();
    assert!(h.exists("new-host"));
    assert_eq!(h.saved().await.known_servers, [saved]);
}
