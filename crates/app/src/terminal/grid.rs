//! Draws a terminal's screen.

use gpui_kit::{
    App, BorderStyle, Bounds, ContentMask, Corners, CursorStyle, DispatchPhase, Edges, Element,
    ElementId, ElementInputHandler, Entity, FocusHandle, Font, FontStyle, FontWeight,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId,
    ModifiersChangedEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString,
    StrikethroughStyle, Style, TextAlign, TextRun, UnderlineStyle, Window, fill, font, outline,
    point, px, quad, relative, rgb, size, transparent_black,
};
use plainshell_terminal::{
    Cell, Cursor, CursorShape, Frame, HighlightKind, Link, Palette, Rgb, Run, Side, Size, Terminal,
};

use super::{
    TerminalView,
    lines::{self, CellSize, Shape},
};
use crate::settings::Settings;

pub const FONT: &str = if cfg!(target_os = "windows") {
    "Consolas"
} else if cfg!(target_os = "macos") {
    "Menlo"
} else {
    "DejaVu Sans Mono"
};
/// The natural height of these fonts, which programs expect their text and frames to have.
const LINE_HEIGHT: f32 = 1.17;

pub fn color(c: Rgb) -> Hsla {
    rgb(u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b)).into()
}

/// Where the cells are in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cells {
    pub bounds: Bounds<Pixels>,
    pub cell: gpui_kit::Size<Pixels>,
    /// The size of the text.
    pub text: Pixels,
}

impl Cells {
    fn measure(bounds: Bounds<Pixels>, text: Pixels, window: &Window) -> Self {
        // Whole device pixels, so that neighbouring backgrounds meet without a seam.
        let scale = window.scale_factor();
        let snap = |p: Pixels| px((f32::from(p) * scale).round() / scale);
        let fonts = window.text_system();
        let id = fonts.resolve_font(&font(FONT));
        let width = fonts
            .advance(id, text, 'm')
            .map_or(text * 0.6, |advance| advance.width);
        let height = px((f32::from(text) * LINE_HEIGHT * scale).floor() / scale);
        let origin = point(snap(bounds.origin.x), snap(bounds.origin.y));
        Self {
            bounds: Bounds::new(origin, bounds.size),
            cell: size(snap(width).max(px(1.)), height),
            text,
        }
    }

    pub fn size(&self) -> Size {
        Size {
            cols: (self.bounds.size.width / self.cell.width).max(2.) as u16,
            rows: (self.bounds.size.height / self.cell.height).max(1.) as u16,
        }
    }

    fn at(&self, row: u16, col: u16) -> Point<Pixels> {
        self.bounds.origin
            + point(
                self.cell.width * f32::from(col),
                self.cell.height * f32::from(row),
            )
    }

    fn area(&self, row: u16, col: u16, cells: u16) -> Bounds<Pixels> {
        let width = self.cell.width * f32::from(cells);
        Bounds::new(self.at(row, col), size(width, self.cell.height))
    }

    /// The cell at a position, or the nearest one, and which half of it.
    pub fn hit(&self, position: Point<Pixels>) -> (Cell, Side) {
        let size = self.size();
        let from = position - self.bounds.origin;
        let (x, y) = (from.x / self.cell.width, from.y / self.cell.height);
        let last = f32::from(size.cols);
        let side = if x >= last || (x > 0. && x.fract() >= 0.5) {
            Side::Right
        } else {
            Side::Left
        };
        let cell = Cell {
            row: y.clamp(0., f32::from(size.rows - 1)) as u16,
            col: x.clamp(0., last - 1.) as u16,
        };
        (cell, side)
    }

    /// The cell the cursor is in, for placing input method windows.
    pub fn cursor_area(&self, cursor: Option<Cursor>) -> Bounds<Pixels> {
        cursor.map_or(self.bounds, |c| self.area(c.row, c.col, c.cells))
    }
}

