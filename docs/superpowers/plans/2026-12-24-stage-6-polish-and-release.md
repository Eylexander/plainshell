# Stage 6: Polish and Release Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A new user on Windows can install the app, set it up to their liking, use all of it from the keyboard, and find help, and a release can be made with one tag.

**Architecture:** `settings.rs` keeps a small file next to the vault and applies it to the whole app. `theme.rs` holds both themes. The terminal's palette follows the theme and is part of `Terminal`, so programs that ask for the background get the right answer. A Settings page joins the other pages. `packaging/windows` turns a release build into an installer, a zip and checksums, both on a developer's machine and in `release.yml`.

**Tech Stack:** GPUI Kit's `Theme`, `TitleBar`, `RadioGroup` and `Switch`; `embed-resource` (already in the lock file through GPUI) for the icon and version details; Inno Setup 6 for the installer; `cargo-about` for the notices of the libraries.

**Spec:** `docs/superpowers/specs/2026-12-24-termirust-design.md`

## Global Constraints

- Light and dark themes, one accent colour, consistent spacing.
- Everything personal stays in the vault. The settings file may only hold what the lock screen needs or what says nothing about the user: theme, text size, window size.
- Shortcuts never use plain Ctrl+letter.
- Windows is the only platform that gets published. macOS and Linux keep building in CI.
- Nothing is pushed, tagged or published by this plan. The workflow makes a *draft* release, so a person always presses the last button.
- The name stands in as few places as possible, because it changes before the first release.

## Review Focus

- A settings file that is damaged, from a newer version, or cannot be written: the app starts with sensible values, keeps working, and says when saving failed.
- The master password is changed while this device remembers the vault: the next start must still open it.
- The theme changes while terminals are open: their old and new text is readable at once, and programs are told the new background.
- Text in the 16 basic colours on the light background: white and yellow must stay readable.
- Installing over a running copy, and uninstalling: the vault is never touched.

## Decisions

