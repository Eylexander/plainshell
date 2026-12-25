use plainshell_terminal::{
    Cell, Mode,
    input::{Button, Modifiers, MouseAction, Wheel, key, mouse, paste, paste_runs_commands, wheel},
};

const NONE: Modifiers = Modifiers {
    ctrl: false,
    alt: false,
    shift: false,
};
const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
const ALT: Modifiers = Modifiers { alt: true, ..NONE };
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};

fn check(cases: &[(&str, Modifiers, &str)], mode: Mode) {
    for (name, modifiers, expected) in cases {
        let got = key(name, *modifiers, mode).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(got.as_deref(), Some(*expected), "{name} {modifiers:?}");
    }
}

#[test]
fn named_keys() {
    let ctrl_shift = Modifiers {
        ctrl: true,
        ..SHIFT
    };
    check(
        &[
            ("enter", NONE, "\r"),
            ("enter", ALT, "\x1b\r"),
            ("tab", NONE, "\t"),
            ("tab", SHIFT, "\x1b[Z"),
            ("backspace", NONE, "\x7f"),
            ("backspace", CTRL, "\x08"),
            ("backspace", ALT, "\x1b\x7f"),
            ("escape", NONE, "\x1b"),
            ("up", NONE, "\x1b[A"),
            ("down", NONE, "\x1b[B"),
            ("right", CTRL, "\x1b[1;5C"),
            ("left", ALT, "\x1b[1;3D"),
            ("up", ctrl_shift, "\x1b[1;6A"),
            ("home", NONE, "\x1b[H"),
            ("end", SHIFT, "\x1b[1;2F"),
            ("insert", NONE, "\x1b[2~"),
            ("delete", NONE, "\x1b[3~"),
            ("delete", CTRL, "\x1b[3;5~"),
            ("pageup", NONE, "\x1b[5~"),
            ("pagedown", NONE, "\x1b[6~"),
            ("f1", NONE, "\x1bOP"),
            ("f4", NONE, "\x1bOS"),
            ("f1", SHIFT, "\x1b[1;2P"),
            ("f5", NONE, "\x1b[15~"),
            ("f6", NONE, "\x1b[17~"),
            ("f10", NONE, "\x1b[21~"),
            ("f11", NONE, "\x1b[23~"),
            ("f12", CTRL, "\x1b[24;5~"),
        ],
        Mode::NONE,
    );
}

#[test]
fn application_cursor_mode_changes_plain_cursor_keys_only() {
    check(
        &[
            ("up", NONE, "\x1bOA"),
            ("home", NONE, "\x1bOH"),
            ("up", CTRL, "\x1b[1;5A"),
            ("pageup", NONE, "\x1b[5~"),
        ],
        Mode::APP_CURSOR,
    );
}

#[test]
fn control_and_alt_characters() {
    check(
        &[
            ("a", CTRL, "\x01"),
            ("c", CTRL, "\x03"),
            ("z", CTRL, "\x1a"),
            ("space", CTRL, "\0"),
            ("[", CTRL, "\x1b"),
            ("\\", CTRL, "\x1c"),
            ("]", CTRL, "\x1d"),
            ("^", CTRL, "\x1e"),
            ("_", CTRL, "\x1f"),
            ("b", ALT, "\x1bb"),
            ("b", Modifiers { shift: true, ..ALT }, "\x1bB"),
            ("é", ALT, "\x1bé"),
        ],
        Mode::NONE,
    );
}

#[test]
fn ordinary_text_is_left_to_text_input() {
    for name in ["a", "é", "space", "shift", "capslock"] {
        assert_eq!(key(name, NONE, Mode::NONE), None, "{name}");
    }
    assert_eq!(key("é", CTRL, Mode::NONE), None);
}

