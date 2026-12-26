mod common;

use std::{fs, thread, time::Duration};

use common::{Harness, Side, known, server::TestServer, shortcut};
use gpui_kit::{TestAppContext, Window, test::TestWindowExt};
use plainshell_vault::{Contents, Host};

use Side::{Local, Remote};

/// The size of a file that takes much longer to copy than it takes to notice that copying was
/// cancelled, even on a busy computer.
const LONG: usize = 20_000_000;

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

/// The transfers as a screen reader names them.
fn shown(window: &Window) -> Vec<String> {
    let rows = (0usize..).map_while(|row| window.try_find(("transfer", row)));
    rows.map(|row| row.label().unwrap_or_default().to_owned())
        .collect()
}

fn wait_transfers(h: &mut Harness, expected: &[&str]) {
    h.wait_until(&format!("{expected:?}"), |window| shown(window) == expected);
}

/// Waits until the first transfer is under way.
fn wait_running(h: &mut Harness, server: &TestServer) {
    h.wait_until("the server to hold an answer", |_| {
        server.disk().is_holding()
    });
    h.wait_until("progress", |window| {
        shown(window)
            .first()
            .is_some_and(|row| row.contains(" of "))
    });
}

fn click_transfer(h: &mut Harness, row: usize, button: &'static str) {
    h.ui(|window, cx| window.within(("transfer", row)).click(button, cx));
    h.settle();
}

fn mine(h: &mut Harness, files: &[(&str, &[u8])]) {
    for (name, bytes) in files {
        let path = h.home().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    h.focus_side(Local);
    h.press("f5");
    let first = files[0].0.split('/').next().unwrap().to_owned();
    h.wait_until("the new files", |window| {
        let rows = Harness::rows(window, Local);
        rows.iter()
            .any(|row| row.split(", ").next() == Some(&first))
    });
}

#[gpui_kit::test]
async fn files_go_up_and_down(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    server.disk().file("theirs.txt", "from the server");
    let (mut h, _) = opened(cx, &server).await;
    mine(&mut h, &[("mine.txt", b"from here")]);
    assert!(!h.exists("transfers"));

    h.click_row(Local, "mine.txt", 1);
    h.click_in(Local, "send");
    wait_transfers(&mut h, &["mine.txt: Done"]);
    // The other side shows it without being asked.
    h.wait_names(Remote, &["mine.txt, 9 B", "theirs.txt, 15 B"]);
    assert_eq!(server.disk().read("mine.txt").unwrap(), b"from here");

    h.click_row(Remote, "theirs.txt", 2);
    wait_transfers(&mut h, &["mine.txt: Done", "theirs.txt: Done"]);
    h.wait_names(Local, &["mine.txt, 9 B", "theirs.txt, 15 B"]);
    let arrived = fs::read(h.home().join("theirs.txt")).unwrap();
    assert_eq!(arrived, b"from the server");

    h.click("clear-finished");
    h.settle();
    assert!(!h.exists("transfers"));
}

#[gpui_kit::test]
async fn several_are_copied_one_after_another(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = opened(cx, &server).await;
    let big = vec![7; 1_000_000];
    mine(
        &mut h,
        &[("a.bin", &big), ("b.bin", b"b"), ("folder/c", b"c")],
    );
    server.disk().hold_after(500_000);
    h.click_row(Local, "folder", 1);
    h.press("shift-down");
    h.press("shift-down");
    h.press("enter");
    h.wait_until("the second to run", |window| {
        let rows = shown(window);
        rows.len() == 3
            && rows[0] == "folder: Done"
            && rows[1].starts_with("a.bin: ")
            && rows[1].ends_with(" of 977 KB")
            && rows[2] == "b.bin: Waiting"
    });
    assert_eq!(
        h.label("transfers-title").as_deref(),
        Some("Transfers, 1 of 3 finished")
    );
    // Browsing goes on meanwhile.
    h.wait_names(Remote, &["folder, folder"]);
    h.click_row(Remote, "folder", 2);
    h.wait_names(Remote, &["c, 1 B"]);

    server.disk().release();
    wait_transfers(&mut h, &["folder: Done", "a.bin: Done", "b.bin: Done"]);
    assert_eq!(server.disk().read("a.bin").unwrap(), big);
    assert_eq!(server.disk().read("b.bin").unwrap(), b"b");
}

#[gpui_kit::test]
async fn cancelling_leaves_nothing_and_goes_on(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    server.disk().file("a.bin", vec![7; LONG]);
    server.disk().file("b.bin", "b");
    server.disk().file("c.bin", "c");
    server.disk().hold_after(500_000);
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "a.bin", 1);
    h.press(shortcut::SELECT_ALL);
    h.click_in(Remote, "send");
    wait_running(&mut h, &server);
    click_transfer(&mut h, 1, "cancel-copy");
    click_transfer(&mut h, 0, "cancel-copy");
    server.disk().release();
    wait_transfers(
        &mut h,
        &["a.bin: Cancelled", "b.bin: Cancelled", "c.bin: Done"],
    );
    let home = h.home();
    h.wait_until("cleaning up", |_| {
        let left = fs::read_dir(&home).unwrap();
        let left: Vec<_> = left.map(|e| e.unwrap().file_name()).collect();
        left == ["c.bin"]
    });

    // It can still be copied after all.
    click_transfer(&mut h, 0, "retry-copy");
    wait_transfers(&mut h, &["a.bin: Done", "b.bin: Cancelled", "c.bin: Done"]);
    assert_eq!(fs::read(home.join("a.bin")).unwrap().len(), LONG);
}

