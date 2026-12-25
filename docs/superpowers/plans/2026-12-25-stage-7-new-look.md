# Stage 7: New Look Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The app looks finished: hosts are cards on a page of their own, open tabs sit at the top of the window, and an open terminal gets all of the space below them.

**Architecture:** The workspace draws the title bar with a strip of tabs in it. Each tab has its own `DockArea`, which only holds splits, so the toolkit draws no tabs any more. The sidebar becomes a menu of pages, and the list of hosts becomes `hosts_page.rs`. Colours that the toolkit has no name for live in `theme::Look`.

**Tech Stack:** as before. No new libraries.

**Spec:** `docs/superpowers/specs/2026-12-24-termirust-design.md`, and the picture of the new look that was approved on 2026-12-25.

## Global Constraints

- Text reaches a contrast of 4.5, and marks, rings and dots reach 3, in both looks.
- Everything still works without a mouse and has a name for screen readers.
- It still fits a window of 720 by 514.
- Layout ideas may resemble other clients. Artwork, icons and wording may not.
- Not tagged before this is done.

## Review Focus

- Many open tabs: they shrink, then scroll, and the one in use stays in view.
- Closing the last pane of a tab closes the tab; closing the last tab goes back to the hosts.
- A form with changes asks before a tab, the menu or the palette leaves it.
- Tabs lie in the area that moves the window: clicking or double-clicking one must not move or maximise it.
- Long names, hosts without a group, addresses without letters, narrow windows.

## Decisions

- **Tabs:** *Home* (the app's mark) comes first and leads to the menu pages. Then one per connection, with its icon, its name and the cursor from the app's icon: amber when connected, an outline while connecting, red after a failure. The one in use has a button to close it; the middle mouse button closes any. A plus opens the palette. The menu of the tab in use is at the end of the strip.
- **Splits** stay within their tab, and only terminals can be split, as before. *Next tab* and *Previous tab* step through the strip. Tabs can no longer be dragged into a split; the menu, the palette and the shortcuts do that.
- **Menu:** Hosts, Snippets, Keys and Settings, with Lock at the bottom. It is not there while a tab is open.
- **Hosts page:** search and *New host* on top, then a section per group with cards in as many columns as fit. A click chooses, a double-click connects. *Connect*, *Files* and *Edit* appear on the card that is pointed at or chosen. Left, Right, Up and Down follow what is seen.
- **Tiles:** two letters on a colour. A group keeps its colour for as long as its name and the other groups stay the same. Hosts without a group take theirs from their own name.
- **After a form:** back to the tab it was opened from, otherwise to the hosts.
- **Colours:** the blue and amber of the icon. Dark: bar `#0c0e13`, menu `#11141a`, page `#161a21`, card `#1f242d`, raised `#2a313d`. Light: `#e4e8ef`, `#edf0f5`, `#f7f8fa`, `#ffffff`, `#ebf0f8`, with the tab in view in white. Amber `#ffb454`, and `#c26a00` on light, where the brighter one is too faint.
- **Panes** have round corners and stand on the colour of the bar. In a split, the one in use has a blue edge.

---

### Task 1: Colours

**Files:** `crates/app/src/theme.rs`, `crates/terminal/src/palette.rs`

**Produces:** `theme::Look { bar, card, raised, shown, live, tiles }`, `theme::look(cx: &App) -> Look`

- [x] Extend `everything_is_readable` to the new surfaces, the cursor and the tiles; it fails
- [x] Implement; both contrast tests pass

### Task 2: Tabs in the title bar

**Files:** `crates/app/src/{workspace,session,ui,connection,palette,main}.rs`, new `crates/app/src/tabs.rs`; the views in `terminal`, `files` and `run`; `crates/app/tests/{tabs,palette}.rs`, `tests/common/mod.rs`

**Produces:** `Tab { dock, sessions, last }`, `Page::{Hosts, Tab, ..}`, `Destination::{Hosts, Tabs, ShowTab(EntityId), ..}`, `ui::title_bar()`, `connection::Mark`, `View::{name, icon, mark}`

- [x] Tests: clicking tabs, closing one in front and one behind, closing a split pane by pane, the last tab, the middle button, many tabs, going home and back, a form with changes
- [x] Implement; tests pass

### Task 3: The hosts page and the menu

**Files:** `crates/app/src/sidebar.rs` becomes `menu.rs` and `hosts_page.rs`; `crates/app/tests/{hosts,keyboard}.rs`

**Produces:** `hosts_page::{initials(&Host) -> String, colors(&[Option<&str>], n) -> Vec<usize>, columns(width: f32) -> usize}`

- [x] Unit tests for the letters, the colours and the columns; window tests for the arrows across groups and rows, and for the smallest window
- [x] Implement; tests pass

### Task 4: The other screens

- [x] Files, results, snippets, keys, forms, settings and the lock screen use the same cards, corners and headings
- [x] Look at each in both looks and at the smallest size

### Task 5: Wrap up

- [x] Guide, README and pictures; all checks; a real connection by hand; commit
