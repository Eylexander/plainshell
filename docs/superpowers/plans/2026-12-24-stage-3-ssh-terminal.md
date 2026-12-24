# Stage 3: SSH Terminal Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Connect to a saved host and work in it: sign in, check the server's identity, and use tabs, splits, find, copy and paste, and reconnect.

**Architecture:** `crates/ssh` runs connections on its own Tokio threads and hands output to a callback, so a slow terminal slows the server instead of filling memory. `crates/terminal` wraps Alacritty's engine and turns it into plain drawing data and key bytes. `crates/app` joins the two, draws the grid, and arranges terminals in GPUI Kit's `DockArea`.

**Tech Stack:** `russh` 0.67.1, `tokio` 1, `async-channel` 2, `alacritty_terminal` 0.26.0, `gpui-kit` 1.1.0

**Spec:** `docs/superpowers/specs/2026-12-24-termirust-design.md`

## Global Constraints

- Nothing secret is sent before the server's identity is accepted. A changed identity ends the connection; it is never a question with a "continue" button.
- Terminal connections use a 256 KB receive window. Redraws are signalled per 16 KB parsed.
- Servers may set the clipboard but never read it.
- Key events with `prefer_character_input` stay unhandled, so AltGr arrives as text.
- App shortcuts never use plain Ctrl+letter.
- Secrets never appear in logs, errors or `Debug` output.
- Terminal type is `xterm-256color`.

## Decisions

- **Sidebar:** a host shows its Connect and Edit buttons while it is selected or under the pointer. Double-click or Enter connects. In the search box, Enter connects to the first match.
- **Server identity** is saved per address and port, as algorithm and SHA-256 fingerprint. When connecting, the saved algorithm is asked for first, so a server that gains a second key raises no false alarm.
- **Passwords:** if the server only offers prompts instead of plain password sign-in, a saved password answers a single hidden prompt once. After a rejection the user is asked, three attempts at most.
- **End of a session:** the text stays on screen with the reason and a Reconnect button, whether it ended normally or was dropped. Enter reconnects.
- **Paste:** a paste with several lines asks first, unless the program in the terminal says it handles pastes itself.
- **Locking the vault or closing the window** with open connections asks first.

| Action | Windows and Linux | macOS |
|---|---|---|
| Copy, paste | Ctrl+Shift+C, Ctrl+Shift+V | Cmd+C, Cmd+V |
| Find | Ctrl+Shift+F | Cmd+F |
| Split right, down | Ctrl+Shift+E, Ctrl+Shift+O | Cmd+D, Cmd+Shift+D |
| Close | Ctrl+Shift+W | Cmd+W |
| Next, previous tab | Ctrl+Tab, Ctrl+Shift+Tab | same |
| Scroll a page | Shift+PageUp, Shift+PageDown | same |

## Review Focus

- A server that starts a "synchronized update" and never ends it: the screen still refreshes after the engine's timeout. Tasks 2 and 4.
- A server that floods terminal queries without reading the replies: memory stays bounded. Task 4.
- Pasted text containing the end-of-paste sequence: it cannot break out and run commands. Task 3.
- A server that accepts the network connection and then says nothing: connecting gives up after 15 seconds. Task 4.
- The tab is closed while a question is on screen or while connecting: the connection ends and nothing is left running. Tasks 4 and 5.

### Task 1: Known servers

**Files:** `crates/vault/src/model.rs`, `crates/vault/src/tests/model.rs`

**Produces:** `KnownServer { address: String, port: u16, algorithm: String, fingerprint: String }`; `Contents::known_servers: Vec<KnownServer>`; `Contents::known_server(&self, address: &str, port: u16) -> Option<&KnownServer>`; `Contents::trust(&mut self, KnownServer)`

- [x] Failing tests: `trusting_replaces_only_the_same_address_and_port`; `addresses_ignore_case`; the version 1 fixture still opens with no known servers.
- [x] Implement; tests pass; commit.

### Task 2: Terminal engine

**Files:** `crates/terminal/src/{lib,engine,frame,palette,find}.rs`; tests `crates/terminal/tests/{screen,find}.rs`

**Produces:**
- `Terminal::new(Size { cols, rows }, impl Fn(Notice) + Send + Sync + 'static) -> (Terminal, Feeder)`; `Terminal` is a cheap clone
- `Notice::{Reply(Vec<u8>), Title(Option<String>), Copy(String), Bell}`
- `Feeder::{feed(&mut self, &[u8]), deadline(&self) -> Option<Instant>, flush(&mut self)}`
- `Terminal::{resize, frame(&Palette) -> Frame, scroll(Scroll), mode() -> Mode, text() -> String}`
- `Terminal::{select(SelectKind, Cell, Side), extend(Cell, Side), clear_selection, selected_text() -> Option<String>}`
- `Terminal::find(&self, query: &str, Step) -> bool`, `clear_find`
- `Frame { runs: Vec<Run>, cursor: Option<Cursor>, highlights: Vec<Highlight>, offset: usize, history: usize }`

- [x] Failing tests: text, wrapping and wide characters land in the right cells; colours, bold, inverse and hidden cells; a cursor-position query produces a reply; a clipboard query produces none while a clipboard store gives `Copy`; an unfinished synchronized update has a `deadline` and appears after `flush`; resizing keeps text; selection by character, word and line; find moves through history in both directions, wraps round, treats `.` literally, and finds nothing for an empty query.
- [x] Implement; tests pass; commit.