- **Settings page:** a gear in the sidebar's last row, next to the lock. Four sections: Appearance, Terminal, Security, About. Every change applies at once; only the master password has a button.
- **Theme:** same as system (the default), light, dark. The terminal follows it.
- **Accent:** blue, already used for selections and the focused row. It colours the main button, focus rings, folders and links.
- **Terminal text size:** 8 to 32, 14 at first. Ctrl+Plus, Ctrl+Minus and Ctrl+0 (Cmd on macOS) change it for all terminals, as do the settings and the palette.
- **Terminal palettes** have two sets of the 16 basic colours: as they are, and adjusted for text on the plain background. White on blue stays white; white on nothing stays readable.
- **Window size** is remembered, not its position, which may no longer exist.
- **Master password:** asks for the current one, the new one twice. Runs away from the interface thread. Wrong or weak passwords are reported next to the field.
- **Remember on this device** can be switched on and off without locking.
- **Hosts from the keyboard:** the list is one stop for Tab. Up, Down, Home and End choose, Enter connects, Tab goes on to the buttons of the chosen host. Down in the search field goes to the list.
- **Left out:** auto-lock (it would cut connections), scrollback size, font choice, custom colours, update checks (the app contacts nobody but the user's servers).
- **Installer:** per user, no administrator needed, English, start menu entry, optional desktop icon. Uninstalling keeps the vault, and the guide says where it is.
- **C runtime:** linked in, so nothing else has to be installed.
- **Version:** 0.1.0. The tag must match `Cargo.toml`.

---

### Task 1: Settings that last

**Files:** `crates/app/src/{settings,lib,main,session}.rs`; tests in `settings.rs`, `crates/app/tests/settings.rs`, `crates/app/tests/common/mod.rs`

**Interfaces — produces:**
- `settings::{Settings, ThemeChoice::{System, Light, Dark}}`, `Settings { theme, text_size: f32, window: Option<(f32, f32)> }`
- `Settings::load(folder: &Path, cx: &mut App)`, `Settings::get(cx: &App) -> &Settings`, `Settings::change(cx: &mut App, impl FnOnce(&mut Settings)) -> Result<(), String>`

- [x] Failing unit tests: a missing, damaged or partly unknown file gives the usual values; `text_size` outside 8–32 is limited; what was saved is loaded again; a folder that cannot be written gives an error and keeps the change for this run
- [x] Implement; the window opens with the size it last had, at least `MIN_WINDOW_SIZE`; tests pass; commit

### Task 2: Themes

**Files:** `crates/app/src/{theme,session,main,ui}.rs`, `crates/app/src/terminal/{grid,view}.rs`, `crates/terminal/src/{palette,frame,engine}.rs`; tests in `theme.rs`, `crates/terminal/tests/screen.rs`, `crates/app/tests/settings.rs`

**Interfaces — produces:**
- `theme::apply(window: &Window, cx: &mut App)`
- `Palette::{DARK, LIGHT}` with `text: [Rgb; 16]`; `Terminal::set_palette(&self, Palette)`, `Terminal::palette(&self) -> Palette`; `Terminal::frame(&self) -> Frame`

- [x] Failing tests: every pair of text and background colour in both themes has a contrast of 4.5, or 3 for icons and frames; each of `Palette::*.text` has 4.5 on its background, 3 for the two blacks; white on blue is unchanged; a colour the server sent itself is unchanged; OSC 11 answers with the palette in use; the theme follows the setting, and the system when set to do so
- [x] Implement, with the toolkit's title bar in every state of the window; tests pass; commit

### Task 3: Settings page

**Files:** `crates/app/src/{settings_page,workspace,sidebar,palette,actions,session}.rs`, `crates/vault/src/{file,lib}.rs`; tests `crates/app/tests/settings.rs`, `crates/vault/src/tests/file.rs`

**Interfaces — produces:**
- `Vault::password_change(&self) -> PasswordChange`; `PasswordChange::prepare(self, current: &Secret, new: &Secret) -> Result<NewPassword, VaultError>` (slow, `Send`); `Vault::apply(&mut self, NewPassword) -> Result<(), VaultError>`
- `Workspace::new(vault, device: Rc<dyn Device>, lock, window, cx)`
- Actions `Settings`, `LargerText`, `SmallerText`, `NormalText`

- [x] Failing tests: theme and text size change at once and are saved; larger text gives a smaller terminal, and the server hears of it; the shortcuts and palette entries do the same; password: wrong current, too short, not repeated, then right, after which the old one no longer opens the vault, the new one does, and a remembered device still does; remember on and off; the version is shown
- [x] Implement; tests pass; commit

### Task 4: Keyboard and screen readers

**Files:** `crates/app/src/{sidebar,workspace,actions}.rs` and whatever the check finds; test `crates/app/tests/keyboard.rs`

- [x] Failing tests: Down from the search field, arrows, Home, End and Enter in the host list; Tab reaches the buttons of the chosen host; a host can be added, edited, connected and deleted without a mouse; every page's controls can be reached with Tab, and every button and field on every page has a name
- [x] Implement; fix what the test finds; tests pass; commit

### Task 5: Icon, name and version details

**Files:** `crates/app/{build.rs,Cargo.toml}`, `crates/app/src/lib.rs`, `packaging/icon.{svg,ico,png}`, `packaging/windows/app.rc`

**Interfaces — produces:** `termirust::NAME`, the one place in the app with the name.

- [x] Draw an icon that reads at 16 pixels and does not resemble Termius; embed it with the version details; check in Explorer's properties and the taskbar; commit

### Task 6: Installer, checksums and release workflow

**Files:** `packaging/windows/{build.ps1,installer.iss}`, `about.{toml,hbs}`, `.github/workflows/release.yml`, `packaging/README.md`

- [x] `build.ps1` makes `dist/` with the installer, the zip and `SHA256SUMS`; the program needs no DLL that Windows lacks
- [x] Install, start, install again over a running copy, and uninstall; the vault stays and nothing else does
- [x] `release.yml`: on a tag `v*` that matches the version, run all tests, build, attest where it was built, and make a draft release; check it with `actionlint`; commit

### Task 7: User guide

**Files:** `docs/guide.md`, `docs/images/*.png`, `README.md`, `SECURITY.md`, `CHANGELOG.md`

- [x] Guide: install (with the Windows warning about unsigned programs), first host, identity question, files, snippets, shortcuts, settings, where the data is, backup, forgotten password, common errors with their exact wording; screenshots show made-up servers only
- [x] README for people who arrive to use the app, building from source further down; `SECURITY.md` for a released app; commit

### Task 8: Check the whole stage

- [x] Every check from the README passes
- [x] By hand on Windows with the installed release build, against a real Linux server: the design's list of seven, in both themes; speed and memory of the release build with endless output
- [x] Follow the guide from the first line as a new user would
- [x] Search the vault, the settings and any files written for the test password, host name and snippet; none appears

Not done by hand: pasting several lines, and signing in with a key as the guide describes. Tests cover both. The release workflow has never run, because there is no repository on GitHub yet.