#[gpui_kit::test]
async fn a_cancelled_upload_is_not_shown_as_a_hidden_file(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = opened(cx, &server).await;
    mine(&mut h, &[("a.bin", &[7; LONG])]);
    server.disk().hold_after(500_000);
    h.click_row(Local, "a.bin", 2);
    wait_running(&mut h, &server);
    let before = h.summary(Remote);
    click_transfer(&mut h, 0, "cancel-copy");
    // Long enough for a list that is asked for too early.
    for _ in 0..20 {
        h.settle();
        thread::sleep(Duration::from_millis(10));
    }
    server.disk().release();
    h.wait_until("cleaning up", |_| server.disk().paths().is_empty());
    for _ in 0..20 {
        h.settle();
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(h.summary(Remote), before);
}

#[gpui_kit::test]
async fn both_sides_show_what_arrived_in_quick_succession(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    server.disk().file("a.bin", vec![7; 1_000_000]);
    server.disk().file("b.txt", vec![7; 20_000_000]);
    server.disk().hold_after(500_000);
    let (mut h, _) = opened(cx, &server).await;
    mine(&mut h, &[("c.txt", b"c")]);
    h.click_row(Remote, "a.bin", 1);
    h.press(shortcut::SELECT_ALL);
    h.click_in(Remote, "send");
    wait_running(&mut h, &server);
    h.click_row(Local, "c.txt", 2);
    server.disk().release();
    wait_transfers(&mut h, &["a.bin: Done", "b.txt: Done", "c.txt: Done"]);
    for side in [Remote, Local] {
        h.wait_until("all three files on both sides", |window| {
            Harness::rows(window, side).len() == 3
        });
        assert_eq!(h.short_names(side), ["a.bin", "b.txt", "c.txt"]);
    }
}

#[gpui_kit::test]
async fn replacing_asks_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    server.disk().file("same.txt", "theirs");
    server.disk().set_mode("same.txt", 0o640);
    let (mut h, _) = opened(cx, &server).await;
    mine(&mut h, &[("same.txt", b"mine"), ("new.txt", b"new")]);

    h.click_row(Local, "new.txt", 1);
    h.press("shift-down");
    h.click_in(Local, "send");
    h.wait_shown("cancel");
    h.click("cancel");
    h.settle();
    // Nothing at all was copied.
    assert!(!h.exists("transfers"));
    assert_eq!(server.disk().paths(), ["same.txt"]);

    h.click_in(Local, "send");
    h.wait_shown("ok");
    h.click("ok");
    wait_transfers(&mut h, &["new.txt: Done", "same.txt: Done"]);
    assert_eq!(server.disk().read("same.txt").unwrap(), b"mine");
    assert_eq!(server.disk().mode("same.txt"), 0o640);

    server.disk().file("same.txt", "changed");
    h.click_row(Remote, "same.txt", 2);
    h.wait_shown("ok");
    assert_eq!(fs::read(h.home().join("same.txt")).unwrap(), b"mine");
    h.click("ok");
    h.wait_until("three transfers", |window| {
        shown(window).last().unwrap() == "same.txt: Done" && shown(window).len() == 3
    });
    assert_eq!(fs::read(h.home().join("same.txt")).unwrap(), b"changed");
}

