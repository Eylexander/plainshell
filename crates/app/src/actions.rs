//! Keyboard shortcuts. Terminal programs need plain Ctrl with a letter, so only the tabs use it, with
//! the keys that everyone knows from browsers. A setting gives those back.

use gpui_kit::{Action, App, KeyBinding, NoAction, actions};

actions!(
    plainshell,
    [
        Copy,
        Paste,
        Find,
        CloseFind,
        Close,
        SplitRight,
        SplitDown,
        NewTab,
        ReopenTab,
        Home,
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
        ToHosts,
        NextHost,
        PreviousHost,
        HostLeft,
        HostRight,
        FirstHost,
        LastHost,
        ConnectHost,
        LargerText,
        SmallerText,
        NormalText
    ]
);

/// Goes to the tab at this place.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = plainshell, no_json)]
pub struct SelectTab(pub usize);

/// Stands for the last tab, however many there are.
pub const LAST_TAB: usize = usize::MAX;

macro_rules! number {
    ($key:literal) => {
        pick(concat!("cmd-", $key), concat!("ctrl-", $key))
    };
}

/// The key for each tab. French keyboards have other characters there, and digits only with Shift.
/// Their 6 and 8 are left out, because one of them changes the size of the text, and programs need
/// the other.
const TAB_NUMBERS: [(&str, usize); 16] = [
    (number!("1"), 0),
    (number!("2"), 1),
    (number!("3"), 2),
    (number!("4"), 3),
    (number!("5"), 4),
    (number!("6"), 5),
    (number!("7"), 6),
    (number!("8"), 7),
    (number!("9"), LAST_TAB),
    (number!("&"), 0),
    (number!("é"), 1),
    (number!("\""), 2),
    (number!("'"), 3),
    (number!("("), 4),
    (number!("è"), 6),
    (number!("ç"), LAST_TAB),
];

/// Everything behind the locked screen.
pub const WORKSPACE: &str = "Workspace";
/// The part of the window showing one connection, whatever its state.
pub const SESSION: &str = "Session";
/// The terminal in it.
pub const TERMINAL: &str = "Terminal";
/// The same while connected, when every key that is not an app shortcut goes to the server.
pub const LIVE_TERMINAL: &str = "Terminal Live";
/// The same if the server gets the keys for tabs too.
pub const GREEDY_TERMINAL: &str = "Terminal Live Greedy";

/// The bar for finding text.
pub const FIND: &str = "Find";

/// The tab with the settings.
pub const SETTINGS: &str = "Settings";

/// One side of a files tab.
pub const FILES: &str = "Files";

/// The field above the hosts, and the chosen host.
pub const SEARCH: &str = "Search";
pub const HOSTS: &str = "Hosts";
/// The head of a column in a list of files.
pub const COLUMN: &str = "Column";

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
    let hosts = Some(HOSTS);
    let workspace = Some(WORKSPACE);
    let settings = Some(SETTINGS);
    let greedy = Some("Greedy");
    for (key, tab) in TAB_NUMBERS {
        cx.bind_keys([
            KeyBinding::new(key, SelectTab(tab), workspace),
            KeyBinding::new(key, NoAction, greedy),
        ]);
    }
    cx.bind_keys([
        KeyBinding::new(pick("cmd-t", "ctrl-t"), NewTab, workspace),
        KeyBinding::new(pick("cmd-shift-t", "ctrl-shift-t"), ReopenTab, workspace),
        KeyBinding::new("alt-home", Home, workspace),
        KeyBinding::new("ctrl-pagedown", NextTab, workspace),
        KeyBinding::new("ctrl-pageup", PreviousTab, workspace),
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
        KeyBinding::new(pick("cmd-w", "ctrl-shift-w"), Close, settings),
        KeyBinding::new(pick("cmd-w", "ctrl-w"), Close, settings),
        // Menus show the last one.
        KeyBinding::new(pick("cmd-w", "ctrl-w"), Close, session),
        KeyBinding::new(pick("cmd-d", "ctrl-shift-e"), SplitRight, session),
        KeyBinding::new(pick("cmd-shift-d", "ctrl-shift-o"), SplitDown, session),
        // By the characters on the keys, because their places differ between keyboards.
        KeyBinding::new(pick("cmd-=", "ctrl-="), LargerText, session),
        KeyBinding::new(pick("cmd-+", "ctrl-+"), LargerText, session),
        KeyBinding::new(pick("cmd--", "ctrl--"), SmallerText, session),
        KeyBinding::new(pick("cmd-0", "ctrl-0"), NormalText, session),
        KeyBinding::new("ctrl-tab", NextTab, Some(WORKSPACE)),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, Some(WORKSPACE)),
        KeyBinding::new("shift-pageup", PageUp, terminal),
        KeyBinding::new("shift-pagedown", PageDown, terminal),
        KeyBinding::new("enter", OpenEntry, entries),
        // Here it sorts.
        KeyBinding::new("enter", NoAction, Some(COLUMN)),
        KeyBinding::new("backspace", FolderUp, entries),
        KeyBinding::new("f2", Rename, entries),
        KeyBinding::new("delete", Delete, entries),
        KeyBinding::new("f5", Refresh, Some(FILES)),
        KeyBinding::new("down", ToHosts, Some("Search > Input")),
        KeyBinding::new("down", NextHost, hosts),
        KeyBinding::new("up", PreviousHost, hosts),
        KeyBinding::new("left", HostLeft, hosts),
        KeyBinding::new("right", HostRight, hosts),
        KeyBinding::new("home", FirstHost, hosts),
        KeyBinding::new("end", LastHost, hosts),
        KeyBinding::new("enter", ConnectHost, hosts),
        // The window uses these to move focus and copy text. Here they belong to the server.
        KeyBinding::new("tab", NoAction, live),
        KeyBinding::new("shift-tab", NoAction, live),
        KeyBinding::new("ctrl-c", NoAction, live),
        KeyBinding::new(pick("cmd-t", "ctrl-t"), NoAction, greedy),
        KeyBinding::new("ctrl-w", NoAction, greedy),
        KeyBinding::new("ctrl-pagedown", NoAction, greedy),
        KeyBinding::new("ctrl-pageup", NoAction, greedy),
    ]);
}
