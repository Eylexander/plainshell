use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color, NamedColor, Rgb},
};

const fn rgb(hex: u32) -> Rgb {
    Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub selection: Rgb,
    pub found: Rgb,
    pub found_current: Rgb,
    pub ansi: [Rgb; 16],
}

impl Palette {
    pub const DARK: Self = Self {
        foreground: rgb(0xd7dae0),
        background: rgb(0x16181d),
        cursor: rgb(0x61afef),
        selection: rgb(0x34486a),
        found: rgb(0x5a4a1c),
        found_current: rgb(0x9a6a10),
        ansi: [
            rgb(0x1e222a),
            rgb(0xe06c75),
            rgb(0x98c379),
            rgb(0xe5c07b),
            rgb(0x61afef),
            rgb(0xc678dd),
            rgb(0x56b6c2),
            rgb(0xabb2bf),
            rgb(0x6b7280),
            rgb(0xff7b86),
            rgb(0xb5e890),
            rgb(0xffd68a),
            rgb(0x7cc4ff),
            rgb(0xe08cf5),
            rgb(0x6fd3df),
            rgb(0xffffff),
        ],
    };

    /// The colour at an index of the standard 256, or one of the named ones after them.
    pub(crate) fn at(&self, index: usize) -> Rgb {
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                let level = |n: usize| if n == 0 { 0 } else { 55 + n as u8 * 40 };
                let i = index - 16;
                Rgb {
                    r: level(i / 36),
                    g: level(i / 6 % 6),
                    b: level(i % 6),
                }
            }
            232..=255 => {
                let v = 8 + (index as u8 - 232) * 10;
                Rgb { r: v, g: v, b: v }
            }
            _ if index == NamedColor::Background as usize => self.background,
            _ if index == NamedColor::Cursor as usize => self.cursor,
            _ => self.foreground,
        }
    }

    /// `changed` holds the colours the server has replaced.
    pub(crate) fn resolve(&self, color: Color, changed: &Colors) -> Rgb {
        let index = match color {
            Color::Spec(rgb) => return rgb,
            Color::Indexed(index) => index as usize,
            Color::Named(name) => name as usize,
        };
        changed[index].unwrap_or_else(|| self.at(index))
    }
}
