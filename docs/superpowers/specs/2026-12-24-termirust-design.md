# TermiRust: a simple, polished SSH client in Rust

> The final name is **Plainshell**, chosen on 2026-12-25. This document and the plans keep the working name.

## Context

You want your own version of Termius, written entirely in Rust and released publicly. The project folder is empty, so this is a new project.

Two open-source Rust apps already cover similar ground: Oryxis (Iced, AGPL-3.0) and OxideTerm (GPUI, GPL-3.0). OxideTerm in particular does a great deal. Yours stands apart by doing less, very well.

**Success for version one:** a new user on Windows can install it, save a server, connect, move a file and run a saved command without reading any documentation.

### What you decided
- Released to others under GPL-3.0
- Native all-Rust desktop app using GPUI + GPUI Kit
- Known for being simple and polished
- Version one: saved hosts, SSH terminal tabs, encrypted local vault, SFTP browser, snippets

### Calls I made (correct any of these)
- **Windows first.** CI also builds macOS and Linux, but we only publish those once someone has tested them on real machines.
- **Master password** protects the vault. "Remember on this device" is optional and uses the operating system's credential store.
- **Everything saved is encrypted**, including host names and snippets, in one file rather than a database.
- **"TermiRust" is a working name.** It is close to the Termius brand, so we choose the final name, icon and app ID before the first public release. No Termius artwork or text is copied.

### Not in version one
- **Next:** SSH agent, importing `~/.ssh/config`, port forwarding, jump hosts
- **Later:** Telnet, serial, local terminal, key generation, optional sync through storage the user controls
- **Not planned:** accounts, teams, billing, AI, telemetry, mobile

## What the user sees

```
+-----------+----------------------------------------------+
| Search    |  web-1  x |  db-1  x |  web-1 files  x |  + |
|-----------+----------------------------------------------|
| HOSTS     |                                              |
| v Work    |  admin@web-1:~$ htop                         |
|   web-1  *|                                              |
|   db-1   *|                                              |
| v Home    |                                              |
|   nas     |                                              |
|-----------|                                              |
| Snippets  |                                              |
| Keys      |                                              |
| Settings  |  connected   admin@web-1              120x34 |
+-----------+----------------------------------------------+
```

- **Hosts:** name, address, port, username, sign-in method, group, tags. Search as you type. Enter or double-click connects.
- **Command palette (Ctrl+Shift+P):** reaches every host, snippet and action from the keyboard. Shortcuts avoid the plain Ctrl+letter keys that terminal programs need, except for tabs since 2026-12-26: those have the keys of a browser, and a setting gives them back.
- **Terminal:** tabs and split panes, true colour, mouse support, scrollback, find, select and copy, safe multi-line paste. A dropped connection keeps its text on screen and offers Reconnect.
- **First connection:** shows the server's fingerprint and asks. **If the fingerprint later changes, the connection is blocked** and the old and new values are shown. Replacing it requires a deliberate step.
- **Files:** local on the left, remote on the right. Upload, download, rename, delete, new folder, and a transfer queue with progress, cancel and retry. Overwrites and deletes ask first.
- **Snippets:** insert or run in the current terminal, or run on several chosen hosts with separate output and exit status for each. Running on several hosts always shows the host list and command first.
- **Look:** light and dark themes, one accent colour, consistent spacing, useful empty states and plain-language errors.

## How it is built

A Cargo workspace. Only `app` knows about the interface, so everything else can be tested without a window.

| Crate | Responsibility | Main libraries |
|---|---|---|
| `crates/vault` | Data types, encryption, saving | `argon2` 0.6, `chacha20poly1305` 0.11, `zeroize`, `serde`, `keyring` 4.2 |
| `crates/ssh` | Connect, sign in, server identity, shell, SFTP, run commands | `russh` 0.67.1, `russh-sftp` 4.0.0, `tokio` |
| `crates/terminal` | Terminal state, key and mouse encoding, selection, search | `alacritty_terminal` 0.26 |
| `crates/app` | Windows, tabs, terminal drawing, settings | `gpui-kit` 1.1.0 (pins the matching GPUI 0.3.0) |

**Key design points**
- **Two async systems:** GPUI has its own scheduler and `russh` needs Tokio. Tokio runs on background threads and exchanges typed messages with the interface over *bounded* channels. Heavy output then slows the server rather than freezing the app or filling memory.
- **Terminal drawing:** a custom GPUI element reads `Term::renderable_content()`, draws backgrounds with `paint_quad` and text with `shape_line`, using a forced cell width. Redraws are grouped per frame. `gpui-terminal` is not used: it is still 0.1.0, a year old.
- **Terminal replies:** `alacritty_terminal` runs without its local shell support. Replies it generates must be sent back to the server. Servers may set the clipboard but never read it.
- **Layout:** GPUI Kit's `DockArea` provides tabs and splits, and its virtual table provides file lists.
- **Vault file:** a random data key encrypts the contents with XChaCha20-Poly1305. A key derived from the master password with Argon2id protects that data key, so changing the password is quick. The header is versioned and authenticated. Saves write a temporary file, flush it, then swap it in, keeping one backup. A lock prevents two copies of the app writing at once.
- **Secrets:** wiped from memory where the libraries allow, and never logged or shown in errors.
- **Sign-in methods:** password, private key with optional passphrase, and keyboard-interactive, which covers most two-factor prompts.
- **Uploads and downloads:** write to a temporary name and rename on success, so a failure never leaves a half-written file under the real name.

