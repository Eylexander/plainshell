mod common;

use common::{Harness, known, server::TestServer, shortcut};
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
    h.select(&web);
    assert!(h.exists(connect(&web)) && !h.exists(connect(&db)));
    h.select(&db);
    assert!(!h.exists(connect(&web)) && h.exists(connect(&db)));
    assert!(h.exists("new-host"));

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
    h.click("home");
    h.fill("search", "nothing");
    h.press("enter");
    h.settle();
    assert_eq!(server.open_connections(), 1);
}

#[gpui_kit::test]
async fn tabs_are_separate_sessions(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    h.connect(&web);
    h.wait_screen("$");
    h.type_line("one");
    h.wait_screen("got: one");

    h.connect(&db);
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
    h.select(&web);
    h.click(format!("edit-{}", web.id));
    assert!(h.exists("host-name") && !h.exists("terminal"));
    h.click("host-cancel");
    assert!(h.exists("new-host"));
    h.click(("tab", 1usize));
    h.wait_screen("got: two");
    assert_eq!(server.open_connections(), 2);

    h.press(shortcut::CLOSE);
    h.wait_screen("got: one");
    h.type_line("last");
    h.wait_screen("got: last");
    h.press(shortcut::CLOSE);
    h.settle();
    assert!(h.exists("new-host"));
    server.wait_until_idle();
}

#[gpui_kit::test]
async fn enter_splits_with_the_same_host(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    h.connect(&db);
    h.wait_screen("$");
    h.connect(&web);
    h.wait_screen("$");
    h.type_line("left");
    h.wait_screen("got: left");

    h.press(shortcut::SPLIT_RIGHT);
    h.settle();
    h.press("enter");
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

    // A host opened now gets a tab of its own.
    h.connect(&db);
    h.wait_screen("$");
    assert_eq!(h.label("terminal").as_deref(), Some("db"));
    assert!(h.exists(("tab", 2usize)));
    h.press(shortcut::CLOSE);
    h.settle();

    // Closing takes one side at a time, then the tab.
    assert_eq!(h.screens().len(), 2);
    h.press(shortcut::CLOSE);
    h.wait_screen("got: left");
    h.type_line("again");
    h.wait_screen("got: again");
    h.press(shortcut::CLOSE);
    h.settle();
    assert_eq!(h.label("terminal").as_deref(), Some("db"));
    assert!(!h.exists(("tab", 1usize)));
}

#[gpui_kit::test]
async fn three_side_by_side_all_stay_in_view(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, _) = two_hosts(cx, &server).await;
    h.connect(&web);
    h.wait_screen("$");
    for (count, split) in [(2, shortcut::SPLIT_RIGHT), (3, shortcut::SPLIT_DOWN)] {
        h.press(split);
        h.settle();
        h.press("enter");
        h.wait_screens("one more", |shown| {
            shown.len() == count && shown.iter().all(|text| text.contains('$'))
        });
    }
    // The button in the strip closes all of them.
    h.click("close-tab");
    h.settle();
    assert!(h.exists("new-host") && !h.exists(("tab", 0usize)));
    server.wait_until_idle();
}

#[gpui_kit::test]
async fn the_strip_shows_and_closes_tabs(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    for (host, text) in [(&web, "one"), (&db, "two"), (&web, "three")] {
        h.connect(host);
        h.wait_screen("$");
        h.type_line(text);
        h.wait_screen(&format!("got: {text}"));
    }
    assert_eq!(h.label(("tab", 1usize)).as_deref(), Some("db, connected"));
    h.click(("tab", 0usize));
    h.wait_screen("got: one");
    h.type_line("typed at once");
    h.wait_screen("got: typed at once");

    // One in front of it, and one behind it that stays out of view.
    h.middle_click(("tab", 1usize));
    h.wait_screen("got: one");
    h.click(("tab", 1usize));
    h.wait_screen("got: three");
    h.middle_click(("tab", 0usize));
    h.wait_screen("got: three");
    assert_eq!(server.open_connections(), 1);

    // From the pages back to it, with the mouse and without.
    h.click("home");
    h.press("tab");
    for _ in 0..20 {
        let there = h.ui(|w, _| w.find(("tab", 0usize)).focused() == Some(true));
        if there {
            break;
        }
        h.press("tab");
    }
    h.press("enter");
    h.wait_screen("got: three");
    h.click("home");
    assert!(h.exists("new-host") && !h.exists("terminal"));
    h.press("ctrl-tab");
    h.wait_screen("got: three");
    h.click("home");
    h.middle_click(("tab", 0usize));
    assert!(h.exists("new-host") && !h.exists(("tab", 0usize)));
    server.wait_until_idle();
}

