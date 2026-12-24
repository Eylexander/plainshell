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
        PageDown,
        OpenFiles,
        OpenTerminal,
        OpenEntry,
        Send,
        FolderUp,
        NewFolder,
        Rename,
        Delete,
        Refresh,
        ToggleHidden,
        Palette,
        Snippets,
        CloseWindow,
        LargerText,
        SmallerText,
        NormalText
    ]
);

/// Everything behind the locked screen.
pub const WORKSPACE: &str = "Workspace";
/// The part of the window showing one connection, whatever its state.
pub const SESSION: &str = "Session";
/// The terminal in it.
pub const TERMINAL: &str = "Terminal";
/// The same while connected, when every key that is not an app shortcut goes to the server.
pub const LIVE_TERMINAL: &str = "Terminal Live";

/// The bar for finding text.
pub const FIND: &str = "Find";

/// One side of a files tab.
pub const FILES: &str = "Files";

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
    // Not in the field with the path, where these edit text.
    let entries = Some("Files > DataTable");
    cx.bind_keys([
        KeyBinding::new(
            pick("cmd-shift-p", "ctrl-shift-p"),
            Palette,
            Some(WORKSPACE),
        ),
        KeyBinding::new(pick("cmd-c", "ctrl-shift-c"), Copy, terminal),
        KeyBinding::new(pick("cmd-v", "ctrl-shift-v"), Paste, terminal),
        KeyBinding::new(pick("cmd-f", "ctrl-shift-f"), Find, session),
        // Named after the text field too, which uses this key itself.
        KeyBinding::new("escape", CloseFind, Some("Find > Input")),
        KeyBinding::new(pick("cmd-w", "ctrl-shift-w"), Close, session),
        KeyBinding::new(pick("cmd-d", "ctrl-shift-e"), SplitRight, session),
        KeyBinding::new(pick("cmd-shift-d", "ctrl-shift-o"), SplitDown, session),
        // By the characters on the keys, because their places differ between keyboards.
        KeyBinding::new(pick("cmd-=", "ctrl-="), LargerText, session),
        KeyBinding::new(pick("cmd-+", "ctrl-+"), LargerText, session),
        KeyBinding::new(pick("cmd--", "ctrl--"), SmallerText, session),
        KeyBinding::new(pick("cmd-0", "ctrl-0"), NormalText, session),
        KeyBinding::new("ctrl-tab", NextTab, session),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, session),
        KeyBinding::new("shift-pageup", PageUp, terminal),
        KeyBinding::new("shift-pagedown", PageDown, terminal),
        KeyBinding::new("enter", OpenEntry, entries),
        KeyBinding::new("backspace", FolderUp, entries),
        KeyBinding::new("f2", Rename, entries),
        KeyBinding::new("delete", Delete, entries),
        KeyBinding::new("f5", Refresh, Some(FILES)),
        // The window uses these to move focus and copy text. Here they belong to the server.
        KeyBinding::new("tab", NoAction, live),
        KeyBinding::new("shift-tab", NoAction, live),
        KeyBinding::new("ctrl-c", NoAction, live),
    ]);
}
