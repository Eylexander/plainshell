# Stage 11: Terminal Themes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Choose the colours of all terminals from a list of well-known themes.

**Architecture:** `plainshell-terminal` holds the themes and makes their text readable. The app saves the name of one, and `theme::palette` gives its colours instead of those that follow the app. Applying the app's theme again already reaches every open terminal.

**Tech Stack:** nothing new.

**Spec:** `docs/superpowers/specs/2026-12-27-terminal-themes-design.md`

## Global Constraints
- Text on the plain background has a contrast of at least 4.5, and the two blacks 3.
- *Same as the app* is the default and looks exactly as before.
- No new dependency.

## Review Focus
- A saved name that this version does not know: the usual colours, and the other settings stay.
- The app or the system goes from light to dark: a chosen theme stays.
- A terminal that is open in a hidden tab gets the new colours too.
- The list in the smallest window, and with the keyboard alone.
- Find in a theme with little contrast, such as Solarized: the current match differs from the others.

---

### Task 1: The themes
**Files:** new `crates/terminal/src/themes.rs`; `palette.rs`, `lib.rs`
**Produces:** `Theme { id: &'static str, name: &'static str, palette: Palette }`, `Theme::all() -> &'static [Theme]`, `Theme::find(id: &str) -> Option<&'static Theme>`
- [x] Tests: `text_is_readable` for every theme; names and ids are unique; published colours stay in `ansi`; matches, selection and background can be told apart; they fail
- [x] Implement; tests pass

### Task 2: The setting
**Files:** `crates/app/src/{settings.rs,theme.rs}`
**Produces:** `Settings::terminal_theme: Option<String>`, `theme::app_palette(&App) -> Palette`; `theme::palette(&App)` gives the chosen one
- [x] Tests: saved and read again; an unknown name becomes `None` and costs nothing else; they fail
- [x] Implement; tests pass

### Task 3: The list
**Files:** `crates/app/src/settings_page.rs`; `crates/app/tests/{settings.rs,keyboard.rs}`
- [x] Tests: a click recolours an open terminal without a new connection; the theme of the app no longer matters; *Same as the app* undoes it; the arrows work; they fail
- [x] Implement with radios `terminal-theme-app` and `terminal-theme-{id}`; tests pass

### Task 4: Finish
- [x] Guide, README and CHANGELOG; all checks; look at it

### Task 5: After a first try
**Files:** new `crates/terminal/src/prompt.rs`; `frame.rs`; `crates/app/src/{workspace.rs,tabs.rs,menu.rs,actions.rs}`
- [x] Tests: plain prompts get colours, and nothing else does; the settings are a tab that keeps its state, closes in every way and goes back; they fail
- [x] Implement; tests pass; look at it
