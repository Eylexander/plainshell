//! Everything can be done without a mouse, and everything has a name for screen readers.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{
    Harness, host, known, private_key,
    server::{Rules, TestServer},
    snippet,
};
use gpui_kit::{Role, TestAppContext, base::test_support::snapshots, test::TestWindowExt};
use plainshell_vault::{Auth, Contents, Host, Secret};

fn hosts(names: &[&str]) -> Vec<Host> {
    names.iter().map(|name| host(name)).collect()
}

/// The host in the list that has the keyboard.
fn at(h: &mut Harness, hosts: &[Host]) -> Option<String> {
    h.ui(|window, _| {
        let mut rows = hosts.iter().filter(|host| {
            let row = window.try_find(format!("host-{}", host.id));
            row.is_some_and(|row| row.focused() == Some(true))
        });
        rows.next().map(|host| host.name.clone())
    })
}

fn with_hosts(hosts: &[Host]) -> Contents {
    Contents {
        hosts: hosts.to_vec(),
        ..Default::default()
    }
}

#[gpui_kit::test]
async fn arrows_move_through_the_hosts(cx: &mut TestAppContext) {
    let names: Vec<_> = (10..40).map(|n| format!("host {n}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let hosts = hosts(&names);
    let mut h = Harness::unlocked(cx, with_hosts(&hosts)).await;
    h.click("search");
    h.press("down");
    assert_eq!(at(&mut h, &hosts).as_deref(), Some("host 10"));
    h.press("down");
    h.press("down");
    h.press("up");
    assert_eq!(at(&mut h, &hosts).as_deref(), Some("host 11"));
    h.press("end");
    assert_eq!(at(&mut h, &hosts).as_deref(), Some("host 39"));
    h.press("down");
    assert_eq!(
        at(&mut h, &hosts).as_deref(),
        Some("host 39"),
        "it ends there"
    );
    let last = format!("host-{}", hosts[29].id);
    h.ui(|window, _| {
        let (row, list) = (window.find(last).bounds(), window.find("hosts").bounds());
        assert!(list.contains(&row.center()), "{row:?} is out of {list:?}");
    });
    h.press("home");
    assert_eq!(at(&mut h, &hosts).as_deref(), Some("host 10"));
    // Above the first is the search field.
    h.press("up");
    assert_eq!(at(&mut h, &hosts), None);
    h.ui(|window, cx| window.input("host 2", cx));
    h.press("down");
    assert_eq!(at(&mut h, &hosts).as_deref(), Some("host 12"));
    h.press("down");
    assert_eq!(at(&mut h, &hosts).as_deref(), Some("host 20"));
}

#[gpui_kit::test]
async fn arrows_follow_the_cards(cx: &mut TestAppContext) {
    let mut hosts = hosts(&["a", "b", "c", "d", "e"]);
    for host in &mut hosts[..3] {
        host.group = Some("Work".into());
    }
    let mut h = Harness::unlocked(cx, with_hosts(&hosts)).await;
    // Two next to each other: a and b, then c, then d and e in the next group.
    h.resize(900., 600.);
    h.click("search");
    for (key, name) in [
        ("down", "a"),
        ("right", "b"),
        ("down", "c"),
        ("down", "d"),
        ("right", "e"),
        ("up", "c"),
        ("left", "b"),
        ("end", "e"),
        ("home", "a"),
    ] {
        h.press(key);
        assert_eq!(at(&mut h, &hosts).as_deref(), Some(name), "after {key}");
    }
}

#[gpui_kit::test]
async fn a_host_from_start_to_end_without_a_mouse(cx: &mut TestAppContext) {
    let server = TestServer::start(Rules {
        password: Some("hunter2"),
        ..Default::default()
    });
    let (web, trusted) = known(&server, "web", "hunter2");
    let contents = Contents {
        known_servers: vec![trusted],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.palette();
    h.pick("New host");
    let port = web.port.to_string();
    for (field, text) in [
        ("host-name", "web"),
        ("host-address", web.address.as_str()),
        ("host-port", port.as_str()),
        ("host-username", web.username.as_str()),
        ("host-password", "hunter2"),
    ] {
        tab_to(&mut h, field);
        h.press(common::shortcut::SELECT_ALL);
        h.ui(|window, cx| window.input(text, cx));
    }
    tab_to(&mut h, "host-save");
    h.press("enter");
    h.settle();

    // From the list to the server.
    tab_to_label(&mut h, "Search hosts");
    h.press("down");
    h.press("enter");
    h.wait_screen("$");
    h.type_line("still here");
    h.wait_screen("got: still here");

    // The buttons of the chosen host come after it.
    h.press(common::shortcut::CLOSE);
    h.settle();
    tab_to_label(&mut h, "Search hosts");
    h.press("down");
    for label in ["Connect", "Files", "Edit"] {
        h.press("tab");
        assert_eq!(focused(&mut h).as_deref(), Some(label));
    }
    h.press("enter");
    h.settle();
    tab_to(&mut h, "host-delete");
    h.press("enter");
    h.settle();
    assert_eq!(
        focused(&mut h).as_deref(),
        Some("Cancel"),
        "the safe answer"
    );
    tab_to(&mut h, "ok");
    h.press("enter");
    h.settle();
    assert!(h.exists("hosts-empty"));
}

/// The name of whatever has the keyboard. What is around it counts as focused too.
fn focused(h: &mut Harness) -> Option<String> {
    h.ui(|window, _| {
        let all = snapshots(window);
        let focused = all.iter().filter(|e| e.try_focused() == Ok(Some(true)));
        let named = focused.filter(|e| e.label().is_some());
        let innermost = named.max_by_key(|e| format!("{:?}", e.path()).len())?;
        innermost.label().map(str::to_owned)
    })
}

fn tab_to_label(h: &mut Harness, label: &str) {
    for _ in 0..60 {
        if focused(h).as_deref() == Some(label) {
            return;
        }
        h.press("tab");
    }
    panic!("Tab never reaches {label:?}");
}

fn tab_to(h: &mut Harness, id: &'static str) {
    for _ in 0..60 {
        let there = h.ui(|window, _| {
            let found = window.try_find(id);
            found.is_some_and(|e| e.try_focused() == Ok(Some(true)))
        });
        if there {
            return;
        }
        h.press("tab");
    }
    panic!("Tab never reaches {id:?}");
}

/// Checks the page that is open: every control has a name, and Tab reaches it.
fn check(h: &mut Harness, page: &str) {
    const CONTROLS: [Role; 8] = [
        Role::Button,
        Role::Tab,
        Role::CheckBox,
        Role::RadioButton,
        Role::Switch,
        Role::TextInput,
        Role::MultilineTextInput,
        Role::PasswordInput,
    ];
    // The buttons of the window belong to the system.
    let skipped = |path: &str| {
        let names = ["minimize", "maximize", "restore", "close"];
        let mut names = names.iter().map(|name| format!("Name({name:?})"));
        names.any(|name| path.contains(&name))
    };
    let mut nameless = vec![];
    let mut expected = BTreeMap::new();
    h.ui(|window, _| {
        for element in snapshots(window) {
            let path = format!("{:?}", element.path());
            let Some(role) = element.role().filter(|role| CONTROLS.contains(role)) else {
                continue;
            };
            if skipped(&path) || element.disabled() == Some(true) {
                continue;
            }
            match element.label().filter(|label| !label.is_empty()) {
                // Tab goes to the chosen one of a group, and the arrows to the others.
                Some(_) if role == Role::RadioButton => {}
                Some(label) => {
                    expected.insert(path, label.to_owned());
                }
                None => nameless.push(path),
            }
        }
    });
    assert!(nameless.is_empty(), "{page}: without a name: {nameless:#?}");
    assert!(!expected.is_empty(), "{page}: nothing to check");

    let mut reached = BTreeSet::new();
    for _ in 0..expected.len() * 2 + 20 {
        h.press("tab");
        reached.extend(h.ui(|window, _| {
            let all = snapshots(window).into_iter();
            all.filter(|e| e.try_focused() == Ok(Some(true)))
                .map(|e| format!("{:?}", e.path()))
                .collect::<Vec<_>>()
        }));
    }
    expected.retain(|path, _| !reached.contains(path));
    let missed: Vec<_> = expected.values().collect();
    assert!(missed.is_empty(), "{page}: Tab misses {missed:?}");
}

#[gpui_kit::test]
async fn every_control_has_a_name_and_can_be_reached(cx: &mut TestAppContext) {
    let web = Host {
        auth: Auth::Password(None),
        ..host("web")
    };
    let task = snippet("Task", "uptime");
    let task_id = task.id;
    let contents = Contents {
        hosts: vec![web],
        snippets: vec![task],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    check(&mut h, "start");
    h.page("new-host");
    check(&mut h, "new host");
    tab_to(&mut h, "auth-password");
    h.press("right");
    assert_eq!(focused(&mut h).as_deref(), Some("Private key"));
    assert!(!h.exists("host-password"), "it asks for a key now");
    h.page("keys");
    // The form has changes, so leaving it asks first.
    h.click("ok");
    h.ui(|window, cx| window.click("key-private", cx));
    h.ui(|window, cx| window.input(&private_key(""), cx));
    h.click("key-import");
    h.wait_until("the key", |window| window.try_find("keys-empty").is_none());
    check(&mut h, "keys");
    h.page("snippets");
    check(&mut h, "snippets");
    h.click(format!("snippet-edit-{task_id}"));
    check(&mut h, "snippet");
    h.page("snippets");
    h.click(format!("snippet-run-{task_id}"));
    h.settle();
    check(&mut h, "choose hosts");
    h.page("settings");
    check(&mut h, "settings");
    tab_to(&mut h, "theme-system");
    h.press("right");
    assert_eq!(focused(&mut h).as_deref(), Some("Light"));
    tab_to(&mut h, "terminal-theme-app");
    h.press("down");
    h.press("down");
    assert_eq!(focused(&mut h).as_deref(), Some("Dracula"));
    h.page("lock");
    h.settle();
    check(&mut h, "locked");
}

#[gpui_kit::test]
async fn so_can_everything_in_a_tab(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    server.disk().file("notes.txt", "hello");
    let (web, trusted) = known(&server, "web", "hunter2");
    // Nothing listens there.
    let off = Host {
        port: 1,
        auth: Auth::Password(Some(Secret::new("x".into()))),
        ..host("off")
    };
    let task = snippet("Task", "echo one");
    let task_id = task.id;
    let contents = Contents {
        hosts: vec![web.clone(), off.clone()],
        known_servers: vec![trusted],
        snippets: vec![task],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.open_files(&web);
    check(&mut h, "files");
    // The selected file is not what Enter opens there.
    tab_to_label(&mut h, "Sort by size");
    h.press("enter");
    assert_eq!(focused(&mut h).as_deref(), Some("Size, descending"));
    h.page("snippets");
    h.click(format!("snippet-run-{task_id}"));
    h.click("run-all");
    h.click("run-start");
    h.wait_until("the end", |window| {
        let label = |at: usize| {
            window
                .try_find(("run-host", at))?
                .label()
                .map(str::to_owned)
        };
        label(0).as_deref() == Some("off, Could not connect")
            && label(1).as_deref() == Some("web, Done")
    });
    check(&mut h, "results");
    // The arrows choose a host from there.
    tab_to_label(&mut h, "off, Could not connect");
    h.press("down");
    assert_eq!(focused(&mut h).as_deref(), Some("web, Done"));
    h.connect(&off);
    h.wait_until("the failure", |window| window.try_find("card").is_some());
    h.settle();
    check(&mut h, "failed connection");
}
