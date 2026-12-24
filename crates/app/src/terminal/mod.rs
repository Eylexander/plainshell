//! One connection and the terminal it runs in.

mod ask;
mod find;
mod grid;
mod lines;
mod mouse;
mod view;

pub use view::{TerminalEvent, TerminalView};
