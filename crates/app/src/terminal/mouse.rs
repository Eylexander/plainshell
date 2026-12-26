//! Selecting, scrolling, and passing the mouse on to programs that ask for it.

use gpui_kit::{
    App, Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollEvent, Window,
};
use plainshell_terminal::{
    Cell, Link, Mode, Scroll, SelectKind, Side,
    input::{self, Button, Modifiers, MouseAction, Wheel},
};

use super::{TerminalView, grid::Cells};

/// What a held button is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Held {
    Selecting,
    /// The program is told about it.
    Reported(Button),
}

#[derive(Default)]
pub(super) struct Mouse {
    /// Where the cells were drawn last.
    pub cells: Option<Cells>,
    pub held: Option<Held>,
    /// The last cell a program was told about, so that it hears of each only once.
    reported: Option<Cell>,
    /// Whether the last move looked for a link, so that its mark goes away with the pointer.
    sought: bool,
    /// Scrolling that has not added up to a whole line yet.
    unscrolled: f32,
}

pub(super) fn modifiers(held: gpui_kit::Modifiers) -> Modifiers {
    Modifiers {
        ctrl: held.control,
        alt: held.alt,
        shift: held.shift,
    }
}

fn button(button: MouseButton) -> Option<Button> {
    match button {
        MouseButton::Left => Some(Button::Left),
        MouseButton::Middle => Some(Button::Middle),
        MouseButton::Right => Some(Button::Right),
        MouseButton::Navigate(_) => None,
    }
}

impl TerminalView {
    /// Whether the program wants the mouse. Holding Shift keeps it for selecting.
    pub(super) fn program_has_mouse(&self, cx: &App) -> bool {
        self.mode(cx).intersects(Mode::MOUSE_MODE)
    }

    fn cell_at(&self, position: Point<Pixels>) -> Option<(Cell, Side)> {
        Some(self.mouse.cells?.hit(position))
    }

    fn report(&mut self, action: MouseAction, cell: Cell, held: gpui_kit::Modifiers, cx: &App) {
        self.mouse.reported = Some(cell);
        if let Some(bytes) = input::mouse(action, cell, modifiers(held), self.mode(cx)) {
            self.send_quietly(bytes, cx);
        }
    }

    /// Whether the keys that are held down turn the pointer to links.
    pub(super) fn seeks_links(&self, held: gpui_kit::Modifiers, cx: &App) -> bool {
        held.secondary(cx) && (held.shift || !self.program_has_mouse(cx))
    }

    /// The link under the pointer, and the cell that the pointer is in.
    pub(super) fn link_at(&self, position: Point<Pixels>) -> Option<(Link, Cell)> {
        let cells = self.mouse.cells?;
        if !cells.bounds.contains(&position) {
            return None;
        }
        let (cell, _) = cells.hit(position);
        Some((self.terminal.link_at(cell)?, cell))
    }

    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((cell, side)) = self.cell_at(event.position) else {
            return;
        };
        if event.button == MouseButton::Left
            && self.seeks_links(event.modifiers, cx)
            && let Some((link, _)) = self.link_at(event.position)
        {
            cx.open_url(&link.address);
            return;
        }
        if self.program_has_mouse(cx) && !event.modifiers.shift {
            if let Some(button) = button(event.button) {
                self.mouse.held = Some(Held::Reported(button));
                self.report(MouseAction::Press(button), cell, event.modifiers, cx);
            }
            return;
        }
        if event.button != MouseButton::Left {
            return;
        }
        self.mouse.held = Some(Held::Selecting);
        if event.modifiers.shift && self.terminal.selected_text().is_some() {
            self.terminal.extend(cell, side);
        } else {
            let kind = match event.click_count {
                1 => SelectKind::Text,
                2 => SelectKind::Word,
                _ => SelectKind::Line,
            };
            self.terminal.select(kind, cell, side);
        }
        cx.notify();
    }

    /// Called wherever the pointer is, so that dragging can leave the terminal.
    pub(super) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        inside: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((cell, side)) = self.cell_at(event.position) else {
            return;
        };
        let seeks = inside && self.seeks_links(event.modifiers, cx);
        if seeks || self.mouse.sought {
            cx.notify();
        }
        self.mouse.sought = seeks;
        match self.mouse.held {
            Some(Held::Selecting) => {
                if let Some(cells) = self.mouse.cells {
                    if event.position.y < cells.bounds.top() {
                        self.terminal.scroll(Scroll::Delta(1));
                    } else if event.position.y > cells.bounds.bottom() {
                        self.terminal.scroll(Scroll::Delta(-1));
                    }
                }
                self.terminal.extend(cell, side);
                cx.notify();
            }
            held => {
                if self.mouse.reported == Some(cell) || (held.is_none() && !inside) {
                    return;
                }
                let button = match held {
                    Some(Held::Reported(button)) => Some(button),
                    _ => None,
                };
                self.report(MouseAction::Move(button), cell, event.modifiers, cx);
            }
        }
    }

    pub(super) fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        match self.mouse.held {
            Some(Held::Reported(held)) if button(event.button) == Some(held) => {
                self.mouse.held = None;
                if let Some((cell, _)) = self.cell_at(event.position) {
                    self.report(MouseAction::Release(held), cell, event.modifiers, cx);
                }
            }
            Some(Held::Selecting) if event.button == MouseButton::Left => {
                self.mouse.held = None;
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(cells) = self.mouse.cells else {
            return;
        };
        let moved = event.delta.pixel_delta(cells.cell.height).y / cells.cell.height;
        self.mouse.unscrolled += moved;
        let lines = self.mouse.unscrolled.trunc();
        self.mouse.unscrolled -= lines;
        if lines == 0. {
            return;
        }
        let (cell, _) = cells.hit(event.position);
        match input::wheel(
            lines as i32,
            cell,
            modifiers(event.modifiers),
            self.mode(cx),
        ) {
            Wheel::Send(bytes) => self.send_quietly(bytes, cx),
            Wheel::Scroll(lines) => {
                self.terminal.scroll(Scroll::Delta(lines));
                cx.notify();
            }
        }
    }
}
