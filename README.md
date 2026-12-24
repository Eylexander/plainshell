# TermiRust

A simple, polished SSH client for the desktop, written in Rust.

> **Early development.** There is no usable release yet. Today you can
> save hosts and import private keys in an encrypted vault, but not connect to a server.
> "TermiRust" is a working name and may change before the first release.

## Planned for version one

- Saved hosts with groups, tags and search
- SSH terminal with tabs and split panes
- Local vault that encrypts everything you save
- Two-pane SFTP file browser
- Snippets you can run on one host or several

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
