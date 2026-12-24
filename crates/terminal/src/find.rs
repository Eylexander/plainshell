use alacritty_terminal::{
    grid::Dimensions,
    index::{Boundary, Column, Direction, Line, Point, Side},
    term::search::{Match, RegexIter, RegexSearch},
};

use crate::engine::Engine;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Stay on the current match if it still fits, or take the nearest one above.
    Nearest,
    Up,
    Down,
}

pub(crate) struct Find {
    pub query: String,
    pub current: Option<Match>,
    pattern: RegexSearch,
}

impl Find {
    pub fn new(query: &str, nearby: Option<Match>) -> Option<Self> {
        if query.is_empty() {
            return None;
        }
        // Only punctuation can have a special meaning, and all of it may be escaped.
        let pattern: String = query
            .chars()
            .flat_map(|c| {
                c.is_ascii_punctuation()
                    .then_some('\\')
                    .into_iter()
                    .chain([c])
            })
            .collect();
        Some(Self {
            query: query.into(),
            current: nearby,
            // Without this, capital letters in the query would make case matter.
            pattern: RegexSearch::new(&format!("(?i){pattern}")).ok()?,
        })
    }

    pub fn go(&mut self, engine: &mut Engine, step: Step) -> bool {
        let bottom = Point::new(
            Line(engine.screen_lines() as i32 - 1 - engine.grid().display_offset() as i32),
            engine.last_column(),
        );
        // Output may have pushed the current match out of the history.
        let current = self
            .current
            .take()
            .filter(|m| m.start().line >= engine.topmost_line());
        let (origin, direction) = match (step, &current) {
            (Step::Nearest, Some(m)) => (*m.start(), Direction::Left),
            (Step::Up, Some(m)) => (m.start().sub(engine, Boundary::None, 1), Direction::Left),
            (Step::Down, Some(m)) => (m.end().add(engine, Boundary::None, 1), Direction::Right),
            (_, None) => (bottom, Direction::Left),
        };
        let origin = origin.grid_clamp(engine, Boundary::Grid);
        self.current = engine.search_next(&mut self.pattern, origin, direction, Side::Left, None);
        if let Some(found) = &self.current {
            engine.scroll_to_point(*found.start());
        }
        self.current.is_some()
    }

    pub fn visible(&mut self, engine: &Engine) -> Vec<Match> {
        let top = Line(-(engine.grid().display_offset() as i32));
        let bottom = top + engine.screen_lines() - 1;
        // Wrapped lines can hold a match that starts above the screen.
        let start = engine.line_search_left(Point::new(top, Column(0)));
        let end = Point::new(bottom, engine.last_column());
        RegexIter::new(start, end, Direction::Right, engine, &mut self.pattern)
            .filter(|m| m.end().line >= top)
            .collect()
    }
}
