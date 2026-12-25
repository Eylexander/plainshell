mod common;

use common::{Harness, known, row, server::TestServer, shortcut};
use gpui_kit::{TestAppContext, VisualTestContext, test::TestWindowExt};
use plainshell_vault::{Contents, Host};

async fn two_hosts(cx: &TestAppContext, server: &TestServer) -> (Harness, Host, Host) {
    let (web, saved) = known(server, "web", "hunter2");
    let (db, _) = known(server, "db", "hunter2");
    let contents = Contents {
        hosts: vec![web.clone(), db.clone()],
        known_servers: vec![saved],
        ..Default::default()
    };
    (Harness::unlocked(cx, contents).await, web, db)
}

#[gpui_kit::test]
async fn one_click_only_selects(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    let connect = |host: &Host| format!("connect-{}", host.id);
    h.click(row(&web));
    assert!(h.exists(connect(&web)) && !h.exists(connect(&db)));
    h.click(row(&db));
    assert!(!h.exists(connect(&web)) && h.exists(connect(&db)));
    assert!(h.exists("home"));

    h.click(connect(&db));
    h.wait_screen("welcome");
    assert_eq!(server.open_connections(), 1);
}

#[gpui_kit::test]
async fn enter_in_the_search_box_connects(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, _) = two_hosts(cx, &server).await;
    h.fill("search", "we");
    h.press("enter");
    h.wait_screen("welcome");
    assert_eq!(h.label("terminal"), Some(web.name));
    // The keyboard is in the terminal now.
    h.type_line("hello");
    h.wait_screen("got: hello");

    // Nothing matches, so nothing happens.
    h.fill("search", "nothing");
    h.press("enter");
    h.settle();
    assert_eq!(server.open_connections(), 1);
}

#[gpui_kit::test]
async fn tabs_are_separate_sessions(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    h.double_click(row(&web));
    h.wait_screen("$");
    h.type_line("one");
    h.wait_screen("got: one");

    h.double_click(row(&db));
    h.wait_screen("$");
    h.type_line("two");
    h.wait_screen("got: two");
    assert_eq!(h.label("terminal").as_deref(), Some("db"));
    assert!(!h.screens()[0].contains("got: one"));

    h.press("ctrl-tab");
    h.wait_screen("got: one");
    h.type_line("still here");
    h.wait_screen("got: still here");
    h.press("ctrl-shift-tab");
    h.wait_screen("got: two");

    // Editing a host covers the terminals without ending them.
    h.click(row(&web));
    h.click(format!("edit-{}", web.id));
    assert!(h.exists("host-name") && !h.exists("terminal"));
    h.click("host-cancel");
    h.wait_screen("got: two");
    assert_eq!(server.open_connections(), 2);

    h.press(shortcut::CLOSE);
    h.wait_screen("got: one");
    h.type_line("last");
    h.wait_screen("got: last");
    h.press(shortcut::CLOSE);
    h.settle();
    assert!(h.exists("home"));
    server.wait_until_idle();
}

#[gpui_kit::test]
async fn splitting_opens_the_same_host_beside_it(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    h.double_click(row(&db));
    h.wait_screen("$");
    h.double_click(row(&web));
    h.wait_screen("$");
    h.type_line("left");
    h.wait_screen("got: left");

    h.press(shortcut::SPLIT_RIGHT);
    h.wait_screens("two terminals", |shown| {
        shown.len() == 2 && shown.iter().all(|text| text.contains('$'))
    });
    let names = h.ui(|window, _| {
        let shown = window.find_all("terminal");
        shown
            .iter()
            .map(|e| e.label() == Some("web"))
            .collect::<Vec<_>>()
    });
    assert_eq!(names, [true, true]);
    assert_eq!(server.open_connections(), 3);
    h.type_line("right");
    h.wait_screens("the new one to answer", |shown| {
        shown[1].contains("got: right")
    });
    let screens = h.screens();
    assert!(screens[0].contains("got: left") && !screens[0].contains("right"));

    // A host opened now joins the side in use.
    h.double_click(row(&db));
    h.wait_until("a tab on the right", |window| {
        let shown = window.find_all("terminal");
        shown.len() == 2 && shown[0].label() == Some("web") && shown[1].label() == Some("db")
    });

    h.press(shortcut::CLOSE);
    h.settle();
    h.press(shortcut::CLOSE);
    h.settle();
    assert_eq!(h.screens().len(), 1);
    assert!(h.screens()[0].contains("got: left"));
}

#[gpui_kit::test]
async fn locking_with_open_connections_asks_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, _) = two_hosts(cx, &server).await;
    h.double_click(row(&web));
    h.wait_screen("$");
    h.click("lock");
    h.settle();
    h.click("cancel");
    h.settle();
    h.type_line("still here");
    h.wait_screen("got: still here");

    h.click("lock");
    h.settle();
    h.click("ok");
    h.wait_for("gate-submit").await;
    server.wait_until_idle();
}

#[gpui_kit::test]
async fn closing_the_window_with_open_connections_asks_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, _) = two_hosts(cx, &server).await;
    let close = |h: &Harness| VisualTestContext::from_window(h.window, &h.cx).simulate_close();
    h.double_click(row(&web));
    h.wait_screen("$");
    assert!(!close(&h), "asks instead of closing");
    h.settle();
    h.click("cancel");
    h.settle();
    assert_eq!(server.open_connections(), 1);

    h.type_line("exit");
    h.wait_shown("reconnect");
    assert!(close(&h), "nothing is left to lose");
}

#[gpui_kit::test]
async fn both_menus_reach_the_terminal(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, _) = two_hosts(cx, &server).await;
    h.double_click(row(&web));
    h.wait_screen("$");
    h.ui(|window, cx| window.right_click("terminal", cx));
    h.choose("Find");
    assert!(h.exists("find-text"));
    h.press("escape");

    h.click("menu");
    h.choose("Close");
    assert!(h.exists("home"));

    h.double_click(row(&web));
    h.wait_screen("$");
    h.click("menu");
    h.choose("Split right");
    h.wait_screens("two terminals", |shown| {
        shown.len() == 2 && shown.iter().all(|text| text.contains('$'))
    });
}
