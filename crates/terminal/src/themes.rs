//! Well-known themes for terminals, with the colours that their authors published.

use std::sync::LazyLock;

use alacritty_terminal::vte::ansi::Rgb;

use crate::{
    Palette,
    palette::{contrast, rgb, sixteen},
};

#[derive(Debug)]
pub struct Theme {
    /// What the settings remember. It never changes.
    pub id: &'static str,
    pub name: &'static str,
    pub palette: Palette,
}

impl Theme {
    /// All of them, the dark ones first.
    pub fn all() -> &'static [Self] {
        static ALL: LazyLock<Vec<Theme>> = LazyLock::new(all);
        &ALL
    }

    pub fn find(id: &str) -> Option<&'static Self> {
        Self::all().iter().find(|theme| theme.id == id)
    }
}

/// What an author published. Everything else follows from it.
struct Published {
    background: u32,
    foreground: u32,
    cursor: u32,
    selection: u32,
    ansi: [u32; 16],
}

impl Published {
    fn palette(self) -> Palette {
        let background = rgb(self.background);
        let foreground = rgb(self.foreground);
        let ansi = sixteen(self.ansi);
        let mut text = ansi;
        for (i, color) in text.iter_mut().enumerate() {
            // Programs use the blacks for what should stand back.
            let least = if i % 8 == 0 { 3. } else { 4.5 };
            *color = readable(*color, background, least);
        }
        // As much yellow as the text on it allows.
        let yellow = |part| mix(background, ansi[3], part);
        let part = (0..=60)
            .rev()
            .map(|part| f64::from(part) / 100.)
            .find(|part| contrast(foreground, yellow(*part)) >= 3.)
            .unwrap_or(0.);
        Palette {
            foreground,
            background,
            cursor: readable(rgb(self.cursor), background, 3.),
            selection: rgb(self.selection),
            found: yellow(part / 2.),
            found_current: yellow(part),
            ansi,
            text,
        }
    }
}

/// The nearest colour to this one that can be read on the background.
fn readable(color: Rgb, background: Rgb, least: f64) -> Rgb {
    let (white, black) = (rgb(0xffffff), rgb(0));
    let away = if contrast(white, background) > contrast(black, background) {
        white
    } else {
        black
    };
    (0..=100)
        .map(|part| mix(color, away, f64::from(part) / 100.))
        .find(|color| contrast(*color, background) >= least)
        .unwrap_or(away)
}

fn mix(from: Rgb, to: Rgb, part: f64) -> Rgb {
    let of = |from: u8, to: u8| {
        let (from, to) = (f64::from(from), f64::from(to));
        (from + (to - from) * part).round() as u8
    };
    Rgb {
        r: of(from.r, to.r),
        g: of(from.g, to.g),
        b: of(from.b, to.b),
    }
}

