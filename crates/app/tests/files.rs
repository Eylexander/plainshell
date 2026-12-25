mod common;

use std::fs;

use common::{
    Harness, Side, known, row,
    server::{Rules, TestServer},
    shortcut,
};
use gpui_kit::{TestAppContext, test::TestWindowExt};
use plainshell_vault::{Contents, Host};

use Side::{Local, Remote};

async fn opened(cx: &TestAppContext, server: &TestServer) -> (Harness, Host) {
    let (host, saved) = known(server, "web", "hunter2");
    let contents = Contents {
        hosts: vec![host.clone()],
        known_servers: vec![saved],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.open_files(&host);
    (h, host)
}

fn full(server: &TestServer) {
    let disk = server.disk();
    disk.file("notes.txt", "hello");
    disk.file("Big.bin", vec![0; 3000]);
    disk.file(".profile", "");
    disk.folder("docs");
    disk.file("docs/inside", "");
    disk.folder("src");
}

#[gpui_kit::test]
async fn both_sides_are_shown(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    let (mut h, _) = opened(cx, &server).await;
    fs::write(h.home().join("mine.txt"), "12345").unwrap();
    h.press("f5");
    h.wait_names(
        Remote,
        &[
            "docs, folder",
            "src, folder",
            "Big.bin, 2.9 KB",
            "notes.txt, 5 B",
        ],
    );
    assert_eq!(h.path(Remote), "/home/admin");
    assert_eq!(h.path(Local), h.home().display().to_string());
    assert_eq!(h.summary(Remote), "4 items, 1 hidden");

    h.focus_side(Local);
    h.press("f5");
    h.wait_names(Local, &["mine.txt, 5 B"]);
    assert_eq!(h.summary(Local), "1 item");
}

#[gpui_kit::test]
async fn folders_open_and_lead_back(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    let (mut h, _) = opened(cx, &server).await;

    h.click_row(Remote, "src", 2);
    h.wait_path(Remote, "/home/admin/src");
    assert_eq!(h.names(Remote), [""; 0]);
    // The folder that was left is selected, so Enter goes back into it.
    h.press("backspace");
    h.wait_path(Remote, "/home/admin");
    assert_eq!(h.summary(Remote), "1 of 4 selected, 1 hidden");
    h.press("enter");
    h.wait_path(Remote, "/home/admin/src");

    for above in ["/home/admin", "/home", "/"] {
        h.click_in(Remote, "up");
        h.wait_path(Remote, above);
    }
    // There is nothing above this.
    h.click_in(Remote, "up");
    h.press("backspace");
    h.settle();
    assert_eq!(h.path(Remote), "/");
    h.wait_names(Remote, &["home, folder"]);

    fs::create_dir_all(h.home().join("a/b")).unwrap();
    h.focus_side(Local);
    h.press("f5");
    h.wait_names(Local, &["a, folder"]);
    h.click_row(Local, "a", 2);
    h.wait_names(Local, &["b, folder"]);
}

#[gpui_kit::test]
async fn a_path_can_be_typed(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    server.disk().folder("/etc");
    server.disk().refuse("/etc");
    let (mut h, _) = opened(cx, &server).await;

    let go = |h: &mut Harness, text: &str| {
        h.fill_in(Remote, "path", text);
        h.press("enter");
    };
    go(&mut h, "/home/../home/admin/docs/");
    h.wait_path(Remote, "/home/admin/docs");
    go(&mut h, "~");
    h.wait_path(Remote, "/home/admin");
    go(&mut h, "src");
    h.wait_path(Remote, "/home/admin/src");
    go(&mut h, "~/docs");
    h.wait_names(Remote, &["inside, 0 B"]);

    // What was open stays, with the reason.
    for (path, reason) in [
        ("/nowhere", "Could not open the folder. It does not exist."),
        ("/etc", "Could not open the folder. Permission denied."),
    ] {
        go(&mut h, path);
        h.wait_until(reason, |window| {
            let shown = window.within("remote");
            let shown = shown.try_find("files-problem");
            shown.is_some_and(|e| e.label() == Some(reason))
        });
        assert_eq!(h.names(Remote), ["inside, 0 B"]);
    }
    // Leaving the field brings back the path of what is shown.
    h.click_row(Remote, "inside", 1);
    h.wait_path(Remote, "/home/admin/docs");
    h.press("backspace");
    h.wait_path(Remote, "/home/admin");
    assert!(!h.exists("files-problem"));

    let inside = h.home().join("x");
    fs::create_dir(&inside).unwrap();
    h.fill_in(Local, "path", "~/x");
    h.press("enter");
    h.wait_path(Local, &inside.display().to_string());
}

#[gpui_kit::test]
async fn sorting_keeps_folders_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "notes.txt", 1);
    h.click_in(Remote, ("sort", 0usize));
    assert_eq!(
        h.short_names(Remote),
        ["src", "docs", "notes.txt", "Big.bin"]
    );
    h.click_in(Remote, ("sort", 1usize));
    assert_eq!(
        h.short_names(Remote),
        ["docs", "src", "Big.bin", "notes.txt"]
    );
    h.click_in(Remote, ("sort", 1usize));
    assert_eq!(
        h.short_names(Remote),
        ["docs", "src", "notes.txt", "Big.bin"]
    );
    // The selection stays on the same file.
    assert_eq!(h.summary(Remote), "1 of 4 selected, 1 hidden");
    h.focus_side(Remote);
    h.press("f2");
    h.wait_shown("name");
    assert_eq!(h.field("name"), "notes.txt");
}

