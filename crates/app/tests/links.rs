mod common;

use common::{Harness, connected, server::TestServer, shortcut};
use gpui_kit::{
    Modifiers, TestAppContext,
    test::{ClickOptions, TestWindowExt},
};

const LINE: f32 = 16.;

/// Prints something on a line of its own, and returns the middle of that line.
fn print(h: &mut Harness, text: &str, shown: &str) -> f32 {
    h.type_line(&format!("print {text}\\n"));
    h.wait_screen(&format!("\n{shown}"));
    let screen = h.screens().remove(0);
    let row = screen.lines().position(|line| line.trim_end() == shown);
    row.unwrap() as f32 * LINE + 8.
}

fn click(h: &mut Harness, y: f32, modifiers: Modifiers) {
    let at = h.on_terminal(3., y);
    h.ui(|window, cx| {
        let offset = at - window.find("terminal").bounds().origin;
        let click = ClickOptions::with_offset(ClickOptions::new(), offset);
        window.click_with_options("terminal", click.with_modifiers(modifiers), cx);
    });
    h.settle();
}

fn held(h: &mut Harness) -> Modifiers {
    h.ui(|_, cx| Modifiers::secondary_key(cx))
}

#[gpui_kit::test]
async fn a_click_with_ctrl_opens_a_link(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    let ctrl = held(&mut h);
    let other = print(&mut h, "nothing", "nothing");
    let link = print(&mut h, "https://a.org/x.", "https://a.org/x.");
    click(&mut h, link, Modifiers::none());
    click(&mut h, other, ctrl);
    assert_eq!(h.cx.opened_url(), None);
    click(&mut h, link, ctrl);
    assert_eq!(h.cx.opened_url().as_deref(), Some("https://a.org/x"));
}

#[gpui_kit::test]
async fn a_link_never_opens_a_program(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    let ctrl = held(&mut h);
    let marked = |address: &str| format!("\\e]8;;{address}\\e\\docs\\e]8;;\\e\\");
    let line = print(&mut h, &marked("file:///C:/Windows/notepad.exe"), "docs");
    click(&mut h, line, ctrl);
    assert_eq!(h.cx.opened_url(), None);
}

#[gpui_kit::test]
async fn links_open_while_a_program_has_the_mouse(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    let ctrl = held(&mut h);
    let link = print(&mut h, "https://a.org", "https://a.org");
    h.type_line("print \\e[?1002h\\e[?1006hready");
    h.wait_screen("\nready");
    click(&mut h, link, ctrl);
    // Programs hear of Ctrl, but not of the command key of a Mac.
    let press = if ctrl.control { "[<16;1;" } else { "[<0;1;" };
    server.wait_until_logged(|log| log.iter().any(|e| e.contains(press)));
    assert_eq!(h.cx.opened_url(), None, "the program got the click");
    let shift = Modifiers {
        shift: true,
        ..ctrl
    };
    click(&mut h, link, shift);
    assert_eq!(h.cx.opened_url().as_deref(), Some("https://a.org"));
}

#[gpui_kit::test]
async fn the_menu_opens_and_copies_a_link(cx: &mut TestAppContext) {
    let server = TestServer::password("hunter2");
    let (mut h, _) = connected(cx, &server).await;
    let link = print(&mut h, "https://a.org/x", "https://a.org/x");
    let at = h.on_terminal(3., link);
    h.right_click_at(at);
    h.choose("Copy link");
    assert_eq!(h.clipboard().as_deref(), Some("https://a.org/x"));
    h.right_click_at(at);
    h.choose("Open link");
    assert_eq!(h.cx.opened_url().as_deref(), Some("https://a.org/x"));
    // The keyboard is back in the terminal.
    h.type_line("after");
    h.wait_screen("got: after");

    // Elsewhere there is nothing to open.
    let empty = h.on_terminal(200., link + 5. * LINE);
    h.right_click_at(empty);
    h.settle();
    let has_link = h.ui(|window, _| {
        let menu = window.within("popup-menu");
        menu.try_find_by_label("Open link").is_some()
    });
    assert!(!has_link);
    h.press("escape");
    h.press(shortcut::COPY);
}