fn all() -> Vec<Theme> {
    let theme = |id, name, published: Published| Theme {
        id,
        name,
        palette: published.palette(),
    };
    vec![
        Theme {
            id: "plainshell_dark",
            name: "Plainshell Dark",
            palette: Palette::DARK,
        },
        theme(
            "dracula",
            "Dracula",
            Published {
                background: 0x282a36,
                foreground: 0xf8f8f2,
                cursor: 0xf8f8f2,
                selection: 0x44475a,
                ansi: [
                    0x000000, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xbbbbbb,
                    0x555555, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xcaa9fa, 0xff79c6, 0x8be9fd, 0xffffff,
                ],
            },
        ),
        theme(
            "nord",
            "Nord",
            Published {
                background: 0x2e3440,
                foreground: 0xd8dee9,
                cursor: 0xd8dee9,
                selection: 0x4c566a,
                ansi: [
                    0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
                    0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
                ],
            },
        ),
        theme(
            "one_dark",
            "One Dark",
            Published {
                background: 0x282c34,
                foreground: 0xabb2bf,
                cursor: 0x528bff,
                selection: 0x3e4451,
                ansi: [
                    0x1e2127, 0xe06c75, 0x98c379, 0xd19a66, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf,
                    0x5c6370, 0xe06c75, 0x98c379, 0xd19a66, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff,
                ],
            },
        ),
        theme(
            "monokai",
            "Monokai",
            Published {
                background: 0x272822,
                foreground: 0xf8f8f2,
                cursor: 0xf8f8f0,
                selection: 0x49483e,
                ansi: [
                    0x272822, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf8f8f2,
                    0x75715e, 0xf92672, 0xa6e22e, 0xf4bf75, 0x66d9ef, 0xae81ff, 0xa1efe4, 0xf9f8f5,
                ],
            },
        ),
        theme(
            "gruvbox_dark",
            "Gruvbox Dark",
            Published {
                background: 0x282828,
                foreground: 0xebdbb2,
                cursor: 0xebdbb2,
                selection: 0x504945,
                ansi: [
                    0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
                    0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
                ],
            },
        ),
        theme(
            "solarized_dark",
            "Solarized Dark",
            Published {
                background: 0x002b36,
                foreground: 0x839496,
                cursor: 0x93a1a1,
                selection: 0x0a4554,
                ansi: [
                    0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
                    0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
                ],
            },
        ),
        theme(
            "tokyo_night",
            "Tokyo Night",
            Published {
                background: 0x1a1b26,
                foreground: 0xa9b1d6,
                cursor: 0xc0caf5,
                selection: 0x283457,
                ansi: [
                    0x32344a, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xad8ee6, 0x449dab, 0x787c99,
                    0x444b6a, 0xff7a93, 0xb9f27c, 0xff9e64, 0x7da6ff, 0xbb9af7, 0x0db9d7, 0xacb0d0,
                ],
            },
        ),
        theme(
            "catppuccin_mocha",
            "Catppuccin Mocha",
            Published {
                background: 0x1e1e2e,
                foreground: 0xcdd6f4,
                cursor: 0xf5e0dc,
                selection: 0x45475a,
                ansi: [
                    0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de,
                    0x585b70, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8,
                ],
            },
        ),
        theme(
            "rose_pine",
            "Rosé Pine",
            Published {
                background: 0x191724,
                foreground: 0xe0def4,
                cursor: 0xe0def4,
                selection: 0x403d52,
                ansi: [
                    0x26233a, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4,
                    0x6e6a86, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4,
                ],
            },
        ),
        theme(
            "kanagawa",
            "Kanagawa",
            Published {
                background: 0x1f1f28,
                foreground: 0xdcd7ba,
                cursor: 0xc8c093,
                selection: 0x2d4f67,
                ansi: [
                    0x090618, 0xc34043, 0x76946a, 0xc0a36e, 0x7e9cd8, 0x957fb8, 0x6a9589, 0xc8c093,
                    0x727169, 0xe82424, 0x98bb6c, 0xe6c384, 0x7fb4ca, 0x938aa9, 0x7aa89f, 0xdcd7ba,
                ],
            },
        ),
        Theme {
            id: "plainshell_light",
            name: "Plainshell Light",
            palette: Palette::LIGHT,
        },
        theme(
            "one_light",
            "One Light",
            Published {
                background: 0xfafafa,
                foreground: 0x383a42,
                cursor: 0x526fff,
                selection: 0xd3d8e8,
                ansi: [
                    0x383a42, 0xe45649, 0x50a14f, 0xc18401, 0x4078f2, 0xa626a4, 0x0184bc, 0xa0a1a7,
                    0x696c77, 0xe45649, 0x50a14f, 0xc18401, 0x4078f2, 0xa626a4, 0x0184bc, 0xffffff,
                ],
            },
        ),
        theme(
            "gruvbox_light",
            "Gruvbox Light",
            Published {
                background: 0xfbf1c7,
                foreground: 0x3c3836,
                cursor: 0x3c3836,
                selection: 0xd5c4a1,
                ansi: [
                    0xfbf1c7, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0x7c6f64,
                    0x928374, 0x9d0006, 0x79740e, 0xb57614, 0x076678, 0x8f3f71, 0x427b58, 0x3c3836,
                ],
            },
        ),
        theme(
            "solarized_light",
            "Solarized Light",
            Published {
                background: 0xfdf6e3,
                foreground: 0x586e75,
                cursor: 0x586e75,
                selection: 0xddd6c1,
                ansi: [
                    0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
                    0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
                ],
            },
        ),
        theme(
            "catppuccin_latte",
            "Catppuccin Latte",
            Published {
                background: 0xeff1f5,
                foreground: 0x4c4f69,
                cursor: 0xdc8a78,
                selection: 0xbcc0cc,
                ansi: [
                    0x5c5f77, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xacb0be,
                    0x6c6f85, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xbcc0cc,
                ],
            },
        ),
        theme(
            "rose_pine_dawn",
            "Rosé Pine Dawn",
            Published {
                background: 0xfaf4ed,
                foreground: 0x575279,
                cursor: 0x575279,
                selection: 0xdfdad9,
                ansi: [
                    0xf2e9e1, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e, 0x575279,
                    0x9893a5, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e, 0x575279,
                ],
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn text_is_readable() {
        let mut poor = vec![];
        for theme in Theme::all() {
            let p = &theme.palette;
            let mut check = |what: &str, front, behind, least| {
                let found = contrast(front, behind);
                if found < least {
                    poor.push(format!("{}, {what}: {found:.2} of {least}", theme.name));
                }
            };
            for (i, color) in p.text.into_iter().enumerate() {
                let least = if i % 8 == 0 { 3. } else { 4.5 };
                check(&format!("colour {i}"), color, p.background, least);
            }
            check("text", p.foreground, p.background, 4.5);
            check("text on a selection", p.foreground, p.selection, 3.);
            check("text on a match", p.foreground, p.found, 3.);
            check("text on this match", p.foreground, p.found_current, 3.);
            check("cursor", p.cursor, p.background, 3.);
        }
        assert!(poor.is_empty(), "{poor:#?}");
    }

    #[test]
    fn what_is_marked_stands_out() {
        let mut poor = vec![];
        for theme in Theme::all() {
            let p = &theme.palette;
            for (what, a, b) in [
                ("selection", p.selection, p.background),
                ("match", p.found, p.background),
                ("this match", p.found_current, p.found),
            ] {
                let found = contrast(a, b);
                if found < 1.12 {
                    poor.push(format!("{}, {what}: {found:.2}", theme.name));
                }
            }
        }
        assert!(poor.is_empty(), "{poor:#?}");
    }

    #[test]
    fn each_has_a_name_of_its_own() {
        let all = Theme::all();
        let ids: HashSet<_> = all.iter().map(|theme| theme.id).collect();
        let names: HashSet<_> = all.iter().map(|theme| theme.name).collect();
        assert_eq!((ids.len(), names.len()), (all.len(), all.len()));
        for theme in all {
            assert_eq!(Theme::find(theme.id).unwrap().name, theme.name);
        }
        assert!(Theme::find("sepia").is_none());
    }

    #[test]
    fn colours_change_only_as_far_as_needed() {
        let nord = Theme::find("nord").unwrap().palette;
        // Easy to read as it is.
        assert_eq!((nord.ansi[2], nord.text[2]), (rgb(0xa3be8c), rgb(0xa3be8c)));
        // Too dark, so text gets a lighter one. As a background it stays.
        assert_eq!(nord.ansi[1], rgb(0xbf616a));
        assert!((4.5..4.7).contains(&contrast(nord.text[1], nord.background)));
    }
}
