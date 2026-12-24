//! The shapes of line and block characters.
//!
//! Programs build frames, dividers and bars out of these, so they must meet their neighbours
//! exactly. Fonts smooth their edges, which leaves gaps and coloured fringes; these shapes are
//! whole device pixels instead.

/// A filled rectangle, in device pixels from the top left of the cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Bars(Vec<Bar>),
    /// A rounded corner that joins the middle of two sides.
    Corner {
        right: bool,
        down: bool,
    },
    /// The whole cell, this opaque.
    Shade(f32),
}

/// A cell's size and the thickness of a light line, in device pixels.
#[derive(Clone, Copy, Debug)]
pub struct CellSize {
    pub width: i32,
    pub height: i32,
    pub line: i32,
}

impl CellSize {
    /// The left and top edges of a light line through the middle.
    pub fn middle(self) -> (i32, i32) {
        ((self.width - self.line) / 2, (self.height - self.line) / 2)
    }
}

const LIGHT: u8 = b'1';
const HEAVY: u8 = b'2';
const DOUBLE: u8 = b'3';

/// The lines that leave the middle of U+2500 to U+257F, as left, right, up, down: none, light,
/// heavy or double. Dashed and diagonal lines are blank, and stay with the font.
#[rustfmt::skip]
const ARMS: [&[u8; 4]; 128] = [
    b"1100", b"2200", b"0011", b"0022", b"    ", b"    ", b"    ", b"    ", // ─
    b"    ", b"    ", b"    ", b"    ", b"0101", b"0201", b"0102", b"0202", // ┈
    b"1001", b"2001", b"1002", b"2002", b"0110", b"0210", b"0120", b"0220", // ┐
    b"1010", b"2010", b"1020", b"2020", b"0111", b"0211", b"0121", b"0112", // ┘
    b"0122", b"0221", b"0212", b"0222", b"1011", b"2011", b"1021", b"1012", // ┠
    b"1022", b"2021", b"2012", b"2022", b"1101", b"2101", b"1201", b"2201", // ┨
    b"1102", b"2102", b"1202", b"2202", b"1110", b"2110", b"1210", b"2210", // ┰
    b"1120", b"2120", b"1220", b"2220", b"1111", b"2111", b"1211", b"2211", // ┸
    b"1121", b"1112", b"1122", b"2121", b"1221", b"2112", b"1212", b"2221", // ╀
    b"2212", b"2122", b"1222", b"2222", b"    ", b"    ", b"    ", b"    ", // ╈
    b"3300", b"0033", b"0301", b"0103", b"0303", b"3001", b"1003", b"3003", // ═
    b"0310", b"0130", b"0330", b"3010", b"1030", b"3030", b"0311", b"0133", // ╘
    b"0333", b"3011", b"1033", b"3033", b"3301", b"1103", b"3303", b"3310", // ╠
    b"1130", b"3330", b"3311", b"1133", b"3333", b"    ", b"    ", b"    ", // ╨
    b"    ", b"    ", b"    ", b"    ", b"1000", b"0010", b"0100", b"0001", // ╰
    b"2000", b"0020", b"0200", b"0002", b"1200", b"0012", b"2100", b"0021", // ╸
];

/// How to draw a character, or `None` if the font should.
pub fn shape(c: char, cell: CellSize) -> Option<Shape> {
    let corner = |right, down| Some(Shape::Corner { right, down });
    match c {
        '╭' => corner(true, true),
        '╮' => corner(false, true),
        '╯' => corner(false, false),
        '╰' => corner(true, false),
        '\u{2500}'..='\u{257f}' => {
            let arms = ARMS[c as usize - 0x2500];
            (arms != b"    ").then(|| Shape::Bars(lines(arms, cell)))
        }
        '░' => Some(Shape::Shade(0.25)),
        '▒' => Some(Shape::Shade(0.5)),
        '▓' => Some(Shape::Shade(0.75)),
        '\u{2580}'..='\u{259f}' => Some(Shape::Bars(blocks(c, cell))),
        _ => None,
    }
}

