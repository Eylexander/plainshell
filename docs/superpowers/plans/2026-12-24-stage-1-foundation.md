# Stage 1: Foundation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A repository that builds, tests and checks itself, with an app window that opens.

**Architecture:** A Cargo workspace with four crates. Only `crates/app` depends on GPUI. Library crates gain dependencies in the stage that first uses them.

**Tech Stack:** Rust 1.101.0, edition 2024, `gpui-kit` 1.1.0, `cargo-deny` 0.22.3, GitHub Actions

**Spec:** `docs/superpowers/specs/2026-12-24-termirust-design.md`

## Global Constraints

- License is `GPL-3.0-only`; no crate is published to crates.io.
- `gpui-kit` is pinned to exactly 1.1.0. `Cargo.lock` is committed.
- No `unsafe` code in our crates.
- Windows is the released platform. macOS and Linux must build and pass tests in CI.
- Text files use LF line endings, on Windows too.

## Review Focus

- Window at its smallest size: the empty state stays fully visible. Tested in Task 2.
- Window fails to open (no usable graphics driver): the app exits with an error instead of running invisibly. By inspection; cannot be triggered in a headless test.
- Contributor on Windows with `core.autocrlf=true`: no line-ending noise. Handled by `.gitattributes`.

### Task 1: Workspace and policies

**Files:** `Cargo.toml`, `rust-toolchain.toml`, `deny.toml`, `.gitignore`, `.gitattributes`, `LICENSE`, `README.md`, `SECURITY.md`, `crates/{vault,ssh,terminal}/{Cargo.toml,src/lib.rs}`

**Produces:** packages `termirust-vault`, `termirust-ssh`, `termirust-terminal`; shared `[workspace.package]`, `[workspace.lints]` and `[workspace.dependencies]`.

- [x] Write the files. Library crates contain only a crate-level description of their responsibility.
- [x] `cargo deny check` passes, with every accepted exception carrying a reason.

### Task 2: App window

**Files:** `crates/app/{Cargo.toml,src/lib.rs,src/workspace.rs,src/main.rs}`, test `crates/app/tests/workspace.rs`

**Produces:** `termirust::workspace::Workspace` (implements `Render`), `Workspace::new() -> Self`, `termirust::MIN_WINDOW_SIZE: Size<Pixels>` (720 x 480), binary `termirust`.

- [x] Write the failing test `shows_empty_state_at_minimum_size`: at 720 x 480, `find("hosts-empty")` is visible, its label is `No hosts yet`, and its bounds lie inside the window.
- [x] Run `cargo test -p termirust`; it fails because `hosts-empty` does not exist.
- [x] Implement the sidebar and the empty state; the test passes.
- [x] Run the app: the window opens titled "TermiRust", and closing it ends the process.

### Task 3: Continuous integration

**Files:** `.github/workflows/ci.yml`

- [x] Jobs: format; lint and test on Windows, macOS and Linux; `cargo-deny` on every change and weekly. Read-only token; actions pinned to commit hashes.
- [x] `actionlint` reports no problems. A real run needs the repository on GitHub.
- [x] `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked` and `cargo deny check` all pass locally.
