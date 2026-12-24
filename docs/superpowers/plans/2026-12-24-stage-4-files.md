# Stage 4: Files Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Browse a saved host's files next to your own, and upload, download, rename, delete and make folders, with a queue that shows progress and can cancel and retry.

**Architecture:** `crates/ssh` gains a `files` module: one connection with one SFTP channel for browsing and one for transfers, so a long transfer does not delay browsing. Work runs on the existing Tokio threads; the app awaits results. In `crates/app` the connecting, identity and sign-in screens move out of the terminal view into a shared `Connection`, which the new files tab uses too. Terminals and files share the `DockArea`.

**Tech Stack:** `russh-sftp` 4.0.0, `tempfile` 3, GPUI Kit's `DataTable`

**Spec:** `docs/superpowers/specs/2026-12-24-termirust-design.md`

## Global Constraints

- Transfers write to a temporary name in the target folder and rename on success. Failure and cancelling remove it.
- Nothing is replaced or deleted without asking first.
- Names from a server are untrusted: never a path, never control characters on screen.
- File transfers use their own connection with a large receive window. Terminal connections keep 256 KB.
- No blocking file access on the interface thread.
- Shortcuts never use plain Ctrl+letter, except the table's own select all.
- Secrets never appear in logs, errors or `Debug` output.

## Decisions

- **Opening:** a host's row gains a Files button between Connect and Edit. A terminal's menu gains "Open files".
- **Layout:** this computer on the left, the server on the right, transfers below once there are any. Each side has Up, an editable path, New folder, Refresh and a menu with Rename, Delete and "Show hidden files". One Upload and one Download button act on the selection.
- **Enter or double-click** opens a folder, and copies a file to the other side.
- **Queue:** per tab, one transfer at a time, in order. It survives a dropped connection; Retry works after reconnecting and skips the files that already arrived.
- **Replacing** asks once per upload or download and names what exists. A replaced server file keeps its permissions, and a symbolic link stays a link: its target is replaced.
- **Folders** copy with everything in them. One file that fails does not stop the rest; the row then lists what is missing. Links to folders and special files are skipped and listed.
- **Deleting** is permanent on both sides, and the question says so and names the side. The recycle bin would need `unsafe` code or the `trash` library, whose author stopped maintaining it in December 2026. Links are removed, never what they point to.
- **Hidden files** are not shown at first; the line below the list always says how many there are.
- **Closing** a tab, the window or the vault asks first while something is connected or being copied.

| Key | Action |
|---|---|
| Enter | Open or copy |
| Backspace | Folder above |
| F2 | Rename |
| Delete | Delete |
| F5 | Refresh |
| Ctrl+Shift+W, Ctrl+Tab | Close, next tab, as in terminals |

## Review Focus

- A server that lists a file as `../../evil`, `C:evil`, `a\b`, `CON` or `file:stream`: downloading its folder writes nothing outside the chosen folder. Task 3.
- Two names on the server that differ only in case, downloaded to Windows: the second is reported, and does not silently replace the first. Task 3.
- The connection drops or the tab closes halfway through a file: no half-written file under the real name, and none left behind on this computer. Task 3.
- Something appears at the destination after the question was answered: it is reported, not replaced. Task 3.
- The user goes to another folder while a slow listing is on its way: the late answer does not replace the newer one. Task 5.

### Task 1: SFTP connection and browsing

**Files:** `crates/ssh/src/{lib,connect,shell,error}.rs`, `crates/ssh/src/files/{mod,remote}.rs`; tests `crates/ssh/tests/files.rs`, `crates/ssh/tests/support/{mod,sftp}.rs`

**Produces:**
- `open_files(Target) -> (Files, Receiver<Event>)`; `Files` is a cheap clone, and dropping the last one ends the connection
- `RemotePath`: `root()`, `typed(&str)`, `join(&str)`, `parent() -> Option<RemotePath>`, `name() -> String`, `Display`
- `Entry<P> { path: P, name: String, kind: Kind, size: Option<u64>, modified: Option<SystemTime>, hidden: bool }`; `Kind::{Folder, File, FolderLink, Other}`
- `Files::{home, resolve, list, existing, create_folder, rename, delete}`, async, usable from any executor
- `FileError::{NotFound, Denied, Exists, Lost, TimedOut, BadName, Full, Other(String)}`

- [x] Test server: an in-memory file system behind an `sftp` subsystem, with links, refused paths, a way to hold reads and writes, and odd names.
- [x] Failing tests: the home folder is listed with kinds, sizes and dates; links to folders and files are told apart, broken links included; control characters never reach `name`; rename refuses an existing name; delete removes a folder with its contents and only the link of a link; a refused folder gives `Denied`; a server without SFTP gives `Error::NoFiles`; a cut connection gives `Ended(Err(Lost))` and pending work ends.
- [x] Implement; tests pass; commit.

