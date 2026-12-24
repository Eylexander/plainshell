//! Keyboard shortcuts. None uses plain Ctrl with a letter, because terminal programs need those.

use gpui_kit::{App, KeyBinding, NoAction, actions};

actions!(
    termirust,
    [
        Close,
        SplitRight,
        SplitDown,
        NextTab,
        PreviousTab,
        PageUp,
        PageDown
    ]
);

/// The part of the window showing one connection, whatever its state.
pub const SESSION: &str = "Session";
/// A connected terminal, which gets every key that is not an app shortcut.
pub const TERMINAL: &str = "Terminal";

const fn pick(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

pub fn init(cx: &mut App) {
    let session = Some(SESSION);
    let terminal = Some(TERMINAL);
    cx.bind_keys([
        KeyBinding::new(pick("cmd-w", "ctrl-shift-w"), Close, session),
        KeyBinding::new(pick("cmd-d", "ctrl-shift-e"), SplitRight, session),
        KeyBinding::new(pick("cmd-shift-d", "ctrl-shift-o"), SplitDown, session),
        KeyBinding::new("ctrl-tab", NextTab, session),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, session),
        KeyBinding::new("shift-pageup", PageUp, terminal),
        KeyBinding::new("shift-pagedown", PageDown, terminal),
        // The window uses these to move focus and copy text. Here they belong to the server.
        KeyBinding::new("tab", NoAction, terminal),
        KeyBinding::new("shift-tab", NoAction, terminal),
        KeyBinding::new("ctrl-c", NoAction, terminal),
    ]);
}