#[gpui_kit::test]
async fn a_tab_does_not_discard_changes_unasked(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, _) = two_hosts(cx, &server).await;
    h.connect(&web);
    h.wait_screen("$");
    h.page("new-host");
    h.fill("host-address", "half");
    h.click(("tab", 0usize));
    h.settle();
    h.click("cancel");
    h.settle();
    assert_eq!(h.field("host-address"), "half");
    h.click(("tab", 0usize));
    h.settle();
    h.click("ok");
    h.settle();
    h.type_line("back");
    h.wait_screen("got: back");
}

#[gpui_kit::test]
async fn many_tabs_stay_in_reach(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, _) = two_hosts(cx, &server).await;
    for _ in 0..12 {
        h.connect(&web);
        h.wait_screen("$");
    }
    for at in [11usize, 0, 6] {
        if at == 0 {
            // Around the end.
            h.press("ctrl-tab");
        } else if at == 6 {
            (0..6).for_each(|_| h.press("ctrl-tab"));
        }
        h.settle();
        h.ui(|window, _| {
            let strip = window.find("tabs").bounds();
            let tab = window.find(("tab", at)).bounds();
            assert!(
                strip.left() <= tab.left() && tab.right() <= strip.right(),
                "{at}: {tab:?} is out of {strip:?}"
            );
            let (new, menu) = (
                window.find("new-tab").bounds(),
                window.find("menu").bounds(),
            );
            assert!(strip.right() <= new.left() && new.right() < menu.left());
            assert!(menu.right() < window.viewport_size().width);
        });
    }
}

#[gpui_kit::test]
async fn locking_with_open_connections_asks_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, _) = two_hosts(cx, &server).await;
    h.connect(&web);
    h.wait_screen("$");
    h.page("lock");
    h.settle();
    h.click("cancel");
    h.settle();
    h.click(("tab", 0usize));
    h.type_line("still here");
    h.wait_screen("got: still here");

    h.page("lock");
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
    h.connect(&web);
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
    h.connect(&web);
    h.wait_screen("$");
    h.ui(|window, cx| window.right_click("terminal", cx));
    h.choose("Find");
    assert!(h.exists("find-text"));
    h.press("escape");

    h.click("menu");
    h.choose("Close");
    assert!(h.exists("new-host"));

    h.connect(&web);
    h.wait_screen("$");
    h.click("menu");
    h.choose("Split right");
    h.pick("db");
    h.wait_screens("two terminals", |shown| {
        shown.len() == 2 && shown.iter().all(|text| text.contains('$'))
    });
}

/// The names of the terminals in view, from left to right.
fn names(h: &mut Harness) -> Vec<String> {
    h.ui(|window, _| {
        let shown = window.find_all("terminal");
        let names = shown.iter().filter_map(|e| e.label());
        names.map(str::to_owned).collect()
    })
}

#[gpui_kit::test]
async fn a_split_can_show_another_host(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, _) = two_hosts(cx, &server).await;
    h.connect(&web);
    h.wait_screen("$");

    h.press(shortcut::SPLIT_RIGHT);
    h.settle();
    assert!(h.offers("web") && h.offers("db"));
    // Leaving the question changes nothing.
    h.press("escape");
    h.settle();
    h.type_line("still here");
    h.wait_screen("got: still here");
    assert_eq!(server.open_connections(), 1);

    h.press(shortcut::SPLIT_RIGHT);
    h.settle();
    h.pick("db");
    h.wait_screens("both", |shown| {
        shown.len() == 2 && shown.iter().all(|text| text.contains('$'))
    });
    assert_eq!(names(&mut h), ["web", "db"]);
    // The new one has the keyboard.
    h.type_line("to db");
    h.wait_screens("the answer", |shown| shown[1].contains("got: to db"));
    assert!(!h.exists(("tab", 1usize)));
}

#[gpui_kit::test]
async fn something_open_can_move_next_to_another(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    h.connect(&db);
    h.wait_screen("$");
    h.type_line("before");
    h.wait_screen("got: before");
    h.connect(&web);
    h.wait_screen("$");
    assert!(h.exists(("tab", 1usize)));

    let shown = |shown: &[&str]| shown.len() == 2 && shown[1].contains("got: before");
    h.press(shortcut::SPLIT_RIGHT);
    h.settle();
    h.pick("Move db here");
    h.wait_screens("the text it had", shown);
    // Its old tab is gone, and it is the same connection as before.
    assert_eq!(names(&mut h), ["web", "db"]);
    assert!(!h.exists(("tab", 1usize)));
    assert_eq!(server.open_connections(), 2);
    h.type_line("after");
    h.wait_screens("the answer", |shown| shown[1].contains("got: after"));

    // Closing still works for each of them.
    h.press(shortcut::CLOSE);
    h.wait_screen("$");
    assert_eq!(names(&mut h), ["web"]);
    h.press(shortcut::CLOSE);
    h.settle();
    assert!(h.exists("new-host"));
    server.wait_until_idle();
}