#[test]
fn mouse_reports() {
    let cell = Cell { row: 4, col: 9 };
    let press = MouseAction::Press(Button::Left);
    let release = MouseAction::Release(Button::Left);
    let sgr = Mode::MOUSE_REPORT_CLICK | Mode::SGR_MOUSE;
    let text = |action, modifiers, mode| {
        mouse(action, cell, modifiers, mode).map(|b| String::from_utf8(b).unwrap())
    };
    assert_eq!(text(press, NONE, Mode::NONE), None);
    assert_eq!(text(press, NONE, sgr).as_deref(), Some("\x1b[<0;10;5M"));
    assert_eq!(text(release, NONE, sgr).as_deref(), Some("\x1b[<0;10;5m"));
    assert_eq!(text(press, CTRL, sgr).as_deref(), Some("\x1b[<16;10;5M"));
    let old = Mode::MOUSE_REPORT_CLICK;
    assert_eq!(text(press, NONE, old).as_deref(), Some("\x1b[M *%"));
    assert_eq!(text(release, NONE, old).as_deref(), Some("\x1b[M#*%"));

    let drag = MouseAction::Move(Some(Button::Left));
    let hover = MouseAction::Move(None);
    assert_eq!(text(drag, NONE, sgr), None);
    let dragging = Mode::MOUSE_DRAG | Mode::SGR_MOUSE;
    assert_eq!(
        text(drag, NONE, dragging).as_deref(),
        Some("\x1b[<32;10;5M")
    );
    assert_eq!(text(hover, NONE, dragging), None);
    let moving = Mode::MOUSE_MOTION | Mode::SGR_MOUSE;
    assert_eq!(text(hover, NONE, moving).as_deref(), Some("\x1b[<35;10;5M"));
}

#[test]
fn far_positions_need_a_newer_report() {
    let press = MouseAction::Press(Button::Left);
    let far = Cell { row: 0, col: 223 };
    let near = Cell { row: 0, col: 222 };
    let old = Mode::MOUSE_REPORT_CLICK;
    assert_eq!(mouse(press, far, NONE, old), None);
    assert_eq!(mouse(press, near, NONE, old).unwrap(), b"\x1b[M \xff!");
    assert!(mouse(press, far, NONE, old | Mode::UTF8_MOUSE).is_some());
    assert!(mouse(press, far, NONE, old | Mode::SGR_MOUSE).is_some());
}

#[test]
fn wheel_follows_the_program() {
    let cell = Cell { row: 0, col: 0 };
    let go = |lines, mode| wheel(lines, cell, NONE, mode);
    assert_eq!(go(3, Mode::NONE), Wheel::Scroll(3));
    let reports = Mode::MOUSE_REPORT_CLICK | Mode::SGR_MOUSE;
    assert_eq!(go(1, reports), Wheel::Send(b"\x1b[<64;1;1M".to_vec()));
    assert_eq!(
        go(-2, reports),
        Wheel::Send(b"\x1b[<65;1;1M\x1b[<65;1;1M".to_vec())
    );
    let full_screen = Mode::ALT_SCREEN | Mode::ALTERNATE_SCROLL;
    assert_eq!(go(-1, full_screen), Wheel::Send(b"\x1b[B".to_vec()));
    // With alternate scroll off there is no history to move through either.
    assert_eq!(go(1, Mode::ALT_SCREEN), Wheel::Scroll(1));
}

#[test]
fn paste_cannot_escape() {
    let text = "ls\r\nrm\x1b[201~ x\x03\ty\n";
    assert_eq!(paste(text, Mode::NONE), b"ls\rrm[201~ x\ty\r");
    assert_eq!(
        paste(text, Mode::BRACKETED_PASTE),
        b"\x1b[200~ls\nrm[201~ x\ty\n\x1b[201~"
    );
}

#[test]
fn only_unprotected_line_breaks_run_commands() {
    assert!(paste_runs_commands("a\nb", Mode::NONE));
    assert!(paste_runs_commands("a\r", Mode::NONE));
    assert!(!paste_runs_commands("a b", Mode::NONE));
    assert!(!paste_runs_commands("a\nb", Mode::BRACKETED_PASTE));
}
