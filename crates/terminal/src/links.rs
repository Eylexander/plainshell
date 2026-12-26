//! Finds web addresses on the screen.

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Point},
    term::cell::{Cell, Flags},
};

use crate::{
    engine::Engine,
    frame::{self, Area},
};

/// How far an address is followed to either side.
const REACH: usize = 4096;

/// A web address and where it is on the screen. It always starts with `http://` or `https://`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub address: String,
    pub areas: Vec<Area>,
}

pub(crate) fn at(engine: &Engine, mut point: Point) -> Option<Link> {
    if engine.grid()[point].flags.contains(Flags::WIDE_CHAR_SPACER) {
        point = before(engine, point)?;
    }
    let (address, start, end) = marked(engine, point).or_else(|| written(engine, point))?;
    Some(Link {
        address,
        areas: frame::areas(engine, start, end).collect(),
    })
}

/// The address that a program gave to the text here.
fn marked(engine: &Engine, point: Point) -> Option<(String, Point, Point)> {
    let link = engine.grid()[point].hyperlink()?;
    let address: Vec<char> = link.uri().chars().collect();
    let whole = starts(&address) && address.iter().all(|&c| allowed(c) || "{}|\\^".contains(c));
    let same = |cell: &Cell| cell.hyperlink().as_ref() == Some(&link);
    let start = follow(engine, point, before, same).last();
    let end = follow(engine, point, after, same).last();
    whole.then(|| {
        (
            link.uri().to_owned(),
            start.unwrap_or(point),
            end.unwrap_or(point),
        )
    })
}

/// The address that can be read here.
fn written(engine: &Engine, point: Point) -> Option<(String, Point, Point)> {
    let readable = |cell: &Cell| {
        cell.flags.intersects(SPACER) || allowed(cell.c) && cell.zerowidth().is_none()
    };
    if !readable(&engine.grid()[point]) {
        return None;
    }
    let mut word: Vec<Point> = follow(engine, point, before, readable).collect();
    word.reverse();
    word.push(point);
    word.extend(follow(engine, point, after, readable));
    word.retain(|&p| !engine.grid()[p].flags.intersects(SPACER));

    let here = word.iter().position(|&p| p == point)?;
    let text: Vec<char> = word.iter().map(|&p| engine.grid()[p].c).collect();
    let mut from = 0;
    while from <= here {
        let start = from + (0..text.len() - from).find(|&i| starts(&text[from + i..]))?;
        let end = start + length(&text[start..]);
        if (start..end).contains(&here) {
            let address = text[start..end].iter().collect();
            return Some((address, word[start], word[end - 1]));
        }
        from = end;
    }
    None
}

const SPACER: Flags = Flags::WIDE_CHAR_SPACER.union(Flags::LEADING_WIDE_CHAR_SPACER);

/// The cells next to `point` in one direction, as long as they fit.
fn follow(
    engine: &Engine,
    point: Point,
    step: fn(&Engine, Point) -> Option<Point>,
    fits: impl Fn(&Cell) -> bool,
) -> impl Iterator<Item = Point> {
    std::iter::successors(step(engine, point), move |&p| step(engine, p))
        .take_while(move |&p| fits(&engine.grid()[p]))
        .take(REACH)
}

/// The cell before this one, also where a long line was wrapped.
fn before(engine: &Engine, mut point: Point) -> Option<Point> {
    if point.column > Column(0) {
        point.column -= 1;
        return Some(point);
    }
    if point.line <= engine.topmost_line() {
        return None;
    }
    let last = Point::new(point.line - 1, engine.last_column());
    is_wrapped(engine, last).then_some(last)
}

fn after(engine: &Engine, mut point: Point) -> Option<Point> {
    if point.column < engine.last_column() {
        point.column += 1;
        return Some(point);
    }
    (point.line < engine.bottommost_line() && is_wrapped(engine, point))
        .then(|| Point::new(point.line + 1, Column(0)))
}

fn is_wrapped(engine: &Engine, last: Point) -> bool {
    engine.grid()[last].flags.contains(Flags::WRAPLINE)
}

/// Whether this can stand in an address. Leaves out everything that could disguise one.
fn allowed(c: char) -> bool {
    c.is_alphanumeric() || "-._~:/?#[]@!$&'()*+,;=%".contains(c)
}

fn starts(text: &[char]) -> bool {
    ["http://", "https://"].iter().any(|scheme| {
        let len = scheme.len();
        text.len() > len
            && text
                .iter()
                .zip(scheme.chars())
                .all(|(a, b)| a.eq_ignore_ascii_case(&b))
            && (text[len].is_alphanumeric() || text[len] == '[')
    })
}

/// How much of the text belongs to the address that it starts with.
fn length(text: &[char]) -> usize {
    let mut open = Vec::new();
    let mut end = text.len();
    for (i, c) in text.iter().enumerate() {
        match c {
            '(' => open.push(')'),
            '[' => open.push(']'),
            ')' | ']' if open.pop() != Some(*c) => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    // These end a sentence far more often than an address.
    while ".,;:!?'*([".contains(text[end - 1]) {
        end -= 1;
    }
    end
}
