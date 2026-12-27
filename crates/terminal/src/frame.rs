use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Point},
    term::{TermMode, cell::Flags, point_to_viewport},
    vte::ansi::{self, Rgb},
};

use crate::{Palette, engine::Engine, find::Find, prompt};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

/// Neighbouring cells that look the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub row: u16,
    pub col: u16,
    pub cells: u16,
    pub text: String,
    pub foreground: Rgb,
    /// `None` where the terminal's own background shows.
    pub background: Option<Rgb>,
    pub style: Style,
    /// Set for a wide or combined character, which is always alone in its run.
    pub single: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Beam,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub row: u16,
    pub col: u16,
    pub cells: u16,
    pub shape: CursorShape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightKind {
    Selected,
    Found,
    FoundCurrent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Highlight {
    pub row: u16,
    pub col: u16,
    pub cells: u16,
    pub kind: HighlightKind,
}

/// Neighbouring cells in one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub row: u16,
    pub col: u16,
    pub cells: u16,
}

/// Everything needed to draw the screen once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub background: Rgb,
    pub runs: Vec<Run>,
    pub highlights: Vec<Highlight>,
    pub cursor: Option<Cursor>,
    /// How many lines the view is scrolled up, out of `history`.
    pub offset: usize,
    pub history: usize,
}

pub(crate) fn build(engine: &Engine, find: Option<&mut Find>, palette: &Palette) -> Frame {
    let content = engine.renderable_content();
    let offset = content.display_offset;
    let color = |color| palette.resolve(color, content.colors);
    let default_background = color(ansi::Color::Named(ansi::NamedColor::Background));

    let mut runs: Vec<Run> = Vec::new();
    for cell in content.display_iter {
        let flags = cell.flags;
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let Some(at) = point_to_viewport(offset, cell.point) else {
            continue;
        };
        let inverse = flags.contains(Flags::INVERSE);
        let plain = cell.bg == ansi::Color::Named(ansi::NamedColor::Background);
        let mut bg = color(cell.bg);
        let mut fg = if plain && !inverse {
            palette.resolve_text(cell.fg, content.colors)
        } else {
            color(cell.fg)
        };
        if flags.contains(Flags::DIM) {
            let mix = |a: u8, b: u8| ((u16::from(a) * 2 + u16::from(b)) / 3) as u8;
            fg = Rgb {
                r: mix(fg.r, bg.r),
                g: mix(fg.g, bg.g),
                b: mix(fg.b, bg.b),
            };
        }
        if inverse {
            std::mem::swap(&mut fg, &mut bg);
        }
        let wide = flags.contains(Flags::WIDE_CHAR);
        let marks = cell.zerowidth().unwrap_or_default();
        let shown = if flags.contains(Flags::HIDDEN) || cell.c.is_control() {
            ' '
        } else {
            cell.c
        };
        let run = Run {
            row: at.line as u16,
            col: at.column.0 as u16,
            cells: if wide { 2 } else { 1 },
            text: std::iter::once(shown)
                .chain(marks.iter().copied())
                .collect(),
            foreground: fg,
            background: (bg != default_background).then_some(bg),
            style: Style {
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                strikeout: flags.contains(Flags::STRIKEOUT),
            },
            single: wide || !marks.is_empty(),
        };
        match runs.last_mut() {
            Some(last)
                if !last.single
                    && !run.single
                    && last.row == run.row
                    && last.col + last.cells == run.col
                    && last.foreground == run.foreground
                    && last.background == run.background
                    && last.style == run.style =>
            {
                last.text.push(shown);
                last.cells += 1;
            }
            _ => runs.push(run),
        }
    }
    // Programs that use the whole screen have no prompt.
    if !engine.mode().contains(TermMode::ALT_SCREEN) {
        let plain = color(ansi::Color::Named(ansi::NamedColor::Foreground));
        runs = prompt::coloured(runs, plain, palette);
    }
    runs.retain(|r| {
        r.background.is_some()
            || r.style.underline
            || r.style.strikeout
            || r.text.contains(|c| c != ' ')
    });

    let mut highlights = Vec::new();
    if let Some(find) = find {
        for found in find.visible(engine) {
            let kind = if find.current.as_ref() == Some(&found) {
                HighlightKind::FoundCurrent
            } else {
                HighlightKind::Found
            };
            highlight(engine, *found.start(), *found.end(), kind, &mut highlights);
        }
    }
    if let Some(range) = content.selection {
        highlight(
            engine,
            range.start,
            range.end,
            HighlightKind::Selected,
            &mut highlights,
        );
    }

    let shape = match content.cursor.shape {
        ansi::CursorShape::Hidden => None,
        ansi::CursorShape::Beam => Some(CursorShape::Beam),
        ansi::CursorShape::Underline => Some(CursorShape::Underline),
        _ => Some(CursorShape::Block),
    };
    let at = content.cursor.point;
    let cursor = shape.and_then(|shape| {
        let seen = point_to_viewport(offset, at).filter(|p| p.line < engine.screen_lines())?;
        let wide = engine.grid()[at].flags.contains(Flags::WIDE_CHAR);
        Some(Cursor {
            row: seen.line as u16,
            col: seen.column.0 as u16,
            cells: if wide { 2 } else { 1 },
            shape,
        })
    });

    Frame {
        background: default_background,
        runs,
        highlights,
        cursor,
        offset,
        history: engine.history_size(),
    }
}

/// Adds one highlight per visible row between two points.
fn highlight(
    engine: &Engine,
    start: Point,
    end: Point,
    kind: HighlightKind,
    out: &mut Vec<Highlight>,
) {
    out.extend(areas(engine, start, end).map(|area| Highlight {
        row: area.row,
        col: area.col,
        cells: area.cells,
        kind,
    }));
}

/// What can be seen of the text between two points, row by row.
pub(crate) fn areas(engine: &Engine, start: Point, end: Point) -> impl Iterator<Item = Area> {
    let offset = engine.grid().display_offset() as i32;
    let edge = engine.last_column();
    (0..engine.screen_lines() as i32).filter_map(move |row| {
        let line = row - offset;
        if line < start.line.0 || line > end.line.0 {
            return None;
        }
        let first = if line == start.line.0 {
            start.column
        } else {
            Column(0)
        };
        let last = if line == end.line.0 { end.column } else { edge };
        (last >= first).then(|| Area {
            row: row as u16,
            col: first.0 as u16,
            cells: (last.0 - first.0 + 1) as u16,
        })
    })
}