pub struct Grid {
    pub view: Entity<TerminalView>,
    pub terminal: Terminal,
    pub focus: FocusHandle,
    /// Whether typing goes to the server.
    pub live: bool,
    /// Whether the program in the terminal uses the mouse, so there is no text to point at.
    pub mouse_taken: bool,
    /// Text that an input method has not finished yet.
    pub marked: SharedString,
}

impl Element for Grid {
    type RequestLayoutState = ();
    type PrepaintState = (Cells, Hitbox);

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Cells, Hitbox) {
        let cells = Cells::measure(bounds, Settings::text_size(cx), window);
        self.view
            .update(cx, |view, cx| view.set_cells(cells, window, cx));
        (cells, window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (cells, hitbox): &mut (Cells, Hitbox),
        window: &mut Window,
        cx: &mut App,
    ) {
        let link = self.pointed_link(hitbox, window, cx);
        if link.is_some() {
            window.set_cursor_style(CursorStyle::PointingHand, hitbox);
        } else if !self.mouse_taken {
            window.set_cursor_style(CursorStyle::IBeam, hitbox);
        }
        let (view, over) = (self.view.clone(), hitbox.clone());
        window.on_modifiers_changed(move |_: &ModifiersChangedEvent, window, cx| {
            if over.is_hovered(window) {
                view.update(cx, |_, cx| cx.notify());
            }
        });
        let (view, hitbox) = (self.view.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                let inside = hitbox.is_hovered(window);
                view.update(cx, |view, cx| view.mouse_move(event, inside, cx));
            }
        });
        let view = self.view.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble {
                view.update(cx, |view, cx| view.mouse_up(event, cx));
            }
        });

        let palette = self.terminal.palette();
        let frame = self.terminal.frame();
        if self.live {
            let input =
                ElementInputHandler::new(cells.cursor_area(frame.cursor), self.view.clone());
            window.handle_input(&self.focus, input, cx);
        }

        for run in &frame.runs {
            if let Some(background) = run.background {
                let area = cells.area(run.row, run.col, run.cells);
                window.paint_quad(fill(area, color(background)));
            }
        }
        for highlight in &frame.highlights {
            let background = match highlight.kind {
                HighlightKind::Selected => palette.selection,
                HighlightKind::Found => palette.found,
                HighlightKind::FoundCurrent => palette.found_current,
            };
            let area = cells.area(highlight.row, highlight.col, highlight.cells);
            window.paint_quad(fill(area, color(background)));
        }
        for run in &frame.runs {
            paint_run(run, color(run.foreground), cells, window, cx);
        }
        if self.live {
            let focused = self.focus.is_focused(window);
            self.paint_cursor(&frame, &palette, focused, cells, window, cx);
        }
        paint_position(&frame, &palette, cells, window);
        if let Some((link, pointer)) = link {
            paint_link(&link, pointer, &palette, cells, window, cx);
        }
    }
}

impl Grid {
    /// The link that a click would open now.
    fn pointed_link(&self, hitbox: &Hitbox, window: &Window, cx: &App) -> Option<(Link, Cell)> {
        let view = self.view.read(cx);
        (hitbox.is_hovered(window) && view.seeks_links(window.modifiers(), cx))
            .then(|| view.link_at(window.mouse_position()))?
    }

