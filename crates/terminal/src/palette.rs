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

const fn sixteen(hex: [u32; 16]) -> [Rgb; 16] {
    let mut colors = [rgb(0); 16];
    let mut i = 0;
    while i < 16 {
        colors[i] = rgb(hex[i]);
        i += 1;
    }
    colors
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub selection: Rgb,
    pub found: Rgb,
    pub found_current: Rgb,
    /// The 16 basic colours.
    pub ansi: [Rgb; 16],
    /// The same for text on the plain background, where every one of them must be readable.
    pub text: [Rgb; 16],
}

impl Palette {
    pub const DARK: Self = Self {
        foreground: rgb(0xdfe3ea),
        background: rgb(0x101319),
        cursor: rgb(0xffb454),
        selection: rgb(0x34486a),
        found: rgb(0x5a4a1c),
        found_current: rgb(0x9a6a10),
        ansi: sixteen([
            0x1e222a, 0xe06c75, 0x7ed491, 0xe5c07b, 0x7fa9ff, 0xc678dd, 0x56b6c2, 0xabb2bf,
            0x6b7280, 0xff7b86, 0xa5e8b3, 0xffd68a, 0xa3c2ff, 0xe08cf5, 0x6fd3df, 0xffffff,
        ]),
        text: sixteen([
            0x68707e, 0xe06c75, 0x7ed491, 0xe5c07b, 0x7fa9ff, 0xc678dd, 0x56b6c2, 0xabb2bf,
            0x7f8896, 0xff7b86, 0xa5e8b3, 0xffd68a, 0xa3c2ff, 0xe08cf5, 0x6fd3df, 0xffffff,
        ]),
    };

    pub const LIGHT: Self = Self {
        foreground: rgb(0x24292f),
        background: rgb(0xffffff),
        cursor: rgb(0xc26a00),
        selection: rgb(0xbcd7ff),
        found: rgb(0xffefb8),
        found_current: rgb(0xffc94d),
        ansi: sixteen([
            0x24292f, 0xc62f37, 0x2f7d32, 0xb07900, 0x1f5fc4, 0x8a3fa8, 0x0e7490, 0xd0d4da,
            0x6b7280, 0xd9434d, 0x3c9140, 0xd19a00, 0x3b78e7, 0xa855c7, 0x1591b3, 0xffffff,
        ]),
        text: sixteen([
            0x24292f, 0xc62f37, 0x2f7d32, 0x8a5a00, 0x1f5fc4, 0x8a3fa8, 0x0e7490, 0x5b636e,
            0x6b7280, 0xcf303b, 0x2b7a2f, 0x946200, 0x2a66d9, 0x9a3fc0, 0x0b7795, 0x3d444d,
        ]),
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
        match index(color) {
            Ok(index) => changed[index].unwrap_or_else(|| self.at(index)),
            Err(rgb) => rgb,
        }
    }

    /// The same for text on the plain background.
    pub(crate) fn resolve_text(&self, color: Color, changed: &Colors) -> Rgb {
        match index(color) {
            Ok(index @ 0..=15) => changed[index].unwrap_or(self.text[index]),
            _ => self.resolve(color, changed),
        }
    }
}

fn index(color: Color) -> Result<usize, Rgb> {
    match color {
        Color::Spec(rgb) => Err(rgb),
        Color::Indexed(index) => Ok(index.into()),
        Color::Named(name) => Ok(name as usize),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How well two colours can be told apart, from 1 to 21. See WCAG 2.2.
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let light = |c: Rgb| {
            let part = |v: u8| {
                let v = f64::from(v) / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b) + 0.05
        };
        let (a, b) = (light(a), light(b));
        (a / b).max(b / a)
    }

    #[test]
    fn text_is_readable() {
        for p in [Palette::DARK, Palette::LIGHT] {
            for (i, color) in p.text.into_iter().enumerate() {
                // Programs use the blacks for what should stand back.
                let least = if i % 8 == 0 { 3. } else { 4.5 };
                let found = contrast(color, p.background);
                assert!(found >= least, "{i} on {:?}: {found:.2}", p.background);
            }
            for behind in [p.background, p.selection, p.found, p.found_current] {
                let found = contrast(p.foreground, behind);
                assert!(found >= 3., "text on {behind:?}: {found:.2}");
            }
            assert!(contrast(p.cursor, p.background) >= 3.);
        }
    }
}
