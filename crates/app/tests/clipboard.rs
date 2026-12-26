mod common;

use common::{Harness, connected, server::TestServer, shortcut};
use gpui_kit::{TestAppContext, test::TestWindowExt};

const LINE: f32 = 16.;

fn typed(server: &TestServer) -> String {
    server.log().join("\n")
}

#[gpui_kit::test]
async fn copies_what_is_selected(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.set_clipboard("before");
    h.press(shortcut::COPY);
    assert_eq!(h.clipboard().as_deref(), Some("before"), "nothing selected");

    h.type_line("two words");
    h.wait_screen("got: two words");
    // The first line, dragged from its start to past its end.
    h.drag((1., 8.), (300., 8.));
    h.press(shortcut::COPY);
    assert_eq!(h.clipboard().as_deref(), Some("welcome"));

    // A double click takes a word, and a plain click selects nothing.
    let word = h.on_terminal(3., 2. * LINE + 8.);
    h.ui(|window, cx| {
        let offset = word - window.find("terminal").bounds().origin;
        let click = gpui_kit::test::ClickOptions::with_offset(Default::default(), offset);
        window.click_with_options("terminal", click.with_count(2), cx);
    });
    h.press(shortcut::COPY);
    assert_eq!(h.clipboard().as_deref(), Some("got"));

    // Typing removes the selection.
    h.ui(|window, cx| window.input("x", cx));
    h.set_clipboard("before");
    h.press(shortcut::COPY);
    assert_eq!(h.clipboard().as_deref(), Some("before"));
    assert!(!typed(&server).contains("\\u{3}"), "Ctrl+C was never sent");
}

#[gpui_kit::test]
async fn pasting_several_lines_asks_first(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.set_clipboard("one line");
    h.press(shortcut::PASTE);
    server.wait_for_log("typed \"one line\"");
    h.press("enter");
    h.wait_screen("got: one line");

    h.set_clipboard("first\nsecond\n");
    h.press(shortcut::PASTE);
    h.settle();
    assert_eq!(h.label("paste-preview").as_deref(), Some("first\nsecond\n"));
    h.click("cancel");
    h.settle();
    assert!(!typed(&server).contains("first"));

    h.press(shortcut::PASTE);
    h.settle();
    h.click("ok");
    h.wait_screen("got: second");
    server.wait_for_log("typed \"first\\rsecond\\r\"");
    // The keyboard is back in the terminal.
    h.type_line("after");
    h.wait_screen("got: after");
}

#[gpui_kit::test]
async fn programs_that_handle_pastes_get_them_at_once(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.type_line("print \\e[?2004hready");
    h.wait_screen("\nready");
    h.set_clipboard("first\nsecond");
    h.press(shortcut::PASTE);
    server.wait_for_log("typed \"\\u{1b}[200~first\\nsecond\\u{1b}[201~\"");
}

#[gpui_kit::test]
async fn the_server_can_set_the_clipboard(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.type_line("print \\e]52;c;aGVsbG8=\\e\\");
    for _ in 0..200 {
        h.settle();
        if h.clipboard().as_deref() == Some("hello") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the clipboard is {:?}", h.clipboard());
}

fn shows(h: &mut Harness, text: &str) -> bool {
    h.screens()[0].contains(text)
}

#[gpui_kit::test]
async fn finds_text_in_the_history(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.type_line("flood 20000");
    h.wait_screen("done");
    assert!(!shows(&mut h, "welcome"));

    h.press(shortcut::FIND);
    h.ui(|window, cx| window.input("nowhere", cx));
    assert_eq!(h.label("find-none").as_deref(), Some("No matches"));
    h.fill("find-text", "WELCOME");
    assert!(!h.exists("find-none"));
    assert!(shows(&mut h, "welcome"));

    // Enter looks further back, and past the oldest match starts again at the end.
    h.fill("find-text", "flood");
    assert!(shows(&mut h, "$ flood"));
    h.press("enter");
    assert!(shows(&mut h, "$ flood"));

    h.press("escape");
    assert!(!h.exists("find-text"));
    h.type_line("hello");
    h.wait_screen("got: hello");
    assert!(!typed(&server).contains("WELCOME"));
}

#[gpui_kit::test]
async fn the_wheel_moves_through_the_history(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.type_line("flood 20000");
    h.wait_screen("done");
    h.wheel(1000.);
    assert!(shows(&mut h, "welcome") && !shows(&mut h, "done"));
    h.wheel(-1000.);
    assert!(shows(&mut h, "done"));
    h.press("shift-pageup");
    assert!(!shows(&mut h, "done"));
    // Typing goes back to the end.
    h.type_line("hello");
    h.wait_screen("got: hello");
    assert!(
        !typed(&server).contains("\\u{1b}"),
        "nothing was sent for it"
    );

    // A full-screen program without mouse support scrolls with the arrow keys.
    h.type_line("print \\e[?1049hfull");
    // The command itself says it too, so wait until that is gone.
    h.wait_screens("the program", |shown| {
        shown[0].contains("full") && !shown[0].contains("print")
    });
    h.wheel(2.);
    server.wait_for_log("typed \"\\u{1b}[A\\u{1b}[A\"");
}

#[gpui_kit::test]
async fn programs_can_use_the_mouse(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.type_line("print \\e[?1002h\\e[?1006hready");
    h.wait_screen("\nready");
    h.drag((1., 8.), (100., LINE + 8.));
    server.wait_until_logged(|log| {
        let has = |text: &str| log.iter().any(|e| e.contains(text));
        has("[<0;1;1M") && has("[<32;") && has(";2m")
    });
    h.set_clipboard("before");
    h.press(shortcut::COPY);
    assert_eq!(h.clipboard().as_deref(), Some("before"), "not a selection");
    h.wheel(1.);
    server.wait_until_logged(|log| log.iter().any(|e| e.contains("[<64;")));
}

#[gpui_kit::test]
async fn a_lost_connection_does_not_interrupt_finding(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    h.press(shortcut::FIND);
    h.ui(|window, cx| window.input("wel", cx));
    server.cut();
    h.wait_shown("reconnect");
    h.ui(|window, cx| window.input("come", cx));
    let text = h.ui(|window, _| window.find("find-text").value().map(str::to_owned));
    assert_eq!(text.as_deref(), Some("welcome"));
    // Enter goes to the next match, and does not reconnect.
    h.press("enter");
    assert!(h.exists("session-ended"));
}