fn lines(arms: &[u8; 4], cell: CellSize) -> Vec<Bar> {
    let line = cell.line;
    let (x, y) = cell.middle();
    let mut bars = Vec::new();
    for (i, &weight) in arms.iter().enumerate() {
        let horizontal = i < 2;
        // Right and down run from the middle to the far edge, left and up from the near edge.
        let forward = i % 2 == 1;
        let (across, middle, edge, before, after) = if horizontal {
            (y, x, cell.width, arms[2], arms[3])
        } else {
            (x, y, cell.height, arms[0], arms[1])
        };
        let through = arms[i ^ 1] != b'0';

        // Each stroke's sides, and whether it stops at the near or the far line of a double line
        // that it meets, or in the middle.
        let near = (line, 0);
        let centre = if before == HEAVY || after == HEAVY {
            (0, line * 2)
        } else {
            (0, line)
        };
        let far = (-line, line * 2);
        let single = match (before == DOUBLE, after == DOUBLE) {
            (true, true) if !through => near,
            (true, true) | (false, false) => centre,
            _ => far,
        };
        let beside = |this, other| match (this == DOUBLE, other == DOUBLE) {
            (true, _) => near,
            (false, true) => far,
            (false, false) => centre,
        };
        let strokes: &[_] = match weight {
            LIGHT => &[(0, line, single)],
            HEAVY => &[(0, line * 2, single)],
            DOUBLE => &[
                (-line, 0, beside(before, after)),
                (line, line * 2, beside(after, before)),
            ],
            _ => &[],
        };
        for &(low, high, (start, end)) in strokes {
            let (low, high) = (across + low, across + high);
            let (start, end) = if forward {
                (middle + start, edge)
            } else {
                (0, middle + end)
            };
            bars.push(if horizontal {
                Bar {
                    left: start,
                    top: low,
                    right: end,
                    bottom: high,
                }
            } else {
                Bar {
                    left: low,
                    top: start,
                    right: high,
                    bottom: end,
                }
            });
        }
    }
    bars
}