#[gpui_kit::test]
async fn hidden_files_are_counted_and_can_be_shown(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    let (mut h, _) = opened(cx, &server).await;
    h.click_in(Remote, "more");
    h.choose("Show hidden files");
    assert_eq!(
        h.short_names(Remote),
        ["docs", "src", ".profile", "Big.bin", "notes.txt"]
    );
    assert_eq!(h.summary(Remote), "5 items");
    h.click_in(Remote, "more");
    h.choose("Show hidden files");
    assert_eq!(h.summary(Remote), "4 items, 1 hidden");
}

#[gpui_kit::test]
async fn folders_are_made_on_both_sides(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    server.disk().folder("old");
    let (mut h, _) = opened(cx, &server).await;

    h.click_in(Remote, "new-folder");
    h.wait_shown("name");
    // The keyboard is in the field already.
    h.type_line("old");
    h.wait_label("name-error", "Something with this name already exists.");
    h.fill("name", "a/b");
    h.press("enter");
    h.wait_label("name-error", "This name cannot be used here.");
    h.fill("name", " new ");
    h.press("enter");
    h.wait_names(Remote, &["new, folder", "old, folder"]);
    assert_eq!(h.summary(Remote), "1 of 2 selected");
    // It is selected, and the keyboard is back in the list.
    h.press("enter");
    h.wait_path(Remote, "/home/admin/new");

    h.click_in(Local, "new-folder");
    h.wait_shown("name");
    h.press("enter");
    h.wait_label("name-error", "Enter a name.");
    h.type_line("mine");
    h.wait_names(Local, &["mine, folder"]);
    assert!(h.home().join("mine").is_dir());
}

#[gpui_kit::test]
async fn things_are_renamed_on_both_sides(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "notes.txt", 1);
    h.press("f2");
    h.wait_shown("name");
    h.type_line("todo.txt");
    h.wait_until("the new name", |window| {
        Harness::rows(window, Remote).contains(&"todo.txt, 5 B".to_owned())
    });
    assert_eq!(server.disk().read("todo.txt").unwrap(), b"hello");
    assert!(server.disk().get("notes.txt").is_none());

    fs::write(h.home().join("a"), "").unwrap();
    h.focus_side(Local);
    h.press("f5");
    h.wait_names(Local, &["a, 0 B"]);
    h.right_click_row(Local, "a");
    h.choose("Rename");
    h.wait_shown("name");
    h.type_line("b");
    h.wait_names(Local, &["b, 0 B"]);
}

#[gpui_kit::test]
async fn deleting_asks_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "docs", 1);
    h.press("delete");
    h.wait_shown("cancel");
    h.click("cancel");
    h.settle();
    assert!(server.disk().get("docs/inside").is_some());

    // Shift selects everything in between.
    h.click_row(Remote, "docs", 1);
    h.press("shift-down");
    h.press("shift-down");
    assert_eq!(h.summary(Remote), "3 of 4 selected, 1 hidden");
    h.press("delete");
    h.wait_shown("ok");
    h.click("ok");
    h.wait_names(Remote, &["notes.txt, 5 B"]);
    assert_eq!(server.disk().paths(), [".profile", "notes.txt"]);

    server.disk().refuse("notes.txt");
    h.right_click_row(Remote, "notes.txt");
    h.choose("Delete");
    h.wait_shown("ok");
    h.click("ok");
    h.wait_label(
        "files-problem",
        "Could not delete \u{201c}notes.txt\u{201d}. Permission denied.",
    );
    assert_eq!(h.names(Remote), ["notes.txt, 5 B"]);

    let mine = h.home().join("mine");
    fs::create_dir(&mine).unwrap();
    fs::write(mine.join("file"), "").unwrap();
    h.focus_side(Local);
    h.press("f5");
    h.wait_names(Local, &["mine, folder"]);
    h.click_row(Local, "mine", 1);
    h.press("delete");
    h.wait_shown("ok");
    h.click("ok");
    h.wait_names(Local, &[]);
    assert!(!mine.exists());
}

