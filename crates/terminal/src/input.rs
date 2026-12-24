//! Turns keys, mouse actions and pasted text into the bytes terminal programs expect.

use crate::{Cell, Mode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Modifiers {
    /// The number xterm uses in key sequences. 1 means none.
    fn code(self) -> u8 {
        1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.ctrl as u8
    }
}

/// `None` means the key has no bytes of its own, so its text should be sent instead.
pub fn key(name: &str, modifiers: Modifiers, mode: Mode) -> Option<Vec<u8>> {
    let Modifiers { ctrl, alt, shift } = modifiers;
    let escaped = |bytes: &[u8]| {
        let mut out = if alt { vec![0x1b] } else { vec![] };
        out.extend_from_slice(bytes);
        Some(out)
    };
    let code = modifiers.code();
    // Cursor keys and F1 to F4 end in a letter; the others end in `~` after a number.
    let letter = |c: char, short: &str| {
        let text = match code {
            1 => format!("\x1b{short}{c}"),
            _ => format!("\x1b[1;{code}{c}"),
        };
        Some(text.into_bytes())
    };
    let cursor = |c| {
        let app = mode.contains(Mode::APP_CURSOR);
        letter(c, if app { "O" } else { "[" })
    };
    let number = |n: u8| {
        let text = match code {
            1 => format!("\x1b[{n}~"),
            _ => format!("\x1b[{n};{code}~"),
        };
        Some(text.into_bytes())
    };

    match name {
        "enter" => escaped(b"\r"),
        "tab" if shift => Some(b"\x1b[Z".to_vec()),
        "tab" => escaped(b"\t"),
        "backspace" => escaped(if ctrl { b"\x08" } else { b"\x7f" }),
        "escape" => escaped(b"\x1b"),
        "up" => cursor('A'),
        "down" => cursor('B'),
        "right" => cursor('C'),
        "left" => cursor('D'),
        "home" => cursor('H'),
        "end" => cursor('F'),
        "insert" => number(2),
        "delete" => number(3),
        "pageup" => number(5),
        "pagedown" => number(6),
        "f1" => letter('P', "O"),
        "f2" => letter('Q', "O"),
        "f3" => letter('R', "O"),
        "f4" => letter('S', "O"),
        "f5" => number(15),
        "f6" => number(17),
        "f7" => number(18),
        "f8" => number(19),
        "f9" => number(20),
        "f10" => number(21),
        "f11" => number(23),
        "f12" => number(24),
        "space" if ctrl => escaped(b"\0"),
        "space" if alt => escaped(b" "),
        _ => {
            let mut chars = name.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            if ctrl {
                let byte = match c.to_ascii_lowercase() {
                    c @ 'a'..='z' => c as u8 & 0x1f,
                    '@' | '2' => 0x00,
                    '[' | '3' => 0x1b,
                    '\\' | '4' => 0x1c,
                    ']' | '5' => 0x1d,
                    '^' | '6' => 0x1e,
                    '_' | '-' | '/' | '7' => 0x1f,
                    '8' => 0x7f,
                    _ => return None,
                };
                escaped(&[byte])
            } else if alt {
                let c = if shift { c.to_ascii_uppercase() } else { c };
                escaped(c.encode_utf8(&mut [0; 4]).as_bytes())
            } else {
                None
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press(Button),
    Release(Button),
    /// Moving, with the button that is held, if any.
    Move(Option<Button>),
}

/// `None` means the program did not ask for this.
pub fn mouse(action: MouseAction, cell: Cell, modifiers: Modifiers, mode: Mode) -> Option<Vec<u8>> {
    let wanted = match action {
        MouseAction::Press(_) | MouseAction::Release(_) => Mode::MOUSE_MODE,
        MouseAction::Move(Some(_)) => Mode::MOUSE_DRAG | Mode::MOUSE_MOTION,
        MouseAction::Move(None) => Mode::MOUSE_MOTION,
    };
    if !mode.intersects(wanted) {
        return None;
    }
    let number = |button| match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
    };
    let (code, released) = match action {
        MouseAction::Press(button) => (number(button), false),
        MouseAction::Release(button) => (number(button), true),
        MouseAction::Move(button) => (32 + button.map_or(3, number), false),
    };
    report(code, released, cell, modifiers, mode)
}

fn report(
    code: u8,
    released: bool,
    cell: Cell,
    modifiers: Modifiers,
    mode: Mode,
) -> Option<Vec<u8>> {
    let held = 4 * modifiers.shift as u8 + 8 * modifiers.alt as u8 + 16 * modifiers.ctrl as u8;
    let (x, y) = (u32::from(cell.col) + 1, u32::from(cell.row) + 1);
    if mode.contains(Mode::SGR_MOUSE) {
        let end = if released { 'm' } else { 'M' };
        return Some(format!("\x1b[<{};{x};{y}{end}", code + held).into_bytes());
    }
    // The older form cannot say which button was released.
    let code = if released { 3 } else { code };
    let mut out = b"\x1b[M".to_vec();
    out.push(32 + code + held);
    for position in [x, y] {
        if mode.contains(Mode::UTF8_MOUSE) {
            if position > 2015 {
                return None;
            }
            let c = char::from_u32(32 + position)?;
            out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            out.push(u8::try_from(32 + position).ok()?);
        }
    }
    Some(out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wheel {
    Send(Vec<u8>),
    /// Move through the history. Positive is up.
    Scroll(i32),
}

/// `lines` is positive when scrolling up.
pub fn wheel(lines: i32, cell: Cell, modifiers: Modifiers, mode: Mode) -> Wheel {
    let repeat = |bytes: Vec<u8>| Wheel::Send(bytes.repeat(lines.unsigned_abs() as usize));
    if mode.intersects(Mode::MOUSE_MODE) {
        let code = if lines > 0 { 64 } else { 65 };
        return repeat(report(code, false, cell, modifiers, mode).unwrap_or_default());
    }
    if mode.contains(Mode::ALT_SCREEN | Mode::ALTERNATE_SCROLL) {
        let name = if lines > 0 { "up" } else { "down" };
        return repeat(key(name, Modifiers::default(), mode).unwrap_or_default());
    }
    Wheel::Scroll(lines)
}

/// Pasted text loses its control characters, so it can neither end the paste early nor run
/// anything the user did not see.
pub fn paste(text: &str, mode: Mode) -> Vec<u8> {
    let bracketed = mode.contains(Mode::BRACKETED_PASTE);
    let line_end = if bracketed { "\n" } else { "\r" };
    let text: String = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect::<String>()
        .replace('\n', line_end);
    if bracketed {
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.into_bytes()
    }
}

/// Whether pasting would run lines straight away, instead of leaving them to be reviewed.
pub fn paste_runs_commands(text: &str, mode: Mode) -> bool {
    !mode.contains(Mode::BRACKETED_PASTE) && text.contains(['\n', '\r'])
}
