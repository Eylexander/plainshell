# Stage 8: Updates and Packages Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An `.msi`, a package for Arch Linux, and an app that updates itself on both.

**Architecture:** A new crate `plainshell-update` asks, checks and downloads, and knows how each kind of package is installed. It has no interface and blocks. `crates/app/src/updates.rs` runs it on a thread of its own and keeps the state that the menu and the settings show.

**Tech Stack:** ureq 3 with rustls and ring, and the system's certificates; ssh-key, sha2 and semver, which are in the build already; WiX 5; makepkg.

**Spec:** `docs/superpowers/specs/2026-12-25-updates-and-packages-design.md`

## Global Constraints
- WiX stays at 5.0.2, the last version without a maintenance fee.
- Nothing is installed or opened before its signature and hash are checked.
- Tests never use the network.
- Nothing needs an administrator on Windows.

## Review Focus
- A signature by another key, for another purpose, or for other text; an older or equal version; a file that is longer, shorter or different.
- No connection, a proxy's login page instead of the file, a release without a file for this system.
- Connections, copies and forms that are open when the update is ready.
- The vault gets locked during the download.
- Cancelling the password question on Linux.

---

### Task 1: The crate
**Files:** `crates/update/{Cargo.toml,key.pub,src/lib.rs,src/install.rs,tests/updates.rs}`
**Produces:** `Source { address, key, current, package, folder }`, `Source::check() -> Result<Option<Release>, Error>`, `Source::get(&Release, &dyn Fn(u64)) -> Result<PathBuf, Error>`, `Package::{Msi, Pacman}`, `Package::of_this_copy()`, `Package::install(&Path) -> Result<Restart, Error>`, `Restart { program, arguments }`
- [ ] Tests against a small server on this computer, with keys made by `ssh-keygen`; they fail
- [ ] Implement; tests pass

### Task 2: The app
**Files:** new `crates/app/src/updates.rs`; `menu.rs`, `workspace.rs`, `settings.rs`, `settings_page.rs`, `main.rs`; new `crates/app/tests/updates.rs`
- [ ] Tests: the entry appears, counts and restarts; asks when something is open; the switch; *Check now* in all outcomes; locked meanwhile
- [ ] Implement; tests pass; look at it

### Task 3: The `.msi`
**Files:** `packaging/windows/{plainshell.wxs,build.ps1}`; `installer.iss` goes away
- [ ] Build it; install, update from an older one with the app open, uninstall; the vault stays

### Task 4: The package for Arch
**Files:** `packaging/arch/{PKGBUILD,plainshell.desktop}`, `crates/app/src/main.rs` (the window's ID)
- [ ] Build it on GitHub; install, start, update and remove it in a container

### Task 5: Releases
**Files:** `.github/workflows/release.yml`, `packaging/{update.sh,README.md}`
- [ ] The key as a secret of the environment `release`; the draft has the files, `update.json` and its signature, checked against `key.pub`
- [ ] Guide, README, SECURITY and CHANGELOG; version 0.2.0; all checks; commit, tag