#[gpui_kit::test]
async fn something_that_appears_later_is_not_replaced_unasked(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    server.disk().file("a.bin", vec![7; 1_000_000]);
    server.disk().file("b.txt", "theirs");
    server.disk().hold_after(500_000);
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "a.bin", 1);
    h.press(shortcut::SELECT_ALL);
    h.click_in(Remote, "send");
    wait_running(&mut h, &server);
    fs::write(h.home().join("b.txt"), "mine").unwrap();
    server.disk().release();
    wait_transfers(
        &mut h,
        &[
            "a.bin: Done",
            "b.txt: Something with this name already exists.",
        ],
    );
    assert_eq!(fs::read(h.home().join("b.txt")).unwrap(), b"mine");
    click_transfer(&mut h, 1, "replace-copy");
    wait_transfers(&mut h, &["a.bin: Done", "b.txt: Done"]);
    assert_eq!(fs::read(h.home().join("b.txt")).unwrap(), b"theirs");
}

#[gpui_kit::test]
async fn what_is_missing_from_a_folder_is_listed(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let disk = server.disk();
    disk.folder("docs");
    disk.file("docs/fine", "fine");
    disk.file("docs/secret", "secret");
    disk.refuse("docs/secret");
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "docs", 1);
    h.click_in(Remote, "send");
    wait_transfers(&mut h, &["docs: Done, 1 not copied"]);
    click_transfer(&mut h, 0, "problems-copy");
    h.wait_label("problems", "secret: Permission denied.");
    h.click("ok");
    h.settle();

    server.disk().allow_all();
    click_transfer(&mut h, 0, "retry-copy");
    wait_transfers(&mut h, &["docs: Done"]);
    let secret = h.home().join("docs").join("secret");
    assert_eq!(fs::read(secret).unwrap(), b"secret");
}

#[gpui_kit::test]
async fn names_this_computer_cannot_use_are_refused(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    server.disk().odd_file("/home/admin", "../../evil", b"evil");
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "../../evil", 1);
    h.click_in(Remote, "send");
    h.wait_shown("files-problem");
    assert!(!h.exists("transfers"));
}

#[gpui_kit::test]
async fn a_lost_connection_can_be_picked_up_again(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    server.disk().file("a.bin", vec![7; 1_000_000]);
    server.disk().file("b.bin", "b");
    server.disk().hold_after(500_000);
    let (mut h, _) = opened(cx, &server).await;
    h.click_row(Remote, "a.bin", 1);
    h.press(shortcut::SELECT_ALL);
    h.click_in(Remote, "send");
    wait_running(&mut h, &server);
    server.cut();
    h.wait_shown("reconnect");
    wait_transfers(
        &mut h,
        &[
            "a.bin: The connection was lost.",
            "b.bin: Waiting for the connection",
        ],
    );
    server.disk().release();
    h.click("reconnect");
    // What was still waiting goes on by itself.
    wait_transfers(&mut h, &["a.bin: The connection was lost.", "b.bin: Done"]);
    click_transfer(&mut h, 0, "retry-copy");
    wait_transfers(&mut h, &["a.bin: Done", "b.bin: Done"]);
    assert_eq!(fs::read(h.home().join("a.bin")).unwrap().len(), 1_000_000);
}

