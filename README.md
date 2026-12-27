# Plainshell

A simple, polished SSH client for Windows and Arch Linux: a terminal, a file browser and saved commands for all your servers. Free, open source, and no account needed.

![Servers as cards, in groups](docs/images/hosts-dark.png)

**[Download it](https://github.com/Eylexander/plainshell/releases/latest)** for Windows (`.msi`), or for EndeavourOS and other systems based on Arch Linux (`.pkg.tar.zst`). The [user guide](docs/guide.md#install) shows how to install it.

## What it does

- **Keeps your servers together**, with groups, tags and search
- **Syncs between your computers**, if you want it to, through [a server you run yourself](docs/server.md) that cannot read anything
- **Encrypts everything you save**, from passwords to server names, with one master password
- **Terminals in tabs and split panes**, for several servers side by side, with find, links, mouse support, light and dark themes, well-known color themes such as Dracula and Nord, and connections that come back by themselves
- **Imports servers** from `~/.ssh/config` and from CSV files
- **Copies files and folders** between your computer and the server, with progress and retry
- **Runs saved commands**, on one server or on many, with a separate result for each
- **Checks each server's identity**, and blocks the connection if it changes
- **Updates itself**, and accepts only updates signed by this project
- **Works from the keyboard**: a command palette reaches every server, command and action

You can sign in with a password, a private key, or a one-time code. The app contacts only the servers you connect to, your sync server if you use one, and, once a day, GitHub to look for a newer version. You can turn that off. It sends no statistics.

## Get started

The [user guide](docs/guide.md) covers installing, connecting to a first server, copying files, shortcuts, backups and common problems. To use the app on several computers, see [how to run a sync server](docs/server.md).

## What it cannot do yet

- SSH agents, jump hosts and port forwarding. These come next.
- macOS, and packages for other kinds of Linux. The code is meant for them too, and you can build it yourself.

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

The first build takes several minutes. `cargo run -p plainshell-server` starts the sync server instead, which keeps its data in the folder `data`.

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
