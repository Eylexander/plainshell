mod common;

use common::{Harness, connected, host, known, server::TestServer, shortcut, snippet};
use gpui_kit::{TestAppContext, test::TestWindowExt};
use plainshell_vault::{Contents, Host, Snippet};

/// Two hosts that work, and some snippets.
async fn start(cx: &TestAppContext, server: &TestServer, snippets: &[Snippet]) -> (Harness, Host) {
    let (web, saved) = known(server, "web", "hunter2");
    let (mut db, _) = known(server, "db", "hunter2");
    db.group = Some("Storage".into());
    db.tags = vec!["postgres".into()];
    let contents = Contents {
        hosts: vec![web.clone(), db],
        known_servers: vec![saved],
        snippets: snippets.into(),
        ..Default::default()
    };
    (Harness::unlocked(cx, contents).await, web)
}

fn connect(h: &mut Harness, host: &Host) {
    h.connect(host);
    h.wait_screen("$");
}

fn typed(server: &TestServer) -> String {
    let log = server.log();
    log.into_iter().filter(|l| l.starts_with("typed")).collect()
}

#[gpui_kit::test]
async fn the_shortcut_works_everywhere(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web) = start(cx, &server, &[]).await;
    // Before anything has been clicked.
    h.palette();
    h.press("escape");
    h.settle();
    assert!(!h.exists("command"));

    // From a field, a page, and after what had the keyboard is gone.
    h.fill("search", "w");
    h.palette();
    h.press("escape");
    h.settle();
    h.ui(|window, cx| window.input("eb", cx));
    assert_eq!(h.field("search"), "web", "the keyboard went back");
    h.page("new-host");
    h.palette();
    h.press("escape");
    h.settle();
    h.click("host-cancel");
    h.settle();
    h.palette();
    h.press("escape");
    h.settle();

    connect(&mut h, &web);
    h.palette();
    h.press("escape");
    h.settle();
    h.type_line("back");
    h.wait_screen("got: back");

    h.open_files(&web);
    h.palette();
    h.press("escape");
    h.settle();
    h.press(shortcut::CLOSE);
    h.settle();
    h.press(shortcut::CLOSE);
    h.settle();
    assert!(h.exists("new-host"));
    h.palette();
}

#[gpui_kit::test]
async fn finds_hosts_by_anything_saved_about_them(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = start(cx, &server, &[]).await;
    for text in ["DB", "storage", "postgres", "db admin@127"] {
        h.palette();
        h.ui(|window, cx| window.input(text, cx));
        h.settle();
        assert!(h.offers("db") && !h.offers("web"), "{text}");
        h.press("escape");
        h.settle();
        // The first one only clears what was typed.
        if h.exists("command") {
            h.press("escape");
            h.settle();
        }
    }
    h.palette();
    // Without drawing in between, as when someone types fast.
    h.ui(|window, cx| {
        window.input("postg", cx);
        window.press("enter", cx);
    });
    h.wait_screen("$");
    assert_eq!(h.label("terminal").as_deref(), Some("db"));
    h.type_line("hello");
    h.wait_screen("got: hello");
}

#[gpui_kit::test]
async fn opens_files(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = start(cx, &server, &[]).await;
    h.palette();
    h.pick("Files on web");
    h.wait_path(common::Side::Remote, common::server::sftp::HOME);
}

#[gpui_kit::test]
async fn enter_twice_inserts_and_runs_nothing(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let disk = snippet("Disk", "df -h");
    let (mut h, web) = start(cx, &server, &[disk]).await;
    connect(&mut h, &web);
    h.palette();
    h.ui(|window, cx| window.input("disk", cx));
    h.press("enter");
    h.settle();
    assert_eq!(h.label("palette-snippet").as_deref(), Some("df -h"));
    assert!(h.offers("Insert in web") && h.offers("Run in web"));
    h.press("enter");
    server.wait_for_log("typed \"df -h\"");
    h.settle();
    assert!(!h.exists("command"));
    // The keyboard is in the terminal, so the command can be finished.
    h.type_line(" /srv");
    h.wait_screen("got: df -h /srv");
}

#[gpui_kit::test]
async fn without_a_terminal_a_snippet_goes_to_the_hosts(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let disk = snippet("Disk", "df -h");
    let (mut h, web) = start(cx, &server, &[disk]).await;
    connect(&mut h, &web);
    h.type_line("exit");
    h.wait_shown("reconnect");
    h.palette();
    h.pick("Disk");
    assert_eq!(h.label("run-command").as_deref(), Some("df -h"));

    // With one, that is one more choice.
    h.click(("tab", 0usize));
    h.click("reconnect");
    h.wait_until("the new session", |window| {
        window.try_find("reconnect").is_none()
    });
    h.palette();
    h.pick("Disk");
    assert!(h.offers("Insert in web"));
    h.pick("Run on hosts\u{2026}");
    assert_eq!(h.label("run-command").as_deref(), Some("df -h"));
}

#[gpui_kit::test]
async fn enter_twice_at_once_runs_nothing_either(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let disk = snippet("Disk", "df -h");
    let (mut h, web) = start(cx, &server, &[disk]).await;
    connect(&mut h, &web);
    h.palette();
    h.ui(|window, cx| {
        window.input("disk", cx);
        for _ in 0..3 {
            window.press("enter", cx);
        }
    });
    h.settle();
    assert!(!typed(&server).contains("\\r"));
    assert_eq!(server.open_connections(), 1);
}

