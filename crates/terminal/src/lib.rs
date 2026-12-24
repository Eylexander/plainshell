//! Terminal state and input encoding, independent of any user interface.

mod engine;
mod find;
mod frame;
pub mod input;
mod palette;
mod plain;

pub use alacritty_terminal::{grid::Scroll, index::Side, term::TermMode as Mode, vte::ansi::Rgb};
pub use engine::{Cell, Feeder, Notice, SelectKind, Size, Terminal};
pub use find::Step;
pub use frame::{Cursor, CursorShape, Frame, Highlight, HighlightKind, Run, Style};
pub use palette::Palette;
pub use plain::PlainText;
