//! The TermiRust desktop interface.

use gpui_kit::{App, Pixels, Size, px};

mod actions;
mod ask;
mod connection;
pub mod device;
mod gate;
mod host_form;
mod keys_page;
pub mod session;
mod sidebar;
mod terminal;
mod ui;
mod workspace;

/// The smallest window the interface is designed for.
pub const MIN_WINDOW_SIZE: Size<Pixels> = Size {
    width: px(720.),
    height: px(480.),
};

/// Sets up what every window needs. Call this once, before opening one.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    actions::init(cx);
}