**Reusing code:** OxideTerm's GPL-3.0 code may be reused with credit after checking the individual file's license. Avoid Oryxis code, since AGPL would add extra obligations.

## Stages

Each stage ends with something you can run. After approval, I save this design to `docs/superpowers/specs/2026-12-24-termirust-design.md` and write a detailed, test-first plan for each stage as we reach it.

**0. Setup and risk check**
- Install Rust (`Rustlang.Rustup`, MSVC toolchain, 1.100 or later) and CMake (`Kitware.CMake`) with winget. Visual Studio Build Tools and the Windows SDK are already present.
- Build a throwaway window that draws a full terminal grid, fed by a real SSH session.
- **Continue only if** it builds with Build Tools 2026 (GPUI Kit documents 2022), stays smooth under heavy output, and types correctly on an **AZERTY keyboard, including AltGr characters** (`@ # { [ | \`) and accents. If it fails, we revisit Iced before writing real code.

**1. Foundation:** git repository, workspace, `LICENSE`, `README.md`, `SECURITY.md`, `rust-toolchain.toml`, committed `Cargo.lock`, and `.github/workflows/ci.yml` for formatting, lint, tests, builds on three systems, and `cargo-deny` for vulnerabilities and licenses.

**2. Vault and hosts:** create, unlock and lock the vault; add, edit, delete, group, tag and search hosts; import private keys.

**3. SSH terminal:** all three sign-in methods, server identity checks, terminal tabs, splits, find, copy and paste, reconnect. *First version usable day to day.*

**4. Files:** two-pane browser and transfer queue.

**5. Snippets:** library, insert and run, multi-host runs with results, command palette.

**6. Polish and release:** settings, themes, accessibility and keyboard pass, final name, Windows installer, checksums, user guide, tagged GitHub release. Code signing costs money, so that is your decision then; unsigned installers trigger a Windows warning.

## Main risks

| Risk | Response |
|---|---|
| GPUI Kit and GPUI are changing quickly | Exact versions pinned; upgrades done on their own; GPUI kept inside `crates/app` |
| `russh` had many security fixes in 2026 | `cargo-deny` on every change and on a schedule; prompt updates; any accepted advisory documented with its reason |
| Terminal compatibility is deep | Rely on Alacritty's engine and test real programs |
| Scope creep toward OxideTerm | New ideas go on the "Next" or "Later" list, not into version one |

## Verification

**Automated**
- **Vault:** save and reload, wrong password, altered or truncated file, interrupted save, password change, old format upgrade.
- **SSH:** an in-process `russh` test server covers each sign-in method, unknown and changed fingerprints, dropped connections, large output, file transfers and command exit codes. No Docker needed.
- **Terminal:** recorded output compared with the expected screen; tables of key and mouse encodings.
- **Interface:** GPUI Kit's headless window tests for the main flows.
- **Real OpenSSH:** a container test in CI. Locally it needs Docker Desktop running, which it currently is not.
- **Every change:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo deny check`.

**By hand, on Windows, before each stage is called done**
1. Connect to a real Linux server and use `vim`, `htop`, `tmux` and `less`, resizing the window throughout.
2. Type AltGr characters and accents; paste several lines.
3. Print a very large file and confirm the app stays responsive and Ctrl+C works.
4. Change the test server's identity and confirm the connection is blocked.
5. Transfer a large file, cancel it, retry it, and compare checksums.
6. Run a snippet on two hosts where one fails, and confirm each result is clear.
7. Search the vault file and logs for a known test password and host name; neither may appear.

## Stage 0 findings

Measured on 2026-12-24 with a throwaway window: Windows 11, 240 Hz screen, 205x49 terminal, SSH over loopback, 5 seconds of continuous coloured output per run. One run per setting; Ctrl+C times are single samples.

- **Build:** GPUI Kit 1.1.0 compiles with Visual Studio Build Tools 2026, Rust 1.101 and CMake 4.5.2. A first build takes about 6 minutes; later ones about 4 seconds.
- **Drawing is fast enough:** 240 frames/s when idle-redrawing and 234 during the flood. Drawing the grid takes about 3.5 ms.
- **Signal redraws per 16 KB parsed, not per SSH message.** `russh` merges waiting data into one message of up to the receive window (2 MB by default). Signalling once per message limited the screen to 11 frames/s.
- **Terminal connections use a 256 KB receive window.** The window size decides how much output is still queued when the user presses Ctrl+C:

| Window | Frames/s | Longest frame gap | Ctrl+C |
|---|---|---|---|
| 2 MB | 197 | 24.8 ms | 200 ms |
| 512 KB | 226 | 10.4 ms | 41 ms |
| **256 KB** | **234** | **10.1 ms** | **26 ms** |
| 128 KB | 227 | 11.1 ms | 10 ms |

- **The window size is set per connection.** File transfers want a large one, so a files tab has its own connection with a 4 MB window (stage 4).

Files, measured on 2026-12-24 in stage 4: release build on Windows 11, OpenSSH in a Docker container on the same computer, one 1 GB file, three runs each way.

- **Upload:** 260 to 263 MB/s. **Download:** 101 to 290 MB/s. Windows' own `sftp` reached 84 to 182 and 110 to 201 MB/s in two runs. The spread is large, so this only shows that the app is not the slow part.
- **Not measured:** a connection with long delays. There, a 4 MB window allows at most about 40 MB/s per download at a delay of 100 ms (window divided by delay).
- **AltGr:** key events with `prefer_character_input` must be left unhandled so they arrive as text.
