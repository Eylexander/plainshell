mod common;

use common::{
    Harness, known,
    server::{Rules, TestServer},
    shortcut, snippet,
};
use gpui_kit::{ScrollDelta, TestAppContext, point, px, test::TestWindowExt};
use plainshell_vault::{Auth, Contents, Host, KnownServer};
use std::time::Duration;

fn server(check: u32) -> TestServer {
    TestServer::start(Rules {
        password: Some("hunter2"),
        check,
        ..Default::default()
    })
}

/// Starts with these hosts and one snippet, on the page to choose hosts.
async fn choosing(cx: &TestAppContext, command: &str, hosts: &[&(Host, KnownServer)]) -> Harness {
    let snippet = snippet("Task", command);
    let id = snippet.id;
    let contents = Contents {
        hosts: hosts.iter().map(|(host, _)| host.clone()).collect(),
        known_servers: hosts.iter().map(|(_, saved)| saved.clone()).collect(),
        snippets: vec![snippet],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.page("snippets");
    h.click(format!("snippet-run-{id}"));
    h.settle();
    // Without a terminal there is no other way to use it, so nothing asks how.
    assert!(!h.exists("command"));
    assert_eq!(h.label("run-command").as_deref(), Some(command));
    h
}

fn tick(h: &mut Harness, host: &Host) {
    h.click(format!("run-on-{}", host.id));
}

async fn running(cx: &TestAppContext, command: &str, hosts: &[&(Host, KnownServer)]) -> Harness {
    let mut h = choosing(cx, command, hosts).await;
    h.click("run-all");
    h.click("run-start");
    h
}

/// The hosts in the tab and how they are doing.
fn wait_hosts(h: &mut Harness, expected: &[&str]) {
    let what = format!("{expected:?}");
    h.wait_until(&what, |window| {
        (0..expected.len()).all(|at| {
            let row = window.try_find(("run-host", at));
            row.is_some_and(|row| row.label() == Some(expected[at]))
        })
    });
}

fn show(h: &mut Harness, at: usize) {
    h.ui(|window, cx| window.click(("run-host", at), cx));
    h.settle();
}

/// All of the output, as the clipboard gets it.
fn output(h: &mut Harness) -> String {
    h.set_clipboard("nothing");
    h.click("run-copy");
    h.clipboard().unwrap()
}

fn commands(server: &TestServer) -> usize {
    let log = server.log();
    log.iter().filter(|l| l.starts_with("exec")).count()
}

#[gpui_kit::test]
async fn each_host_has_its_own_result(cx: &mut TestAppContext) {
    let (good, bad) = (server(0), server(3));
    let (web, db) = (known(&good, "web", "hunter2"), known(&bad, "db", "hunter2"));
    let mut h = running(cx, "check", &[&web, &db]).await;
    wait_hosts(&mut h, &["db, Failed, exit code 3", "web, Done"]);
    assert_eq!(
        h.label("run-summary").as_deref(),
        Some("1 of 2 done, 1 failed")
    );
    assert_eq!(output(&mut h), "check: 3\n");
    show(&mut h, 1);
    assert_eq!(h.label("run-status").as_deref(), Some("web: Done"));
    assert_eq!(output(&mut h), "check: 0\n");
    // The keyboard moves between them too.
    h.press("up");
    assert_eq!(output(&mut h), "check: 3\n");
    good.wait_until_idle();
    bad.wait_until_idle();
}

#[gpui_kit::test]
async fn nothing_runs_until_hosts_are_chosen(cx: &mut TestAppContext) {
    let server = server(0);
    let (web, db) = (
        known(&server, "web", "hunter2"),
        known(&server, "db", "hunter2"),
    );
    let mut h = choosing(cx, "echo one\ntwo", &[&web, &db]).await;
    assert_eq!(h.label("run-start").as_deref(), Some("Choose a host"));
    h.click("run-start");
    h.settle();
    assert!(h.exists("run-command"), "still choosing");

    tick(&mut h, &web.0);
    assert_eq!(h.label("run-start").as_deref(), Some("Run on 1 host"));
    // Searching for something else does not hide what is chosen.
    h.fill("run-search", "db");
    let shown = |h: &mut Harness, host: &Host| h.exists(format!("run-on-{}", host.id));
    assert!(shown(&mut h, &web.0) && shown(&mut h, &db.0));
    tick(&mut h, &web.0);
    assert!(!shown(&mut h, &web.0) && shown(&mut h, &db.0));
    h.fill("run-search", "nothing");
    assert_eq!(h.label("run-empty").as_deref(), Some("No matching hosts"));
    h.fill("run-search", "");
    h.click("run-all");
    assert_eq!(h.label("run-start").as_deref(), Some("Run on 2 hosts"));
    h.click("run-all");
    assert_eq!(h.label("run-start").as_deref(), Some("Choose a host"));
    assert_eq!(server.open_connections(), 0);

    tick(&mut h, &db.0);
    h.click("run-start");
    wait_hosts(&mut h, &["db, Done"]);
    assert!(server.log().contains(&"exec echo one\ntwo".into()));
    assert_eq!(commands(&server), 1);
}

#[gpui_kit::test]
async fn one_host_cannot_be_reached(cx: &mut TestAppContext) {
    let server = server(0);
    let web = known(&server, "web", "hunter2");
    let mut gone = known(&server, "gone", "hunter2");
    // A port that was free a moment ago.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    gone.0.port = free.local_addr().unwrap().port();
    drop(free);
    let mut h = running(cx, "check", &[&web, &gone]).await;
    wait_hosts(&mut h, &["gone, Could not connect", "web, Done"]);
    assert!(h.label("session-ended").unwrap().contains("refused"));
    assert!(!h.exists("session-close"), "only the tab can be closed");
    // Its settings are one click away, and so is the way back.
    h.click("session-edit");
    h.settle();
    h.fill("host-port", &server.port.to_string());
    h.click("host-save");
    h.settle();
    assert_eq!(commands(&server), 1);
    // Uses what is saved by now.
    h.click("reconnect");
    wait_hosts(&mut h, &["gone, Done", "web, Done"]);
    assert_eq!(output(&mut h), "check: 0\n");
}

#[gpui_kit::test]
async fn questions_wait_while_others_go_on(cx: &mut TestAppContext) {
    let (first, second) = (server(0), server(0));
    let web = known(&first, "web", "hunter2");
    let mut new = known(&second, "new", "hunter2");
    new.0.auth = Auth::Password(None);
    // Not known yet.
    new.1.address = "elsewhere".into();
    let mut h = running(cx, "check", &[&web, &new]).await;
    wait_hosts(&mut h, &["new, Needs your answer", "web, Done"]);
    assert_eq!(
        h.label("run-summary").as_deref(),
        Some("1 of 2 done, 1 waiting for you")
    );
    h.click("server-accept");
    h.wait_shown("ask-0");
    // The keyboard is in the field already.
    h.type_line("hunter2");
    wait_hosts(&mut h, &["new, Done", "web, Done"]);
    let saved = h.saved().await.known_servers;
    assert!(
        saved
            .iter()
            .any(|s| s.port == second.port && s.address == "127.0.0.1")
    );
}

#[gpui_kit::test]
async fn a_changed_identity_blocks_only_that_host(cx: &mut TestAppContext) {
    let (first, second) = (server(0), server(0));
    let web = known(&first, "web", "hunter2");
    let mut odd = known(&second, "odd", "hunter2");
    odd.1.fingerprint = first.fingerprint();
    let mut h = running(cx, "check", &[&web, &odd]).await;
    wait_hosts(&mut h, &["odd, Different identity", "web, Done"]);
    assert!(h.exists("server-changed") && !h.exists("session-close"));
    assert_eq!(commands(&second), 0);
    assert!(!second.log().iter().any(|l| l.contains("password")));

    // The rest of it is further down in a window this small.
    h.ui(|window, cx| {
        window.scroll("card", ScrollDelta::Pixels(point(px(0.), px(-500.))), cx);
    });
    h.click("server-replace");
    h.settle();
    h.click("ok");
    wait_hosts(&mut h, &["odd, Done", "web, Done"]);
    assert_eq!((commands(&first), commands(&second)), (1, 1));
}

#[gpui_kit::test]
async fn stopping_one_and_all(cx: &mut TestAppContext) {
    let server = server(0);
    let hosts = ["a", "b", "c"].map(|name| known(&server, name, "hunter2"));
    let hosts: Vec<_> = hosts.iter().collect();
    let mut h = running(cx, "wait", &hosts).await;
    wait_hosts(&mut h, &["a, Running", "b, Running", "c, Running"]);
    h.click("home");
    let marks = h.ui(|window, _| window.find_all("connected").len());
    assert_eq!(marks, 3, "the hosts show it too");
    h.click(("tab", 0usize));
    show(&mut h, 1);
    h.click("run-stop");
    wait_hosts(&mut h, &["a, Running", "b, Stopped", "c, Running"]);
    server.wait_for_log("signal TERM");
    assert_eq!(server.open_connections(), 2);
    h.click("run-stop-all");
    wait_hosts(&mut h, &["a, Stopped", "b, Stopped", "c, Stopped"]);
    assert_eq!(
        h.label("run-summary").as_deref(),
        Some("0 of 3 done, 3 stopped")
    );
    server.wait_until_idle();

    h.click("run-again");
    wait_hosts(&mut h, &["a, Stopped", "b, Running", "c, Stopped"]);
    assert_eq!(commands(&server), 4);
}

#[gpui_kit::test]
async fn endless_output_stays_small_and_can_be_stopped(cx: &mut TestAppContext) {
    let server = server(0);
    let web = known(&server, "web", "hunter2");
    let mut h = running(cx, "forever", &[&web]).await;
    h.wait_shown("run-cut");
    let text = output(&mut h);
    assert!((100_000..300_000).contains(&text.len()), "{}", text.len());
    assert!(text.starts_with("more\n"));
    h.click("run-stop");
    wait_hosts(&mut h, &["web, Stopped"]);
    server.wait_until_idle();
}

#[gpui_kit::test]
async fn output_cannot_control_anything(cx: &mut TestAppContext) {
    let server = server(0);
    let web = known(&server, "web", "hunter2");
    let mut h = running(
        cx,
        "echo \\e[31mred\\e[0m\\n\\e]52;c;aGk=\\e\\\\nend",
        &[&web],
    )
    .await;
    wait_hosts(&mut h, &["web, Done"]);
    assert_eq!(output(&mut h), "red\n\nend\n");
}

#[gpui_kit::test]
async fn closing_asks_while_something_runs(cx: &mut TestAppContext) {
    let server = server(0);
    let (web, db) = (
        known(&server, "web", "hunter2"),
        known(&server, "db", "hunter2"),
    );
    let mut h = running(cx, "wait", &[&web, &db]).await;
    wait_hosts(&mut h, &["db, Running", "web, Running"]);
    // The first tab has the keyboard already.
    h.press(shortcut::CLOSE);
    h.settle();
    h.click("cancel");
    h.settle();
    wait_hosts(&mut h, &["db, Running", "web, Running"]);
    h.page("lock");
    h.settle();
    h.click("cancel");
    h.settle();
    h.click(("tab", 0usize));
    h.click("close-tab");
    h.settle();
    h.click("ok");
    h.settle();
    assert!(h.exists("new-host"));
    server.wait_until_idle();
    let signals = server.log().iter().filter(|l| *l == "signal TERM").count();
    assert_eq!(signals, 2);
    assert_eq!(
        server
            .log()
            .iter()
            .filter(|l| l.starts_with("exec"))
            .count(),
        2
    );
}

#[gpui_kit::test]
async fn a_finished_tab_closes_without_a_question(cx: &mut TestAppContext) {
    let server = server(0);
    let web = known(&server, "web", "hunter2");
    let mut h = running(cx, "check", &[&web]).await;
    wait_hosts(&mut h, &["web, Done"]);
    // Other tabs work next to it.
    h.connect(&web.0);
    h.wait_screen("$");
    h.press("ctrl-tab");
    h.settle();
    assert!(h.exists("run-summary"));
    h.press(shortcut::CLOSE);
    h.settle();
    h.wait_screen("$");
    h.type_line("hello");
    h.wait_screen("got: hello");
    assert!(!h.exists("run-summary"));
}

#[gpui_kit::test]
async fn closing_the_window_ends_commands_first(cx: &mut TestAppContext) {
    let server = server(0);
    let web = known(&server, "web", "hunter2");
    let mut h = running(cx, "wait", &[&web]).await;
    wait_hosts(&mut h, &["web, Running"]);
    assert!(!h.close_window());
    h.settle();
    h.click("ok");
    h.wait_closed();
    server.wait_for_log("signal TERM");
}

#[gpui_kit::test]
async fn commands_can_be_refused(cx: &mut TestAppContext) {
    let server = TestServer::start(Rules {
        password: Some("hunter2"),
        no_commands: true,
        ..Default::default()
    });
    let web = known(&server, "web", "hunter2");
    let mut h = running(cx, "check", &[&web]).await;
    wait_hosts(&mut h, &["web, Did not run"]);
    assert_eq!(
        h.label("session-ended").as_deref(),
        Some("The server did not run the command.")
    );
}

#[gpui_kit::test]
async fn without_hosts_there_is_nothing_to_choose(cx: &mut TestAppContext) {
    let mut h = choosing(cx, "check", &[]).await;
    assert_eq!(h.label("run-empty").as_deref(), Some("No hosts yet"));
    h.click("run-cancel");
    assert!(h.exists("new-snippet"));
}

/// What copying takes from the output.
fn selected(h: &mut Harness) -> String {
    h.set_clipboard("nothing");
    h.press(common::shortcut::COPY_TEXT);
    h.clipboard().unwrap()
}

/// Waits until this many lines of output are shown.
fn wait_lines(h: &mut Harness, lines: usize) {
    h.wait_shown("run-output");
    while output(h).lines().count() < lines {
        std::thread::sleep(Duration::from_millis(5));
    }
    h.pass(Duration::from_secs(1));
}

#[gpui_kit::test]
async fn a_selection_stays_while_more_arrives(cx: &mut TestAppContext) {
    let server = server(0);
    let web = known(&server, "web", "hunter2");
    let mut h = running(cx, "count", &[&web]).await;
    wait_lines(&mut h, 30);
    h.click("run-output");
    h.press(common::shortcut::SELECT_ALL);
    let first = selected(&mut h);
    assert!(first.starts_with("line 1\nline 2\n"), "{first}");
    let lines = first.lines().count();
    wait_lines(&mut h, lines + 20);
    assert_eq!(selected(&mut h), first);
    // One made upwards goes on upwards.
    h.press(common::shortcut::TO_START);
    for key in ["down", "down", "down", "shift-up"] {
        h.press(key);
    }
    assert_eq!(selected(&mut h), "line 3\n");
    wait_lines(&mut h, lines + 40);
    h.press("shift-up");
    assert_eq!(selected(&mut h), "line 2\nline 3\n");
    h.click("run-stop");
    wait_hosts(&mut h, &["web, Stopped"]);
}