#[gpui_kit::test]
async fn running_a_snippet_presses_enter(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let both = snippet("Both", "first\nsecond");
    let (mut h, web) = start(cx, &server, std::slice::from_ref(&both)).await;
    connect(&mut h, &web);
    // Also from a page that covers the terminal.
    h.page("snippets");
    h.click(format!("snippet-run-{}", both.id));
    h.settle();
    h.pick("Run in web");
    h.wait_screen("got: second");
    server.wait_for_log("typed \"first\\rsecond\\r\"");

    h.type_line("print \\e[?2004hready");
    h.wait_screen("\nready");
    h.palette();
    h.pick("Both");
    h.pick("Run in web");
    server.wait_for_log("typed \"\\u{1b}[200~first\\nsecond\\u{1b}[201~\\r\"");
}

#[gpui_kit::test]
async fn inserting_several_lines_asks_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let both = snippet("Both", "first\nsecond");
    let (mut h, web) = start(cx, &server, &[both]).await;
    connect(&mut h, &web);
    for button in ["cancel", "ok"] {
        h.palette();
        h.pick("Both");
        h.pick("Insert in web");
        assert_eq!(h.label("paste-preview").as_deref(), Some("first\nsecond"));
        assert!(!typed(&server).contains("first"));
        h.click(button);
        h.settle();
    }
    server.wait_for_log("typed \"first\\rsecond\"");
    h.type_line(" third");
    h.wait_screen("got: second third");
}

#[gpui_kit::test]
async fn the_terminal_menu_lists_snippets(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.ui(|window, cx| window.right_click("terminal", cx));
    h.choose("Snippets\u{2026}");
    assert!(h.offers("New snippet") && !h.offers("web"));
    h.pick("New snippet");
    assert!(h.exists("snippet-name"));
}

#[gpui_kit::test]
async fn actions_go_where_they_say(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web) = start(cx, &server, &[]).await;
    for (action, shown) in [
        ("New host", "host-address"),
        ("New snippet", "snippet-name"),
        ("Snippets", "snippets-empty"),
        ("Keys", "keys-empty"),
    ] {
        h.palette();
        h.pick(action);
        assert!(h.exists(shown), "{action}");
    }
    h.palette();
    for action in ["Back to tabs", "Close tab", "Find", "Open files"] {
        h.ui(|window, cx| window.input(action, cx));
        h.settle();
        assert!(!h.offers(action), "there is no tab for {action}");
        h.press("escape");
        h.settle();
    }
    h.press("escape");
    h.settle();

    connect(&mut h, &web);
    h.palette();
    h.pick("Find");
    assert!(h.exists("find-text"));
    h.press("escape");
    h.palette();
    h.pick("Split right");
    h.settle();
    h.press("enter");
    h.wait_screens("two terminals", |shown| {
        shown.len() == 2 && shown.iter().all(|text| text.contains('$'))
    });
    h.palette();
    h.pick("Close tab");
    h.wait_screen("$");
    h.palette();
    h.pick("Open files");
    h.wait_path(common::Side::Remote, common::server::sftp::HOME);
    h.palette();
    h.pick("Previous tab");
    h.wait_screen("$");
    h.palette();
    h.pick("Next tab");
    h.wait_path(common::Side::Remote, common::server::sftp::HOME);
    h.palette();
    h.pick("Keys");
    h.palette();
    h.pick("Back to tabs");
    assert!(h.exists("local"));
    h.page("keys");
    h.click(("tab", 1usize));
    assert!(h.exists("local") && !h.exists("keys"));
    h.palette();
    h.pick("Open terminal");
    h.wait_screen("$");
    h.palette();
    h.pick("Lock");
    h.settle();
    h.click("ok");
    h.wait_for("gate-submit").await;
}

#[gpui_kit::test]
async fn unsaved_changes_are_not_lost(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = start(cx, &server, &[]).await;
    h.page("new-host");
    h.fill("host-address", "half");
    h.palette();
    h.pick("Keys");
    h.settle();
    assert!(h.exists("cancel"));
    h.click("cancel");
    h.settle();
    assert_eq!(h.field("host-address"), "half");
}

#[gpui_kit::test]
async fn questions_and_the_locked_screen_ignore_it(cx: &mut TestAppContext) {
    let contents = Contents {
        hosts: vec![host("web")],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.page("new-host");
    h.fill("host-address", "half");
    h.click("host-cancel");
    h.settle();
    h.press(shortcut::PALETTE);
    h.settle();
    assert!(!h.exists("command") && h.exists("cancel"));
    h.click("ok");
    h.settle();

    h.page("lock");
    h.wait_for("gate-submit").await;
    h.press(shortcut::PALETTE);
    h.settle();
    assert!(!h.exists("command"));
}

#[gpui_kit::test]
async fn open_tabs_can_be_found_by_what_they_do(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web) = start(cx, &server, &[]).await;
    h.palette();
    assert!(!h.offers("Tab 1: web"));
    h.press("escape");
    h.settle();
    connect(&mut h, &web);
    h.type_line("print \\e]0;backup\\aone");
    h.wait_screen("one\n");
    h.connect(&web);
    h.wait_screen("$");
    h.page("keys");

    h.palette();
    // The saved server still comes first, so Enter opens a new connection as before.
    h.pick("Tab 1: web, backup");
    h.wait_screen("one\n");
    assert_eq!(server.open_connections(), 2);
    h.palette();
    h.ui(|window, cx| window.input("backup", cx));
    h.settle();
    h.press("enter");
    h.settle();
    h.wait_screen("one\n");
    assert_eq!(server.open_connections(), 2);
}
