# Stage 5: Snippets Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Save commands as snippets, insert or run them in the current terminal, run them on several hosts with separate results, and reach every host, snippet and action from a command palette.

**Architecture:** The vault stores snippets. `crates/ssh` gains `run_command`, which runs one command without a terminal and reports its exit. `crates/terminal` gains `PlainText`, which turns output into safe text of limited size. The app gets a Snippets page, a page to choose hosts, a third kind of tab with the results, and a palette built on GPUI Kit's `Command`. Each host in a results tab reuses `Connection`, so questions and identity checks work as in the other tabs.

**Tech Stack:** `russh` exec channels, `alacritty_terminal::vte`, GPUI Kit's `Command`, `Textarea` and `Checkbox`. No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-24-termirust-design.md`

## Global Constraints

- Running on several hosts always shows the host list and the command first.
- Each host has separate output and a separate exit status.
- Snippets are encrypted in the vault with everything else.
- Output from a server is untrusted: no control characters or escape sequences reach the screen or the clipboard.
- Output kept in memory is limited. Reading more slows the server down; it never blocks the interface.
- Shortcuts never use plain Ctrl+letter. The palette is Ctrl+Shift+P, or Cmd+Shift+P on macOS.
- Secrets never appear in logs, errors or `Debug` output.

## Decisions

- **A snippet** is a name and a command, which can have several lines. Spaces and empty lines around the command are removed when saving. Variables, folders and tags are left out of version one.
- **Snippets page:** opened from the sidebar, next to Keys. Each row has "Run…" and "Edit". Adding and editing uses a form like the one for hosts, including the question about unsaved changes.
- **Choosing a snippet** in the palette or with "Run…" shows a second step: "Insert in *web*", "Run in *web*", "Run on hosts…". Insert comes first, so pressing Enter twice never runs anything. Without a connected terminal in the tab used last, only "Run on hosts…" is left, so that page opens at once.
- **Insert** pastes, so a program that supports bracketed paste runs nothing. For the others the existing question about several lines appears. **Run** pastes and presses Enter.
- **Run on hosts** is a page with the command, a search field and a list of hosts with checkboxes. Nothing is chosen at first. Chosen hosts stay in view whatever is searched for, and the button says how many there are.
- **Results** open in a tab: hosts with their status on the left, the output of the chosen one on the right. The other tabs stay usable.
- **All hosts run at once**, each on its own connection. One failure does not stop the rest.
- **No terminal, no input:** commands get no terminal and their input is closed. One that asks for a password fails at once instead of waiting forever.
- **Stop** sends the command the TERM signal and closes the connection after at most one second. The status says "Stopped", and that the command may still be running on the server, because servers may ignore the signal.
- **Output** keeps the last 256 KB per host, and says so when something was left out.
- **Closing** a results tab, the window or the vault asks first while a command is running.
- **Palette groups:** Hosts (connect), Snippets, Actions, Files. Actions that need a tab are only listed when there is one.

| Status | Shown as |
|---|---|
| Exit 0 | Done |
| Other exit status | Failed, exit code *n* |
| Ended by a signal | Ended by signal *name* |
| Ended without saying how | Ended |
| Question waiting | Needs your answer |
| Not connected | Could not connect, with the reason |

## Review Focus

- A command that reads input, such as `cat` or `sudo`: it ends by itself. Task 2.
- A command that never stops printing, such as `yes`: memory stays limited, the app stays responsive and Stop works. Tasks 2 and 5.
- Someone types in the palette and presses Enter before the list has been drawn again: what matches the text is chosen, not what was first before. Task 4.
- One of the hosts has a changed identity: only that one is blocked, and nothing is sent to it. Task 5.
- A vault from before this stage: it opens, and has no snippets. Task 1.

### Task 1: Snippets in the vault

**Files:** `crates/vault/src/{lib,model,search}.rs`; tests `crates/vault/src/tests/model.rs`

**Produces:** `Snippet { id: SnippetId, name: String, command: String }`; `Contents::{snippets, upsert_snippet, remove_snippet}`; `search_snippets(&[Snippet], &str) -> Vec<&Snippet>`, sorted by name, matching every word in the name or command

