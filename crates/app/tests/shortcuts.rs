//! Tabs answer to the keys that people know from browsers.

mod common;

use common::{Harness, known, server::TestServer, shortcut};
use gpui_kit::TestAppContext;
use plainshell::settings::Settings;
use plainshell_vault::{Contents, Host};

/// The key for a tab by its number.
fn number(key: &str) -> String {
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    format!("{modifier}-{key}")
}

/// With servers of these names, and nothing open.
async fn with(cx: &TestAppContext, server: &TestServer, names: &[&str]) -> (Harness, Vec<Host>) {
    let (hosts, mut servers): (Vec<_>, Vec<_>) = names
        .iter()
        .map(|name| known(server, name, "hunter2"))
        .unzip();
    servers.truncate(1);
    let contents = Contents {
        hosts: hosts.clone(),
        known_servers: servers,
        ..Default::default()
    };
    (Harness::unlocked(cx, contents).await, hosts)
}

fn tabs(h: &mut Harness) -> usize {
    (0..20usize).take_while(|at| h.exists(("tab", *at))).count()
}

/// Which server the tab in front is for.
fn front(h: &mut Harness) -> String {
    let title = h.title();
    title.split(' ').next().unwrap().to_owned()
}

#[gpui_kit::test]
async fn a_new_tab_asks_for_the_server(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = with(cx, &server, &["db", "mail", "web"]).await;
    h.press(shortcut::NEW_TAB);
    h.settle();
    assert!(h.offers("db") && h.offers("mail") && h.offers("web"));
    assert!(h.offers("New host"));
    h.pick("mail");
    h.wait_screen("$");
    assert_eq!((tabs(&mut h), front(&mut h)), (1, "mail".into()));

    // In a terminal too, and there the same server comes first.
    h.press(shortcut::NEW_TAB);
    h.settle();
    h.press("enter");
    h.settle();
    h.wait_screen("$");
    assert_eq!((tabs(&mut h), front(&mut h)), (2, "mail".into()));

    h.press(shortcut::NEW_TAB);
    h.settle();
    h.press("escape");
    h.settle();
    assert_eq!(tabs(&mut h), 2);

    // The button next to the tabs does the same.
    h.click("new-tab");
    h.settle();
    assert!(h.offers("web") && !h.offers("Settings"));
}

#[gpui_kit::test]
async fn a_closed_tab_can_come_back(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, hosts) = with(cx, &server, &["db", "web"]).await;
    // Nothing to close, and nothing to bring back.
    h.press(shortcut::CLOSE_TAB);
    h.press(shortcut::REOPEN);
    h.settle();
    assert!(h.is_open());
    assert_eq!(tabs(&mut h), 0);

    h.connect(&hosts[0]);
    h.wait_screen("$");
    h.connect(&hosts[1]);
    h.wait_screen("$");
    h.press(shortcut::CLOSE_TAB);
    h.settle();
    assert_eq!((tabs(&mut h), front(&mut h)), (1, "db".into()));
    h.press(shortcut::CLOSE_TAB);
    h.settle();
    assert_eq!(tabs(&mut h), 0);
    assert!(
        !server.log().iter().any(|e| e.contains("typed")),
        "the server got the key"
    );

    // The last one first.
    for name in ["db", "web"] {
        h.press(shortcut::REOPEN);
        h.settle();
        h.wait_screen("$");
        assert_eq!(front(&mut h), name);
    }
    h.press(shortcut::REOPEN);
    h.settle();
    assert_eq!(tabs(&mut h), 2);
}

#[gpui_kit::test]
async fn files_come_back_as_files(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, hosts) = with(cx, &server, &["db", "web"]).await;
    h.connect(&hosts[1]);
    h.wait_screen("$");
    h.open_files(&hosts[0]);
    h.press(shortcut::CLOSE_TAB);
    h.settle();
    assert_eq!(front(&mut h), "web");
    h.press(shortcut::REOPEN);
    h.wait_shown("remote");
    assert_eq!(front(&mut h), "db");

    // A server that was deleted meanwhile is left out.
    h.press(shortcut::CLOSE_TAB);
    h.settle();
    h.select(&hosts[0]);
    h.click(format!("edit-{}", hosts[0].id));
    h.click("host-delete");
    h.settle();
    h.click("ok");
    h.settle();
    h.press(shortcut::REOPEN);
    h.settle();
    assert_eq!(tabs(&mut h), 1);
}

#[gpui_kit::test]
async fn tabs_have_numbers(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, hosts) = with(cx, &server, &["a", "b", "c"]).await;
    for host in &hosts {
        h.connect(host);
        h.wait_screen("$");
    }
    // The last ones are on the same keys of a French keyboard.
    for (key, name) in [
        ("1", "a"),
        ("3", "c"),
        ("2", "b"),
        ("9", "c"),
        ("&", "a"),
        ("é", "b"),
        ("ç", "c"),
    ] {
        h.press(&number(key));
        h.settle();
        assert_eq!(front(&mut h), name, "after {key}");
    }
    // There is no such tab.
    h.press(&number("7"));
    h.settle();
    assert_eq!(front(&mut h), "c");

    for (key, name) in [
        ("ctrl-pageup", "b"),
        ("ctrl-pageup", "a"),
        ("ctrl-pagedown", "b"),
        ("alt-home", "Plainshell"),
        ("ctrl-pagedown", "b"),
        ("alt-home", "Plainshell"),
    ] {
        h.press(key);
        h.settle();
        assert_eq!(front(&mut h), name, "after {key}");
    }
    h.press(&number("1"));
    h.settle();
    assert_eq!(front(&mut h), "a", "from a page");
}

#[gpui_kit::test]
async fn programs_can_have_these_keys(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, hosts) = with(cx, &server, &["web"]).await;
    h.page("settings");
    h.click("tab-keys");
    assert!(!h.ui(|_, cx| Settings::get(cx).tab_keys));
    h.connect(&hosts[0]);
    h.wait_screen("$");
    h.press("ctrl-t");
    h.press("ctrl-w");
    server.wait_until_logged(|log| {
        let has = |key: &str| {
            log.iter()
                .any(|e| e.starts_with("typed") && e.contains(key))
        };
        has("\\u{14}") && has("\\u{17}")
    });
    assert!(!h.exists("command"));
    assert_eq!(tabs(&mut h), 1);
    // The longer ones always work.
    h.press(shortcut::CLOSE);
    h.settle();
    assert_eq!(tabs(&mut h), 0);
    // Elsewhere nobody else wants them.
    h.press(shortcut::NEW_TAB);
    h.settle();
    assert!(h.offers("web"));
}