#[gpui_kit::test]
async fn closing_the_tab_while_copying_asks_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = opened(cx, &server).await;
    mine(&mut h, &[("a.bin", &[7; LONG])]);
    server.disk().hold_after(500_000);
    h.click_row(Local, "a.bin", 2);
    wait_running(&mut h, &server);
    // The usual button would not ask.
    assert!(!h.exists(("close-tab", 0usize)));
    h.click("close-tab");
    h.wait_shown("cancel");
    h.click("cancel");
    h.settle();
    assert!(h.exists("transfers"));

    h.focus_side(Local);
    h.press(shortcut::CLOSE);
    h.wait_shown("ok");
    h.click("ok");
    server.disk().release();
    h.wait_shown("new-host");
    // Nothing is left on the server, and the connection ends after that.
    h.wait_until("cleaning up", |_| server.disk().paths().is_empty());
    server.wait_until_idle();
}

#[gpui_kit::test]
async fn closing_the_window_cleans_up_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = opened(cx, &server).await;
    mine(&mut h, &[("a.bin", &[7; LONG])]);
    server.disk().hold_after(500_000);
    h.click_row(Local, "a.bin", 2);
    wait_running(&mut h, &server);
    assert!(!h.close_window());
    h.wait_shown("ok");
    h.click("ok");
    h.settle();
    // It waits for the server to remove the unfinished file.
    assert!(h.is_open());
    assert!(!server.disk().paths().is_empty());
    server.disk().release();
    h.wait_closed();
    assert!(server.disk().paths().is_empty());
}

#[gpui_kit::test]
async fn files_from_another_program_can_be_dropped_on_the_server(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    server.disk().file("notes.txt", "old");
    let (mut h, _) = opened(cx, &server).await;
    // Not in the folder that the left side shows.
    let away = tempfile::tempdir().unwrap();
    let path = |name: &str| away.path().join(name);
    fs::create_dir(path("site")).unwrap();
    fs::write(path("site/a.txt"), "a").unwrap();
    fs::write(path("notes.txt"), "new").unwrap();

    h.drop_files(Remote, &[path("site")]);
    wait_transfers(&mut h, &["site: Done"]);
    assert_eq!(server.disk().read("site/a.txt").unwrap(), b"a");

    // It goes to the folder in view, and replaces nothing unasked.
    h.drop_files(Remote, &[path("notes.txt"), path("site")]);
    h.wait_shown("cancel");
    // Letting go of more behind a question does nothing.
    h.drop_files(Remote, &[path("site/a.txt")]);
    h.click("cancel");
    h.settle();
    assert_eq!(server.disk().read("notes.txt").unwrap(), b"old");
    h.click_row(Remote, "site", 2);
    h.wait_names(Remote, &["a.txt, 1 B"]);
    h.drop_files(Remote, &[path("notes.txt")]);
    wait_transfers(&mut h, &["site: Done", "notes.txt: Done"]);
    assert_eq!(server.disk().read("site/notes.txt").unwrap(), b"new");
    assert!(server.disk().read("a.txt").is_none());

    // The other side is this computer, where they are already.
    h.drop_files(Local, &[path("notes.txt")]);
    server.cut();
    h.wait_shown("session-ended");
    h.drop_files(Remote, &[path("notes.txt")]);
    assert!(!h.exists("cancel"));
    assert_eq!(h.ui(|window, _| shown(window)).len(), 2);
}