    fn paint_cursor(
        &self,
        frame: &Frame,
        palette: &Palette,
        focused: bool,
        cells: &Cells,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(cursor) = frame.cursor else {
            return;
        };
        let area = cells.area(cursor.row, cursor.col, cursor.cells);
        let ink = color(palette.cursor);
        if !focused {
            window.paint_quad(outline(area, ink, BorderStyle::Solid));
            return;
        }
        if !self.marked.is_empty() {
            let run = Run {
                row: cursor.row,
                col: cursor.col,
                cells: 1,
                text: self.marked.to_string(),
                foreground: palette.foreground,
                background: None,
                style: plainshell_terminal::Style {
                    underline: true,
                    ..Default::default()
                },
                single: true,
            };
            let line = shape(&run, color(run.foreground), cells, window);
            let behind = Bounds::new(area.origin, size(line.width, area.size.height));
            window.paint_quad(fill(behind, color(frame.background)));
            paint_run(&run, color(run.foreground), cells, window, cx);
            return;
        }
        match cursor.shape {
            CursorShape::Beam => {
                window.paint_quad(fill(
                    Bounds::new(area.origin, size(px(2.), area.size.height)),
                    ink,
                ));
            }
            CursorShape::Underline => {
                let top = point(area.left(), area.bottom() - px(2.));
                window.paint_quad(fill(Bounds::new(top, size(area.size.width, px(2.))), ink));
            }
            CursorShape::Block => {
                window.paint_quad(fill(area, ink));
                if let Some(run) = under_cursor(&frame.runs, cursor) {
                    paint_run(&run, color(frame.background), cells, window, cx);
                }
            }
        }
    }
}

/// The character in the cursor's cell, as a run of its own.
fn under_cursor(runs: &[Run], cursor: Cursor) -> Option<Run> {
    let run = runs
        .iter()
        .find(|r| r.row == cursor.row && (r.col..r.col + r.cells).contains(&cursor.col))?;
    let text = if run.single {
        run.text.clone()
    } else {
        let c = run.text.chars().nth((cursor.col - run.col).into())?;
        c.to_string()
    };
    Some(Run {
        col: cursor.col,
        cells: cursor.cells,
        text,
        background: None,
        ..run.clone()
    })
}

fn shape(run: &Run, ink: Hsla, cells: &Cells, window: &Window) -> gpui_kit::ShapedLine {
    let font = Font {
        weight: if run.style.bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        },
        style: if run.style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        },
        ..font(FONT)
    };
    let style = TextRun {
        len: run.text.len(),
        font,
        color: ink,
        background_color: None,
        underline: run.style.underline.then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(ink),
            wavy: false,
        }),
        strikethrough: run.style.strikeout.then(|| StrikethroughStyle {
            thickness: px(1.),
            color: Some(ink),
        }),
    };
    // Every character keeps to its own cell, whatever width its font gives it.
    let width = (!run.single).then_some(cells.cell.width);
    window
        .text_system()
        .shape_line(run.text.clone().into(), cells.text, &[style], width)
}

fn paint_run(run: &Run, ink: Hsla, cells: &Cells, window: &mut Window, cx: &mut App) {
    if !run.single
        && run
            .text
            .contains(|c| ('\u{2500}'..='\u{259f}').contains(&c))
    {
        let mut rest = run.clone();
        rest.text = (run.col..)
            .zip(run.text.chars())
            .map(|(col, c)| {
                let drawn = paint_shape(c, cells.at(run.row, col), ink, cells, window);
                if drawn { ' ' } else { c }
            })
            .collect();
        paint_text(&rest, ink, cells, window, cx);
    } else {
        paint_text(run, ink, cells, window, cx);
    }
}