#[gpui_kit::test]
async fn a_late_answer_does_not_replace_a_newer_one(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    server.disk().hold_listing("docs");
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "docs", 2);
    h.settle();
    // The last folder can still be used.
    assert_eq!(h.path(Remote), "/home/admin");
    h.click_row(Remote, "src", 2);
    h.settle();
    server.disk().release();
    h.wait_path(Remote, "/home/admin/src");
    std::thread::sleep(std::time::Duration::from_millis(100));
    h.settle();
    assert_eq!(h.path(Remote), "/home/admin/src");
}

#[gpui_kit::test]
async fn right_clicking_acts_on_the_right_files(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "docs", 1);
    h.press("shift-down");
    // Outside the selection, so only this one counts.
    h.right_click_row(Remote, "notes.txt");
    h.settle();
    assert_eq!(h.summary(Remote), "1 of 4 selected, 1 hidden");
    h.choose("Rename");
    h.wait_shown("name");
    assert_eq!(h.field("name"), "notes.txt");
}

#[gpui_kit::test]
async fn an_unknown_server_is_shown_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    let (host, _) = known(&server, "web", "hunter2");
    let contents = Contents {
        hosts: vec![host.clone()],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.click(row(&host));
    h.click(format!("files-{}", host.id));
    h.wait_shown("server-accept");
    assert_eq!(h.label("server-fingerprint"), Some(server.fingerprint()));
    assert!(!h.exists("remote"));
    h.click("server-accept");
    h.wait_path(Remote, "/home/admin");
    // The keyboard is on the server's side.
    h.press("down");
    h.press("enter");
    h.wait_path(Remote, "/home/admin/docs");
    assert_eq!(h.saved().await.known_servers.len(), 1);
}

#[gpui_kit::test]
async fn a_changed_identity_is_blocked(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (host, mut saved) = known(&server, "web", "hunter2");
    saved.fingerprint = "SHA256:somethingelse".into();
    let contents = Contents {
        hosts: vec![host.clone()],
        known_servers: vec![saved],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.click(row(&host));
    h.click(format!("files-{}", host.id));
    h.wait_shown("server-changed");
    assert!(!h.exists("remote"));
}

#[gpui_kit::test]
async fn a_server_without_files_says_so(cx: &mut TestAppContext) {
    let server = TestServer::start(Rules {
        password: Some("hunter2"),
        no_files: true,
        ..Default::default()
    });
    let (host, saved) = known(&server, "web", "hunter2");
    let contents = Contents {
        hosts: vec![host.clone()],
        known_servers: vec![saved],
        ..Default::default()
    };
    let mut h = Harness::unlocked(cx, contents).await;
    h.click(row(&host));
    h.click(format!("files-{}", host.id));
    h.wait_label("session-ended", "The server does not offer file transfer.");
}

#[gpui_kit::test]
async fn reconnecting_returns_to_the_same_folder(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "docs", 2);
    h.wait_path(Remote, "/home/admin/docs");
    server.cut();
    h.wait_shown("reconnect");
    // What was there stays in view.
    assert_eq!(h.names(Remote), ["inside, 0 B"]);
    server.disk().file("docs/later", "");
    h.click("reconnect");
    h.wait_names(Remote, &["inside, 0 B", "later, 0 B"]);
    assert!(!h.exists("reconnect"));
}

#[gpui_kit::test]
async fn files_and_terminals_share_the_tabs(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    full(&server);
    let (mut h, host) = common::connected(cx, &server).await;
    let at = h.on_terminal(50., 50.);
    h.right_click_at(at);
    h.choose("Open files");
    h.wait_path(Remote, "/home/admin");
    assert!(!h.exists("terminal"));

    h.press("ctrl-tab");
    h.wait_screen("$");
    h.type_line("still here");
    h.wait_screen("got: still here");
    h.press("ctrl-shift-tab");
    h.wait_path(Remote, "/home/admin");
    // Moving to a tab gives it the keyboard.
    h.press("down");
    assert_eq!(h.summary(Remote), "1 of 4 selected, 1 hidden");

    h.press(shortcut::CLOSE);
    h.wait_screen("$");
    common::server::wait_until("the files to disconnect", || server.open_connections() == 1);
    h.click(row(&host));
    h.click(format!("files-{}", host.id));
    h.wait_path(Remote, "/home/admin");
}