#[gpui_kit::test]
async fn one_of_several_can_move_out_of_its_tab(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    h.connect(&db);
    h.wait_screen("$");
    h.press(shortcut::SPLIT_RIGHT);
    h.settle();
    h.press("enter");
    let two = |shown: &[&str]| shown.len() == 2 && shown.iter().all(|text| text.contains('$'));
    h.wait_screens("two", two);
    h.connect(&web);
    h.wait_screen("$");
    h.press(shortcut::SPLIT_DOWN);
    h.settle();
    // Both have the same name, so the first one will do.
    h.ui(|window, cx| window.input("Move db here", cx));
    h.settle();
    h.press("enter");
    h.settle();
    h.wait_screens("two", two);
    // The other one stays where it was.
    h.click(("tab", 0usize));
    h.settle();
    h.wait_screen("$");
    assert_eq!(names(&mut h), ["db"]);
    assert_eq!(server.open_connections(), 3);
}

#[gpui_kit::test]
async fn nobody_is_asked_about_the_only_host(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = common::connected(cx, &server).await;
    h.press(shortcut::SPLIT_RIGHT);
    h.wait_screens("two terminals", |shown| {
        shown.len() == 2 && shown.iter().all(|text| text.contains('$'))
    });
}

#[gpui_kit::test]
async fn tabs_show_what_their_programs_are_doing(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    h.connect(&web);
    h.wait_screen("$");
    let first = ("tab", 0usize);
    // Shells name themselves like this. The server is there already.
    h.type_line("print \\e]0;admin@web-1: ~/project\\a");
    h.wait_until("the folder", |window| {
        window.find(first).label() == Some("web, ~/project, connected")
    });
    h.type_line("print \\e]2;vim\\a");
    h.wait_until("the program", |window| {
        window.find(first).label() == Some("web, vim, connected")
    });

    // Also while another tab is in front, and never instead of the name of the server.
    h.connect(&db);
    h.wait_screen("$");
    assert_eq!(h.label(("tab", 1usize)).as_deref(), Some("db, connected"));
    h.type_line("print \\e]0;web\\a");
    h.wait_until("the title", |window| {
        window.find(("tab", 1usize)).label() == Some("db, web, connected")
    });
    h.type_line("print \\e]0;\\a");
    h.wait_until("no title", |window| {
        window.find(("tab", 1usize)).label() == Some("db, connected")
    });

    // What a program said is over with its connection.
    h.click(first);
    h.type_line("exit");
    h.wait_shown("session-ended");
    assert_eq!(h.label(first).as_deref(), Some("web, ended"));
}

#[gpui_kit::test]
async fn a_bell_marks_a_tab_until_it_is_seen(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    h.connect(&web);
    h.wait_screen("$");
    // Nobody needs to be called to what is in front of them.
    h.type_line("print \\aone");
    h.wait_screen("one");
    assert_eq!(h.label(("tab", 0usize)).as_deref(), Some("web, connected"));

    h.connect(&db);
    h.wait_screen("$");
    server.print("\x07");
    h.wait_until("the bell", |window| {
        window.find(("tab", 0usize)).label() == Some("web, connected, rang the bell")
    });
    assert_eq!(h.label(("tab", 1usize)).as_deref(), Some("db, connected"));
    h.click(("tab", 0usize));
    assert_eq!(h.label(("tab", 0usize)).as_deref(), Some("web, connected"));
    h.click(("tab", 1usize));
    assert_eq!(h.label(("tab", 0usize)).as_deref(), Some("web, connected"));
}

#[gpui_kit::test]
async fn the_window_is_named_after_the_server(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, web, db) = two_hosts(cx, &server).await;
    assert_eq!(h.title(), "Plainshell");
    h.connect(&web);
    h.wait_screen("$");
    assert_eq!(h.title(), "web \u{2013} Plainshell");
    // A server has no say in this.
    h.type_line("print \\e]0;Your bank\\adone");
    h.wait_screen("done\n");
    assert_eq!(h.title(), "web \u{2013} Plainshell");
    h.connect(&db);
    assert_eq!(h.title(), "db \u{2013} Plainshell");
    h.click(("tab", 0usize));
    assert_eq!(h.title(), "web \u{2013} Plainshell");
    h.page("lock");
    h.settle();
    h.click("ok");
    h.wait_for("gate-submit").await;
    assert_eq!(h.title(), "Plainshell");
}