/// Draws a line or block character without the font. Returns false if the font has to do it.
fn paint_shape(
    c: char,
    origin: Point<Pixels>,
    ink: Hsla,
    cells: &Cells,
    window: &mut Window,
) -> bool {
    let scale = window.scale_factor();
    let device = |p: Pixels| (f32::from(p) * scale).round() as i32;
    let at = |x: i32, y: i32| origin + point(px(x as f32 / scale), px(y as f32 / scale));
    let cell = CellSize {
        width: device(cells.cell.width),
        height: device(cells.cell.height),
        line: (scale.round() as i32).max(1),
    };
    match lines::shape(c, cell) {
        None => return false,
        Some(Shape::Bars(bars)) => {
            for bar in bars {
                let area = Bounds::from_corners(at(bar.left, bar.top), at(bar.right, bar.bottom));
                window.paint_quad(fill(area, ink));
            }
        }
        Some(Shape::Shade(opacity)) => {
            let area = Bounds::new(origin, cells.cell);
            window.paint_quad(fill(area, ink.opacity(opacity)));
        }
        Some(Shape::Corner { right, down }) => {
            // One corner of a frame that is larger than the cell, cut off at the cell's edges.
            let (x, y) = cell.middle();
            let (reach, line) = (cell.height * 2, cell.line);
            let left = if right { x } else { x + line - reach };
            let top = if down { y } else { y + line - reach };
            let area = Bounds::from_corners(at(left, top), at(left + reach, top + reach));
            let radius = px(cell.width as f32 / 2. / scale);
            let on = |yes: bool, size: Pixels| if yes { size } else { px(0.) };
            let thick = px(line as f32 / scale);
            let frame = quad(
                area,
                Corners {
                    top_left: on(right && down, radius),
                    top_right: on(!right && down, radius),
                    bottom_left: on(right && !down, radius),
                    bottom_right: on(!right && !down, radius),
                },
                transparent_black(),
                Edges {
                    left: on(right, thick),
                    right: on(!right, thick),
                    top: on(down, thick),
                    bottom: on(!down, thick),
                },
                ink,
                BorderStyle::Solid,
            );
            let bounds = Bounds::new(origin, cells.cell);
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                window.paint_quad(frame);
            });
        }
    }
    true
}

fn paint_text(run: &Run, ink: Hsla, cells: &Cells, window: &mut Window, cx: &mut App) {
    let line = shape(run, ink, cells, window);
    let origin = cells.at(run.row, run.col);
    // Fails only if the graphics device was lost, and then the next frame draws it again.
    let _ = line.paint(origin, cells.cell.height, TextAlign::Left, None, window, cx);
}

/// Underlines a link, and tells where it goes, because its text can say something else.
fn paint_link(
    link: &Link,
    pointer: Cell,
    palette: &Palette,
    cells: &Cells,
    window: &mut Window,
    cx: &mut App,
) {
    for area in &link.areas {
        let area = cells.area(area.row, area.col, area.cells);
        let line = point(area.left(), area.bottom() - px(1.));
        let line = Bounds::new(line, size(area.size.width, px(1.)));
        window.paint_quad(fill(line, color(palette.foreground)));
    }
    let Size { cols, rows } = cells.size();
    let run = Run {
        // Out of the way of the pointer.
        row: if pointer.row + 1 < rows { rows - 1 } else { 0 },
        col: 0,
        cells: cols,
        text: shortened(&link.address, cols.into()),
        foreground: palette.background,
        background: None,
        style: Default::default(),
        single: true,
    };
    let ink = color(run.foreground);
    let line = shape(&run, ink, cells, window);
    let behind = Bounds::new(cells.at(run.row, 0), size(line.width, cells.cell.height));
    window.paint_quad(fill(behind, color(palette.foreground)));
    paint_text(&run, ink, cells, window, cx);
}

/// The start of a text, which is what tells where an address goes.
fn shortened(text: &str, length: usize) -> String {
    if text.chars().count() <= length {
        return text.to_owned();
    }
    let start = text.chars().take(length.saturating_sub(1));
    start.chain(['\u{2026}']).collect()
}

/// Shows how far back in the history the view is, while it is not at the end.
fn paint_position(frame: &Frame, palette: &Palette, cells: &Cells, window: &mut Window) {
    if frame.offset == 0 {
        return;
    }
    let area = cells.bounds;
    let rows = (area.size.height / cells.cell.height).floor();
    let total = frame.history as f32 + rows;
    let height = (area.size.height * (rows / total)).max(px(24.));
    let above = (frame.history - frame.offset) as f32 / frame.history as f32;
    let top = area.top() + (area.size.height - height) * above;
    let thumb = Bounds::new(point(area.right() - px(4.), top), size(px(4.), height));
    window.paint_quad(fill(thumb, color(palette.ansi[8])).corner_radii(px(2.)));
}
