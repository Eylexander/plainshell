//! The TermiRust desktop interface.

use gpui_kit::{Pixels, Size, px};

pub mod device;
mod gate;
pub mod session;
mod ui;
mod workspace;

/// The smallest window the interface is designed for.
pub const MIN_WINDOW_SIZE: Size<Pixels> = Size {
    width: px(720.),
    height: px(480.),
};
