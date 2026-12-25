# Stage 9: Title Bar, Splits and Importing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** KDE's own window buttons, splits that show different servers, and hosts imported from SSH config and CSV files.

**Architecture:** `crates/vault/src/import.rs` turns text into hosts and knows nothing of files or windows. `crates/app/src/import/` reads the files and shows the list. Splits reuse the palette and the function that already puts a session beside another.

**Tech Stack:** what is there already, and `csv` for reading CSV.

**Spec:** `docs/superpowers/specs/2026-12-25-desktop-splits-import-design.md`

## Global Constraints
- Nothing is saved before the user chose it, and everything chosen is saved in one step.
- Passwords and keys from files are `Secret` from the start, and never shown or logged.
- Shortcuts stay as they are.

## Review Focus
- CSV with semicolons, a byte order mark, quoted commas, or accents that are not UTF-8.
- `Host *` before and after, several names on a line, `Key=value`, quotes, an `Include` that includes itself.
- The same key for many hosts; a key that is saved already; one with a passphrase; one that is missing.
- Moving the last pane out of a tab; the pane next to which something goes was closed meanwhile.
- A desktop that has no title bar of its own to offer.

---

### Task 1: Reading files
**Files:** new `crates/vault/src/import.rs`; `crates/ssh/src/keys.rs`
**Produces:** `import::{Found, Read, parse_csv(&str) -> Option<Read>, parse_ssh_config(&str, &mut dyn FnMut(&str) -> Vec<String>) -> Read}`, `keys::fingerprint(&str) -> Option<String>`
- [x] Tests for each line of the review focus that is about text; they fail
- [x] Implement; tests pass

### Task 2: The page
**Files:** new `crates/app/src/import/{mod.rs,page.rs}`; `workspace.rs`, `hosts_page.rs`, `menu.rs`, `palette.rs`; new `crates/app/tests/import.rs`
- [x] Tests: the user's own config, a CSV file, keys, what is saved already, nothing usable, cancelling
- [x] Implement; tests pass; look at it

### Task 3: Splits
**Files:** `palette.rs`, `tabs.rs`, `workspace.rs`; `crates/app/tests/{tabs,palette}.rs`
- [x] Tests: Enter gives the same server, another server, something from another tab, its old tab closes, it stays connected, no question with a single possibility
- [x] Implement; tests pass

### Task 4: Title bar
**Files:** `main.rs`, `settings.rs`, `settings_page.rs`, `session.rs`, `ui.rs`; `crates/app/tests/settings.rs`
- [x] Implement; look at it in a container under Wayland and X11, with a desktop that draws title bars and one that does not

### Task 5: Release
- [ ] Guide, README, CHANGELOG; version 0.3.0; all checks; commit, tag, check the draft
