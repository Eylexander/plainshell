# Plainshell

A simple, polished SSH client for Windows: a terminal, a file browser and saved commands for all your servers. Free, open source, and no account needed.

![A terminal next to the list of servers](docs/images/terminal-light.png)

> **Not released yet.** Version 0.1.0 is almost ready, and will appear on the [releases page](https://github.com/Eylexander/plainshell/releases). Until then, you can [build it from source](#build-from-source).

## What it does

- **Keeps your servers together**, with groups, tags and search
- **Encrypts everything you save**, from passwords to server names, with one master password
- **Terminals in tabs and split panes**, with find, mouse support and light and dark themes
- **Copies files and folders** between your computer and the server, with progress and retry
- **Runs saved commands**, on one server or on many, with a separate result for each
- **Checks each server's identity**, and blocks the connection if it changes
- **Works from the keyboard**: a command palette reaches every server, command and action

You can sign in with a password, a private key, or a one-time code. The app contacts only the servers you connect to, and it sends no statistics.

## Get started

The [user guide](docs/guide.md) covers installing, connecting to a first server, copying files, shortcuts, backups and common problems.

## What it cannot do yet

- SSH agents, jump hosts, port forwarding, and importing `~/.ssh/config`. These come next.
- macOS and Linux. The code is meant for them too, but nobody has tried the app there, so there are no downloads.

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

The [design document](docs/superpowers/specs/2026-12-24-termirust-design.md) explains how it is built, and [packaging](packaging/README.md) how a release is made.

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