- [x] Failing tests: upsert replaces by ID, remove, search and order, contents without snippets still load
- [x] Implement; tests pass; commit

### Task 2: Running a command

**Files:** `crates/ssh/src/{lib,command,error}.rs`, `crates/terminal/src/{lib,plain}.rs`; tests `crates/ssh/tests/command.rs`, `crates/ssh/tests/support/mod.rs`, `crates/terminal/tests/plain.rs`

**Produces:**
- `run_command(target: Target, command: String, output: impl Output) -> (Command, Receiver<Event>)`; `Event::Connected` means that the command has started
- `Command::exit() -> Option<Exit>`, known once `Event::Ended(Ok(()))` arrives; `Exit::{Status(u32), Signal(String), Unknown}`
- `Command::stop(self) -> impl Future<Output = ()>`, done once the connection has ended; dropping a `Command` does the same in the background
- `Error::NoCommand`: "The server did not run the command."
- `PlainText::{new(limit: usize), write(&[u8]), text() -> &str, is_cut() -> bool}`

- [x] The test server runs commands: `echo TEXT`, `fail CODE` (prints to both streams), `die SIGNAL`, `input` (ends when its input is closed), `forever`, `wait` (ends on a signal), `stubborn` (ignores signals), `vanish` (closes without a status); it logs `exec COMMAND` and `signal NAME`; a rule refuses commands
- [x] Failing tests: output of both streams and status; signal; no status; input is closed; refused; lost connection is an error, not an exit; stopping sends TERM, ends within the limit and leaves no connection; endless output keeps to the speed of a slow reader; the banner is not part of the output
- [x] Failing tests for `PlainText`: text split inside a character or a sequence; colours, titles and control characters are gone; `\r\n` and `\n` are one line end; a lone `\r` starts the line again; invalid bytes; the limit cuts at a line start, or inside one very long line at a character
- [x] Implement; tests pass; commit

### Task 3: Snippets page

**Files:** `crates/app/src/snippets/{mod,page,form}.rs`, `crates/app/src/{lib,sidebar,workspace}.rs`; tests `crates/app/tests/snippets.rs`

- [x] Failing headless tests: add, edit and delete; name and command are required, and the first wrong field gets the keyboard; several lines are kept; unsaved changes ask first; the list is sorted and says when it is empty; what is saved is in the vault after locking
- [x] Implement; tests pass; commit

### Task 4: Palette, insert and run

**Files:** `crates/app/src/{palette,actions,workspace,icons}.rs`, `crates/app/src/terminal/view.rs`; tests `crates/app/tests/palette.rs`

**Produces:** `TerminalView::{insert(text), run(text)}`; actions `Palette` and `Snippets`; the terminal's menu gains "Snippets…"

- [x] Failing headless tests: the shortcut works from a terminal, a files tab, a page, and when nothing has been clicked yet; it finds a host by name, address and tag and connects; Escape gives the keyboard back; typing and pressing Enter without a redraw takes the match; Enter twice on a snippet inserts and runs nothing; "Run" runs; several lines without bracketed paste ask first when inserting; without a terminal only hosts are offered; each action does its work; locked screens and open dialogs ignore the shortcut
- [x] Implement; tests pass; commit

### Task 5: Running on several hosts

**Files:** `crates/app/src/run/{mod,page,view}.rs`, `crates/app/src/{connection,workspace,ui}.rs`; tests `crates/app/tests/run.rs`

- [x] Failing headless tests: nothing runs before the button is clicked; the button needs a host; chosen hosts stay in view while searching; two hosts, one fails, with separate output and status; a host that cannot be reached; a new identity and a password are asked for one host while the other goes on; a changed identity blocks only that host; stop one and all; run again on one host, with what is saved by then; copy output; closing asks while something runs; the server gets no second connection when a tab is closed
- [x] Implement; tests pass; commit

### Task 6: Check the whole stage

- [x] The ignored OpenSSH test also runs commands: output, status, closed input and stop
- [x] Every check from the README passes
- [x] By hand on Windows against two real Linux servers, one failing: results are clear; a multi-line snippet inserts and runs in bash; endless output and Stop; the palette, the pages and the results at the smallest window size
- [x] Search the vault and any files written for the test password, host name and snippet; none appears
- [x] README describes what works
