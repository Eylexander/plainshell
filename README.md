# TermiRust

A simple, polished SSH client for the desktop, written in Rust.

> **Early development.** There is no release yet, but you can build it and use everything listed
> below. "TermiRust" is a working name and may change before the first release.

## What works today

- Saved hosts with groups, tags and search, in a vault that encrypts everything
- Signing in with a password, a private key, or the server's own prompts
- A check of each server's identity, which blocks the connection if it changes
- Terminal tabs and split panes, with history, find, copy and paste, and mouse support
- Reconnecting without losing the text on screen
- A file browser with this computer next to the server: upload, download, rename, delete and new
  folders, for whole folders too
- A list of transfers with progress, cancel and retry. An unfinished file never gets the real name
- Snippets: saved commands to insert or run in a terminal
- Running a snippet on several hosts at once, with the output and exit code of each. Nothing runs
  before you have seen the command and chosen the hosts
- A command palette that reaches every host, snippet and action from the keyboard

Deleting a file is permanent on both sides. It does not go to the recycle bin.

### Keyboard shortcuts

| | Windows and Linux | macOS |
|---|---|---|
| Command palette | Ctrl+Shift+P | Cmd+Shift+P |
| Connect to the first match | Enter in the search box | same |
| Copy, paste | Ctrl+Shift+C, Ctrl+Shift+V | Cmd+C, Cmd+V |
| Find | Ctrl+Shift+F | Cmd+F |
| Split right, down | Ctrl+Shift+E, Ctrl+Shift+O | Cmd+D, Cmd+Shift+D |
| Close a terminal | Ctrl+Shift+W | Cmd+W |
| Next, previous tab | Ctrl+Tab, Ctrl+Shift+Tab | same |
| Scroll a page | Shift+PageUp, Shift+PageDown | same |

If a program uses the mouse, hold Shift to select text.

In a list of files, on every system:

| | |
|---|---|
| Open a folder, or copy a file to the other side | Enter |
| Go to the folder above | Backspace |
| Rename, delete | F2, Delete |
| Refresh | F5 |

## Planned for version one

What works today, with settings, light and dark themes, a user guide and a Windows installer.

It works without an account and sends no telemetry. Windows comes first. macOS and
Linux builds will be published once they have been tested on real machines.

The full plan is in the [design document](docs/superpowers/specs/2026-12-24-termirust-design.md).

## Build from source

You need [Rust](https://rust-lang.org/tools/install/) (the right version is selected
automatically), [CMake](https://cmake.org/download/) on your `PATH`, and:

- **Windows 10 or later:** Visual Studio Build Tools 2022 or later with the
  "Desktop development with C++" workload
- **macOS 15 or later:** Xcode Command Line Tools
- **Linux:** the packages listed in [`ci.yml`](.github/workflows/ci.yml) and a working
  Vulkan driver

```sh
cargo run
```

The first build takes several minutes.

## Check your changes

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo deny check
```

The last command needs [cargo-deny](https://github.com/EmbarkStudios/cargo-deny).

## Security

To report a vulnerability, see [SECURITY.md](SECURITY.md).

## License

[GPL-3.0-only](LICENSE)