### Task 3: Keys, mouse and paste

**Files:** `crates/terminal/src/input.rs`; test `crates/terminal/tests/input.rs`

**Produces:** `key(name: &str, Modifiers { ctrl, alt, shift }, Mode) -> Option<Vec<u8>>`; `mouse(MouseAction, Cell, Modifiers, Mode) -> Option<Vec<u8>>`; `wheel(lines: i32, Cell, Modifiers, Mode) -> Wheel::{Send(Vec<u8>), Scroll(i32)}`; `paste(&str, Mode) -> Vec<u8>`; `paste_runs_commands(&str, Mode) -> bool`

- [x] Failing table tests: arrows in both cursor modes; Home, End, Insert, Delete, Page keys and F1 to F12, plain and with modifiers; Ctrl with letters, space and `[ \ ] ^ _`; Alt as an escape prefix; Shift+Tab; SGR and older mouse reports, with positions beyond 223 dropped in the older form; wheel as reports, as arrows in full-screen programs, and as scrolling otherwise; paste normalises line endings and removes escape characters.
- [x] Implement; tests pass; commit.

### Task 4: Connections

**Files:** `crates/ssh/src/{lib,connect,auth,error}.rs`; tests `crates/ssh/tests/{connect.rs,support/mod.rs,openssh.rs}`

**Produces:**
- `Target { address, port, username, sign_in: SignIn, known: Option<Identity> }`; `SignIn::{Password(Option<Hidden>), Key { private: Hidden, passphrase: Option<Hidden> }, Interactive}`; `Identity { algorithm, fingerprint }`
- `trait Output: Send { fn write(&mut self, &[u8]); fn deadline(&self) -> Option<Instant>; fn flush(&mut self) }`
- `open_shell(Target, cols: u16, rows: u16, impl Output) -> (Shell, Receiver<Event>)`; dropping `Shell` ends the connection
- `Shell::{send(Vec<u8>), reply(Vec<u8>), resize(cols, rows)}`; `reply` drops data when the server is not reading
- `Event::{UnknownServer { identity, accept: Reply<bool> }, Ask { title, text, prompts: Vec<Prompt { text, echo }>, answer: Reply<Vec<Hidden>> }, Connected, Ended(Result<(), Error>)}`
- `Error::{NotFound, Refused, TimedOut, ServerChanged { saved, offered }, Rejected, UnreadableKey, Lost, Protocol, ..}` with messages a user can act on

- [x] In-process server for the tests: every sign-in method, a chosen host key, commands to echo, flood, exit, hang and drop.
- [x] Failing tests: each sign-in method; password by prompt; wrong password asks again and gives up after three; key then one-time code; unknown server asks before any sign-in attempt; refusal sends nothing; changed server is refused before any sign-in attempt; a second host key raises no alarm; echo, resize, 20 MB of output intact; normal exit versus dropped connection; refused port, unknown name, silent server; closing mid-question ends the server's connection; unread replies stay bounded.
- [x] Implement; tests pass; commit.
- [x] `openssh.rs`, `#[ignore]`d and driven by environment variables, runs against a real `sshd` in CI.

### Task 5: Terminal view

**Files:** `crates/app/src/terminal/{mod,view,grid,ask}.rs`; tests `crates/app/tests/terminal.rs` and the shared SSH test server

**Produces:** `TerminalView::new(Connection, window, cx)`; `TerminalEvent::{Trust(Identity), Live(bool)}`

- [x] Failing headless tests: first connection shows the fingerprint, and accepting saves it and connects; the next connection does not ask; a changed server is blocked and shows both fingerprints; a missing password is asked for in a hidden field; typed text reaches the server and its output appears; an ended session keeps its text and reconnects.
- [x] Implement; tests pass; commit.

### Task 6: Tabs, splits and sidebar

**Files:** `crates/app/src/{workspace,sidebar,actions}.rs`; tests `crates/app/tests/{hosts,tabs}.rs`

- [x] Failing headless tests: double-click and search-then-Enter connect; Edit opens the form, and leaving it returns to the terminals; two tabs keep separate sessions; split opens the same host beside it; closing the last tab returns to the start page; locking with open connections asks, and confirming ends them.
- [x] Implement; tests pass; commit.

### Task 7: Copy, paste, find and mouse

**Files:** `crates/app/src/terminal/{view,grid,find}.rs`; test `crates/app/tests/terminal.rs`

- [x] Failing headless tests: drag then copy; a paste with several lines asks first; find highlights and moves; wheel scrolls history, and mouse clicks reach a program that asked for them.
- [x] Implement; tests pass; commit.

### Task 8: Check the whole stage

- [x] Every check from the README passes.
- [x] By hand on Windows against a real Linux server: `vim`, `htop`, `tmux` and `less` while resizing; AltGr and accents; several pasted lines; a very large file followed by Ctrl+C; a changed server identity is blocked. Done against OpenSSH on Alpine Linux in Docker, with simulated keys and clicks.
- [x] Search the vault and any files written for the test password and host name; neither appears.
- [x] README describes what works.
