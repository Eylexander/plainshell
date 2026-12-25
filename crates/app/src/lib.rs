//! The Plainshell desktop interface.

use std::path::Path;

use gpui_kit::{App, Pixels, Size, px};

mod actions;
mod ask;
mod connection;
pub mod device;
mod files;
mod gate;
mod host_form;
mod hosts_page;
pub mod icons;
mod keys_page;
mod menu;
mod palette;
mod run;
pub mod session;
pub mod settings;
mod settings_page;
mod snippets;
mod tabs;
mod terminal;
mod theme;
mod ui;
mod workspace;

/// What the app is called. A working name.
pub const NAME: &str = env!("APP_NAME");

/// The smallest window the interface is designed for.
pub const MIN_WINDOW_SIZE: Size<Pixels> = Size {
    width: px(720.),
    height: px(514.),
};

/// Sets up what every window needs. Call this once, before opening one. `folder` is where the
/// settings are kept.
pub fn init(folder: &Path, cx: &mut App) {
    gpui_kit::init(cx);
    settings::Settings::load(folder, cx);
    theme::init(cx);
    actions::init(cx);
}
