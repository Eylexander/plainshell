use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

use alacritty_terminal::{
    event::{Event, EventListener},
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    sync::FairMutex,
    term::{ClipboardType, Config, Term, TermMode, viewport_to_point},
    vte::ansi::Processor,
};

use crate::{Frame, Link, Palette, Step, find::Find, frame, links};

const HISTORY_LINES: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Size {
    /// The engine needs room for at least one wide character.
    fn usable(self) -> Self {
        Self {
            cols: self.cols.max(2),
            rows: self.rows.max(1),
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows.into()
    }
    fn screen_lines(&self) -> usize {
        self.rows.into()
    }
    fn columns(&self) -> usize {
        self.cols.into()
    }
}

/// A position on screen, counted from the top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub row: u16,
    pub col: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectKind {
    Text,
    Word,
    Line,
}

/// Leaves the alternate screen, then resets every mode and colour. The cursor is saved around the
/// resets that would move it.
const UNDO_MODES: &[u8] = b"\x1b[?1049l\x1b7\x1b[?6l\x1b[r\x1b8\x1b[0m\x1b(B\x0f\x1b>\x1b[4l\
    \x1b[?1;1000;1002;1003;1004;1005;1006;2004l\x1b[?7;25;1007h\x1b[0 q\
    \x1b]104\x07\x1b]110\x07\x1b]111\x07\x1b]112\x07";

/// Something the terminal wants done outside its own screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Bytes to send to the server.
    Reply(Vec<u8>),
    /// The program named the window, or took the name back.
    Title(Option<String>),
    /// Text the server put on the clipboard. It can never read the clipboard.
    Copy(String),
    Bell,
}

#[derive(Clone)]
pub(crate) struct Proxy {
    notify: Arc<dyn Fn(Notice) + Send + Sync>,
    palette: Arc<Mutex<Palette>>,
}

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        let notice = match event {
            Event::PtyWrite(text) => Notice::Reply(text.into_bytes()),
            // Programs ask for the background to choose a light or dark look.
            Event::ColorRequest(index, reply) => {
                Notice::Reply(reply(lock(&self.palette).at(index)).into_bytes())
            }
            Event::Title(title) => Notice::Title(Some(title)),
            Event::ResetTitle => Notice::Title(None),
            Event::ClipboardStore(ClipboardType::Clipboard, text) => Notice::Copy(text),
            Event::Bell => Notice::Bell,
            _ => return,
        };
        (self.notify)(notice);
    }
}

pub(crate) type Engine = Term<Proxy>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A handle on one terminal's screen. Clones show the same screen.
#[derive(Clone)]
pub struct Terminal {
    engine: Arc<FairMutex<Engine>>,
    find: Arc<Mutex<Option<Find>>>,
    palette: Arc<Mutex<Palette>>,
}

/// Turns a server's output into changes on the screen.
pub struct Feeder {
    engine: Arc<FairMutex<Engine>>,
    parser: Processor,
}

impl Terminal {
    /// `notify` runs while the screen is locked, so it must not use the terminal.
    pub fn new(size: Size, notify: impl Fn(Notice) + Send + Sync + 'static) -> (Self, Feeder) {
        let config = Config {
            scrolling_history: HISTORY_LINES,
            ..Default::default()
        };
        let palette = Arc::new(Mutex::new(Palette::DARK));
        let proxy = Proxy {
            notify: Arc::new(notify),
            palette: palette.clone(),
        };
        let engine = Term::new(config, &size.usable(), proxy);
        let engine = Arc::new(FairMutex::new(engine));
        let feeder = Feeder {
            engine: engine.clone(),
            parser: Processor::new(),
        };
        let terminal = Self {
            engine,
            find: Default::default(),
            palette,
        };
        (terminal, feeder)
    }

