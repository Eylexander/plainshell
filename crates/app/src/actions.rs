//! Keyboard shortcuts. None uses plain Ctrl with a letter, because terminal programs need those.

use gpui_kit::{App, KeyBinding, NoAction, actions};

actions!(
    termirust,
    [
        Copy,
        Paste,
        Find,
        CloseFind,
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
/// The terminal in it.
pub const TERMINAL: &str = "Terminal";
/// The same while connected, when every key that is not an app shortcut goes to the server.
pub const LIVE_TERMINAL: &str = "Terminal Live";

/// The bar for finding text.
pub const FIND: &str = "Find";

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
    let live = Some("Live");
    cx.bind_keys([
        KeyBinding::new(pick("cmd-c", "ctrl-shift-c"), Copy, terminal),
        KeyBinding::new(pick("cmd-v", "ctrl-shift-v"), Paste, terminal),
        KeyBinding::new(pick("cmd-f", "ctrl-shift-f"), Find, session),
        // Named after the text field too, which uses this key itself.
        KeyBinding::new("escape", CloseFind, Some("Find > Input")),
        KeyBinding::new(pick("cmd-w", "ctrl-shift-w"), Close, session),
        KeyBinding::new(pick("cmd-d", "ctrl-shift-e"), SplitRight, session),
        KeyBinding::new(pick("cmd-shift-d", "ctrl-shift-o"), SplitDown, session),
        KeyBinding::new("ctrl-tab", NextTab, session),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, session),
        KeyBinding::new("shift-pageup", PageUp, terminal),
        KeyBinding::new("shift-pagedown", PageDown, terminal),
        // The window uses these to move focus and copy text. Here they belong to the server.
        KeyBinding::new("tab", NoAction, live),
        KeyBinding::new("shift-tab", NoAction, live),
        KeyBinding::new("ctrl-c", NoAction, live),
    ]);
}