fn blocks(c: char, cell: CellSize) -> Vec<Bar> {
    let CellSize { width, height, .. } = cell;
    let part = |of: i32, eighths: i32| (of * eighths + 4) / 8;
    let bar = |left, top, right, bottom| Bar {
        left,
        top,
        right,
        bottom,
    };
    let (x, y) = (part(width, 4), part(height, 4));
    let upper_left = bar(0, 0, x, y);
    let upper_right = bar(x, 0, width, y);
    let lower_left = bar(0, y, x, height);
    let lower_right = bar(x, y, width, height);
    match c {
        '▀' => vec![bar(0, 0, width, y)],
        '▁'..='█' => {
            let eighths = c as i32 - 0x2580;
            vec![bar(0, height - part(height, eighths), width, height)]
        }
        '▉'..='▏' => vec![bar(0, 0, part(width, 0x2590 - c as i32), height)],
        '▐' => vec![bar(x, 0, width, height)],
        '▔' => vec![bar(0, 0, width, part(height, 1))],
        '▕' => vec![bar(width - part(width, 1), 0, width, height)],
        '▖' => vec![lower_left],
        '▗' => vec![lower_right],
        '▘' => vec![upper_left],
        '▙' => vec![upper_left, lower_left, lower_right],
        '▚' => vec![upper_left, lower_right],
        '▛' => vec![upper_left, upper_right, lower_left],
        '▜' => vec![upper_left, upper_right, lower_right],
        '▝' => vec![upper_right],
        '▞' => vec![upper_right, lower_left],
        '▟' => vec![upper_right, lower_left, lower_right],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: CellSize = CellSize {
        width: 7,
        height: 7,
        line: 1,
    };

    fn bars(c: char, cell: CellSize) -> Vec<Bar> {
        match shape(c, cell) {
            Some(Shape::Bars(bars)) => bars,
            other => panic!("{c}: {other:?}"),
        }
    }

    fn filled(bars: &[Bar], x: i32, y: i32) -> bool {
        bars.iter()
            .any(|b| (b.left..b.right).contains(&x) && (b.top..b.bottom).contains(&y))
    }

    fn picture(c: char) -> String {
        let bars = &bars(c, SMALL);
        let row = |y| (0..7).map(move |x| if filled(bars, x, y) { '#' } else { '.' });
        (0..7)
            .map(|y| row(y).collect::<String>())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn lines_meet_in_the_middle() {
        for (c, expected) in [
            (
                '┼',
                "...#... ...#... ...#... ####### ...#... ...#... ...#...",
            ),
            (
                '┌',
                "....... ....... ....... ...#### ...#... ...#... ...#...",
            ),
            (
                '┛',
                "...##.. ...##.. ...##.. #####.. #####.. ....... .......",
            ),
            (
                '╔',
                "....... ....... ..##### ..#.... ..#.### ..#.#.. ..#.#..",
            ),
            (
                '╝',
                "..#.#.. ..#.#.. ###.#.. ....#.. #####.. ....... .......",
            ),
            (
                '╬',
                "..#.#.. ..#.#.. ###.### ....... ###.### ..#.#.. ..#.#..",
            ),
            (
                '╦',
                "....... ....... ####### ....... ###.### ..#.#.. ..#.#..",
            ),
            (
                '╟',
                "..#.#.. ..#.#.. ..#.#.. ..#.### ..#.#.. ..#.#.. ..#.#..",
            ),
            (
                '╫',
                "..#.#.. ..#.#.. ..#.#.. ####### ..#.#.. ..#.#.. ..#.#..",
            ),
            (
                '╒',
                "....... ....... ...#### ...#... ...#### ...#... ...#...",
            ),
            (
                '╓',
                "....... ....... ....... ..##### ..#.#.. ..#.#.. ..#.#..",
            ),
        ] {
            assert_eq!(picture(c), expected, "{c}");
        }
    }

    /// The pixels that a line of this weight takes on the edge of a cell.
    fn expected_edge(weight: u8, middle: i32, line: i32, at: i32) -> bool {
        let at = at - middle;
        match weight {
            LIGHT => (0..line).contains(&at),
            HEAVY => (0..line * 2).contains(&at),
            DOUBLE => (-line..0).contains(&at) || (line..line * 2).contains(&at),
            _ => false,
        }
    }

    #[test]
    fn every_line_reaches_its_neighbours() {
        for (width, height, line) in [
            (8, 16, 1),
            (7, 15, 1),
            (10, 20, 1),
            (12, 24, 2),
            (16, 32, 2),
        ] {
            let cell = CellSize {
                width,
                height,
                line,
            };
            let (x, y) = cell.middle();
            for (i, arms) in ARMS
                .iter()
                .enumerate()
                .filter(|(_, arms)| **arms != b"    ")
            {
                let c = char::from_u32(0x2500 + i as u32).unwrap();
                let bars = bars(c, cell);
                for at in 0..height {
                    let [left, right] = [0, width - 1].map(|edge| filled(&bars, edge, at));
                    assert_eq!(left, expected_edge(arms[0], y, line, at), "{c} left");
                    assert_eq!(right, expected_edge(arms[1], y, line, at), "{c} right");
                }
                for at in 0..width {
                    let [top, bottom] = [0, height - 1].map(|edge| filled(&bars, at, edge));
                    assert_eq!(top, expected_edge(arms[2], x, line, at), "{c} top");
                    assert_eq!(bottom, expected_edge(arms[3], x, line, at), "{c} bottom");
                }
            }
        }
    }

    #[test]
    fn blocks_fill_their_part() {
        let cell = CellSize {
            width: 8,
            height: 16,
            line: 1,
        };
        let bar = |left, top, right, bottom| {
            vec![Bar {
                left,
                top,
                right,
                bottom,
            }]
        };
        assert_eq!(bars('█', cell), bar(0, 0, 8, 16));
        assert_eq!(bars('▀', cell), bar(0, 0, 8, 8));
        assert_eq!(bars('▄', cell), bar(0, 8, 8, 16));
        assert_eq!(bars('▂', cell), bar(0, 12, 8, 16));
        assert_eq!(bars('▌', cell), bar(0, 0, 4, 16));
        assert_eq!(bars('▉', cell), bar(0, 0, 7, 16));
        assert_eq!(bars('▏', cell), bar(0, 0, 1, 16));
        assert_eq!(bars('▐', cell), bar(4, 0, 8, 16));
        for c in '\u{2580}'..='\u{259f}' {
            assert_ne!(shape(c, cell), Some(Shape::Bars(Vec::new())), "{c}");
        }
    }

    #[test]
    fn other_characters_stay_with_the_font() {
        for c in ['a', ' ', 'é', '┄', '╱', '■'] {
            assert_eq!(shape(c, SMALL), None, "{c}");
        }
    }
}