    /// Continues this screen with another session. The text stays, but modes the last program
    /// left behind, such as mouse reporting, are undone. Drop the old feeder first.
    pub fn reopen(&self) -> Feeder {
        let mut feeder = Feeder {
            engine: self.engine.clone(),
            parser: Processor::new(),
        };
        feeder.feed(UNDO_MODES);
        // A new line, unless the last session has already started one.
        if self.engine.lock().grid().cursor.point.column > Column(0) {
            feeder.feed(b"\r\n");
        }
        feeder
    }

    pub fn resize(&self, size: Size) {
        self.engine.lock().resize(size.usable());
    }

    pub fn mode(&self) -> TermMode {
        *self.engine.lock().mode()
    }

    pub fn scroll(&self, scroll: Scroll) {
        self.engine.lock().scroll_display(scroll);
    }

    /// The colours to draw with, and to tell programs that ask.
    pub fn palette(&self) -> Palette {
        *lock(&self.palette)
    }

    pub fn set_palette(&self, palette: Palette) {
        *lock(&self.palette) = palette;
    }

    pub fn frame(&self) -> Frame {
        let palette = self.palette();
        let engine = self.engine.lock();
        frame::build(&engine, self.finder().as_mut(), &palette)
    }

    /// The text on screen, one line per row.
    pub fn text(&self) -> String {
        let engine = self.engine.lock();
        let first = -(engine.grid().display_offset() as i32);
        let start = Point::new(Line(first), Column(0));
        let end = Point::new(
            Line(first + engine.screen_lines() as i32 - 1),
            engine.last_column(),
        );
        engine.bounds_to_string(start, end)
    }

    pub fn select(&self, kind: SelectKind, cell: Cell, side: Side) {
        let kind = match kind {
            SelectKind::Text => SelectionType::Simple,
            SelectKind::Word => SelectionType::Semantic,
            SelectKind::Line => SelectionType::Lines,
        };
        let mut engine = self.engine.lock();
        let point = to_point(&engine, cell);
        engine.selection = Some(Selection::new(kind, point, side));
    }

    pub fn extend(&self, cell: Cell, side: Side) {
        let mut engine = self.engine.lock();
        let point = to_point(&engine, cell);
        if let Some(selection) = &mut engine.selection {
            selection.update(point, side);
        }
    }

    pub fn clear_selection(&self) {
        self.engine.lock().selection = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        let text = self.engine.lock().selection_to_string()?;
        (!text.is_empty()).then_some(text)
    }

    /// The web address that is shown in a cell, or that a program gave to the text there.
    pub fn link_at(&self, cell: Cell) -> Option<Link> {
        let engine = self.engine.lock();
        links::at(&engine, to_point(&engine, cell))
    }

    /// Finds text and scrolls to it. Capital letters in `query` make it match case.
    pub fn find(&self, query: &str, step: Step) -> bool {
        let mut engine = self.engine.lock();
        let mut find = self.finder();
        if find.as_ref().is_none_or(|f| f.query != query) {
            let nearby = find.as_ref().and_then(|f| f.current.clone());
            *find = Find::new(query, nearby);
        }
        find.as_mut().is_some_and(|f| f.go(&mut engine, step))
    }

    pub fn clear_find(&self) {
        *self.finder() = None;
    }

    fn finder(&self) -> MutexGuard<'_, Option<Find>> {
        lock(&self.find)
    }
}

fn to_point(engine: &Engine, cell: Cell) -> Point {
    let row = usize::from(cell.row).min(engine.screen_lines() - 1);
    let col = usize::from(cell.col).min(engine.columns() - 1);
    viewport_to_point(engine.grid().display_offset(), Point::new(row, Column(col)))
}

impl Feeder {
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut *self.engine.lock(), bytes);
    }

    /// Programs can hold back changes to show them all at once. Call [`flush`](Self::flush) at
    /// this time, in case the rest never comes.
    pub fn deadline(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    pub fn flush(&mut self) {
        self.parser.stop_sync(&mut *self.engine.lock());
    }
}