### Task 2: This computer

**Files:** `crates/ssh/src/files/local.rs`; tests in `crates/ssh/tests/local.rs`

**Produces:** `local::{home() -> PathBuf, parent(&Path) -> Option<PathBuf>, list(PathBuf), create_folder(PathBuf), rename(PathBuf, String)}`; `usable_name(&str) -> bool`. On Windows the empty path lists the drives and is the parent of each.

- [x] Failing tests: listing with kinds and sizes; parents up to the drives or `/`; rename and create refuse an existing name; `usable_name` refuses separators, `..`, control characters, and on Windows `:`, reserved names, and a trailing dot or space.
- [x] Implement; tests pass; commit.

### Task 3: Transfers

**Files:** `crates/ssh/src/files/transfer.rs`; tests `crates/ssh/tests/transfer.rs`

**Produces:**
- `Copy::{Upload { from: PathBuf, to: RemotePath }, Download { from: RemotePath, to: PathBuf }}`, where `to` is the final path
- `Files::transfer(&self, Copy, replace: bool, done: Arrived) -> Transfer`; `Arrived` is a cheap clone that remembers what is finished, for Retry
- `Transfer::next(&mut self) -> Option<Progress>`; `Transfer::finish(self) -> Result<Vec<Problem>, FileError>`; dropping a `Transfer` cancels it
- `Progress { bytes, total_bytes, files, total_files }`; `Problem { name: String, reason: String }`

- [x] Failing tests: files of 0 bytes, 1 byte and 5 MB arrive unchanged both ways; folders with empty folders inside; progress ends at the total; an existing target gives `Exists` without `replace`; a replaced server file keeps its mode and a link stays a link; replacing works without the `posix-rename` extension; cancelling and a cut connection leave no temporary file and no target; a refused file in a folder is a `Problem` and the rest arrives; retrying copies only what is missing; each line of the Review Focus that names this task.
- [x] Implement; tests pass; commit.

### Task 4: Shared connection screens

**Files:** `crates/app/src/connection.rs` (from `terminal/{view,ask}.rs`), `crates/app/src/terminal/view.rs`, `crates/app/src/workspace.rs`

**Produces:** `Connection`, an entity with `new(name, &Target)`, `begin(&Target)`, `follow(Receiver<Event>)`, `state()`, `cover()`, `bar()`; `SessionEvent`, the former `TerminalEvent` plus `OpenFiles`, sent by both kinds of tab

- [x] Move the code without changing behaviour. Every existing test passes unchanged.
- [x] Commit.

### Task 5: Browsing in the app

**Files:** `crates/app/src/files/{mod,view,pane,list,name}.rs`, `crates/app/src/{actions,device,icons,sidebar,workspace}.rs`; test `crates/app/tests/files.rs`

- [x] Failing headless tests: the Files button shows both sides; double-click and Enter open a folder, Backspace and Up go back; a typed path opens, and a wrong one keeps the list and shows why; sorting keeps folders first; hidden files are counted, then shown; new folder, rename and delete on both sides, with delete asking first; a late answer is ignored; unknown and changed identities show the same screens as a terminal; Files and terminal tabs sit side by side and Ctrl+Tab moves between them.
- [x] Implement; tests pass; commit.

### Task 6: Queue in the app

**Files:** `crates/app/src/files/{queue,view}.rs`; test `crates/app/tests/transfers.rs`

- [x] Failing headless tests: upload and download from the buttons and by double-click; several files run one after another; progress is shown; cancel leaves nothing behind and the next one starts; existing files ask first, and Cancel replaces nothing; a failed transfer shows why and Retry finishes it, also after reconnecting; clearing finished rows; closing a tab during a transfer asks first; the other side refreshes when something arrives.
- [x] Implement; tests pass; commit.

### Task 7: Check the whole stage

- [ ] The ignored OpenSSH test also uploads, downloads and compares. CI runs it.
- [ ] Measure both directions against OpenSSH and note the receive window used.
- [ ] Every check from the README passes.
- [ ] By hand on Windows against a real Linux server: transfer a large file, cancel it, retry it, and compare checksums; a folder both ways; replace a file and keep its permissions; browse during a transfer; look at both sides at the smallest window size.
- [ ] Search the vault and any files written for the test password and host name; neither appears.
- [ ] README describes what works; the design notes say what was measured.
