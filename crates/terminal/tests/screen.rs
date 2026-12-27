use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use plainshell_terminal::{
    Cell, CursorShape, Feeder, Frame, HighlightKind, Notice, Palette, Rgb, Run, Scroll, SelectKind,
    Side, Size, Terminal,
};

const PALETTE: Palette = Palette::DARK;

struct Screen {
    terminal: Terminal,
    feeder: Feeder,
    notices: Arc<Mutex<Vec<Notice>>>,
}

fn screen(cols: u16, rows: u16, output: &str) -> Screen {
    let notices = Arc::new(Mutex::new(vec![]));
    let sink = notices.clone();
    let (terminal, mut feeder) =
        Terminal::new(Size { cols, rows }, move |n| sink.lock().unwrap().push(n));
    feeder.feed(output.as_bytes());
    Screen {
        terminal,
        feeder,
        notices,
    }
}

impl Screen {
    fn frame(&self) -> Frame {
        self.terminal.frame()
    }
    fn lines(&self) -> Vec<String> {
        let text = self.terminal.text();
        text.lines().map(|l| l.trim_end().to_owned()).collect()
    }
}

fn run<'a>(frame: &'a Frame, text: &str) -> &'a Run {
    let found = frame.runs.iter().find(|r| r.text.trim() == text);
    found.unwrap_or_else(|| panic!("no run {text:?} in {:?}", frame.runs))
}

#[test]
fn text_wraps_and_wide_characters_take_two_cells() {
    let s = screen(6, 3, "abcdefgh\r\n好x");
    assert_eq!(s.lines(), ["abcdefgh", "好x"]);
    let frame = s.frame();
    assert_eq!((run(&frame, "gh").row, run(&frame, "gh").col), (1, 0));
    let wide = run(&frame, "好");
    assert_eq!(
        (wide.row, wide.col, wide.cells, wide.single),
        (2, 0, 2, true)
    );
    assert_eq!(run(&frame, "x").col, 2);
}

#[test]
fn combining_marks_stay_on_their_letter() {
    let frame = screen(10, 1, "ae\u{301}b").frame();
    let accented = run(&frame, "e\u{301}");
    assert_eq!(
        (accented.col, accented.cells, accented.single),
        (1, 1, true)
    );
    assert_eq!(run(&frame, "b").col, 2);
}

#[test]
fn colours_and_styles() {
    let frame = screen(
        60,
        1,
        "\x1b[31mred\x1b[0m \x1b[1;4mbold\x1b[0m \x1b[48;2;1;2;3mback\x1b[0m \
         \x1b[7minverse\x1b[0m \x1b[8mhidden\x1b[0m \x1b[38;5;196mcube\x1b[0m",
    )
    .frame();
    assert_eq!(run(&frame, "red").foreground, PALETTE.ansi[1]);
    assert_eq!(run(&frame, "red").background, None);
    let bold = run(&frame, "bold").style;
    assert!(bold.bold && bold.underline && !bold.italic);
    assert_eq!(
        run(&frame, "back").background,
        Some(Rgb { r: 1, g: 2, b: 3 })
    );
    assert_eq!(run(&frame, "inverse").foreground, PALETTE.background);
    assert_eq!(run(&frame, "inverse").background, Some(PALETTE.foreground));
    assert!(!frame.runs.iter().any(|r| r.text.contains("hidden")));
    assert_eq!(run(&frame, "cube").foreground, Rgb { r: 255, g: 0, b: 0 });
}

#[test]
fn cursor_follows_the_view() {
    let s = screen(10, 2, "one\r\ntwo\r\nthree");
    let cursor = s.frame().cursor.unwrap();
    assert_eq!((cursor.row, cursor.col), (1, 5));
    assert_eq!(cursor.shape, CursorShape::Block);
    s.terminal.scroll(Scroll::Delta(1));
    let frame = s.frame();
    assert_eq!((frame.offset, frame.history), (1, 1));
    assert_eq!(frame.cursor, None);
    assert_eq!(s.lines(), ["one", "two"]);

    let hidden = screen(10, 2, "\x1b[?25l");
    assert_eq!(hidden.frame().cursor, None);
}

#[test]
fn notices() {
    let s = screen(
        10,
        2,
        "\x1b[6n\x1b]11;?\x07\x1b]2;hello\x07\x07\x1b]52;c;aGk=\x07\x1b]52;c;?\x07",
    );
    let notices = s.notices.lock().unwrap();
    assert_eq!(
        *notices,
        [
            Notice::Reply(b"\x1b[1;1R".to_vec()),
            Notice::Reply(b"\x1b]11;rgb:1010/1313/1919\x07".to_vec()),
            Notice::Title(Some("hello".into())),
            Notice::Bell,
            Notice::Copy("hi".into()),
        ],
        "asking for the clipboard gets no answer"
    );
}

#[test]
fn unfinished_synchronized_update_is_shown_after_flush() {
    let mut s = screen(10, 1, "a");
    assert_eq!(s.feeder.deadline(), None);
    s.feeder.feed(b"\x1b[?2026hbc");
    assert_eq!(s.lines(), ["a"]);
    assert!(s.feeder.deadline().unwrap() > Instant::now());
    s.feeder.flush();
    assert_eq!(s.lines(), ["abc"]);
    assert_eq!(s.feeder.deadline(), None);
}

#[test]
fn resizing_keeps_text() {
    let s = screen(10, 3, "abcdefghij\r\nend");
    s.terminal.resize(Size { cols: 5, rows: 3 });
    s.terminal.scroll(Scroll::Top);
    assert_eq!(s.lines(), ["abcdefghij", "end"]);
    // A window can be made too small to show anything.
    s.terminal.resize(Size { cols: 0, rows: 0 });
    s.terminal.resize(Size { cols: 20, rows: 3 });
    s.terminal.scroll(Scroll::Top);
    assert_eq!(s.lines(), ["abcdefghij", "end"]);
}

#[test]
fn selects_text_words_and_lines() {
    let s = screen(20, 2, "one two three\r\nfour five");
    let t = &s.terminal;
    let at = |row, col| Cell { row, col };
    assert_eq!(t.selected_text(), None);

    t.select(SelectKind::Text, at(0, 4), Side::Left);
    assert_eq!(t.selected_text(), None, "a click selects nothing");
    t.extend(at(1, 3), Side::Right);
    assert_eq!(t.selected_text().unwrap(), "two three\nfour");
    let highlights = s.frame().highlights;
    let spans: Vec<_> = highlights.iter().map(|h| (h.row, h.col, h.cells)).collect();
    assert_eq!(spans, [(0, 4, 16), (1, 0, 4)]);
    assert_eq!(highlights[0].kind, HighlightKind::Selected);

    t.select(SelectKind::Word, at(0, 5), Side::Left);
    assert_eq!(t.selected_text().unwrap(), "two");
    t.select(SelectKind::Line, at(1, 0), Side::Left);
    assert_eq!(t.selected_text().unwrap(), "four five\n");
    t.clear_selection();
    assert_eq!(t.selected_text(), None);
    // Outside the screen, as when dragging past its edge.
    t.select(SelectKind::Text, at(0, 0), Side::Left);
    t.extend(at(99, 99), Side::Right);
    assert_eq!(t.selected_text().unwrap(), "one two three\nfour five");
}

#[test]
fn another_session_keeps_the_text_but_not_the_modes() {
    let mut s = screen(
        20,
        6,
        "one\r\ntwo\x1b[2;3r\x1b[?1000;1006;2004h\x1b[?25l\x1b[2;4H\x1b[31m",
    );
    s.feeder.feed(b"\x1b[?1049hfull screen program");
    let fresh = screen(20, 6, "").terminal.mode();
    drop(s.feeder);

    let mut feeder = s.terminal.reopen();
    feeder.feed(b"three\r\n4\r\n5");
    let text = s.terminal.text();
    let lines: Vec<_> = text.lines().map(str::trim_end).collect();
    assert_eq!(lines, ["one", "two", "three", "4", "5"]);
    assert_eq!(s.terminal.mode(), fresh);
    let frame = s.terminal.frame();
    assert!(frame.cursor.is_some());
    assert_eq!(run(&frame, "three").foreground, PALETTE.foreground);
}

#[test]
fn colours_follow_the_palette() {
    let output = "\x1b[37mwhite\x1b[0m \x1b[37;44mblue\x1b[0m \x1b[30;47;7mswapped\x1b[0m \
                  \x1b[38;2;250;250;250mown\x1b[0m\x1b]11;?\x07";
    let s = screen(40, 1, output);
    s.terminal.set_palette(Palette::LIGHT);
    let light = Palette::LIGHT;
    let frame = s.frame();
    assert_eq!(frame.background, light.background);
    assert_eq!(run(&frame, "white").foreground, light.text[7]);
    // On a colour of its own, white stays white.
    let blue = run(&frame, "blue");
    assert_eq!(
        (blue.foreground, blue.background),
        (light.ansi[7], Some(light.ansi[4]))
    );
    let swapped = run(&frame, "swapped");
    assert_eq!(
        (swapped.foreground, swapped.background),
        (light.ansi[7], Some(light.ansi[0]))
    );
    let own = Rgb {
        r: 250,
        g: 250,
        b: 250,
    };
    assert_eq!(run(&frame, "own").foreground, own);

    let mut s = s;
    s.notices.lock().unwrap().clear();
    s.feeder.feed(b"\x1b]11;?\x07");
    let reply = Notice::Reply(b"\x1b]11;rgb:ffff/ffff/ffff\x07".to_vec());
    assert_eq!(*s.notices.lock().unwrap(), [reply]);
}

#[test]
fn prompts_without_colours_get_some() {
    let (user, folder, text) = (PALETTE.text[2], PALETTE.text[4], PALETTE.foreground);
    let s = screen(
        60,
        3,
        "root@monero:~# ls\r\n[me@web-1.lan /var/my log]$ cd\r\nme@web:/srv$ ",
    );
    let frame = s.frame();
    let shown = |row| {
        let runs = frame.runs.iter().filter(|r| r.row == row);
        runs.map(|r| (r.text.trim_end(), r.col, r.foreground))
            .collect::<Vec<_>>()
    };
    let first = [
        ("root@monero", 0, user),
        (":", 11, text),
        ("~", 12, folder),
        ("# ls", 13, text),
    ];
    assert_eq!(shown(0), first);
    let second = [
        ("[", 0, text),
        ("me@web-1.lan", 1, user),
        ("/var/my log", 14, folder),
        ("]$ cd", 25, text),
    ];
    assert_eq!(shown(1), second);
    assert_eq!(shown(2)[0], ("me@web", 0, user));
}

#[test]
fn only_prompts_without_colours_get_some() {
    let plain = [
        "write to me@web.lan: it works",
        "git@web.lan:me/app.git",
        "me@web:~ no end",
        "me@:~# ls",
        "@web:~# ls",
        " me@web:~# ls",
        "a me@web:~# ls",
        "price: 5$ a@b",
    ];
    for line in plain {
        let frame = screen(60, 1, line).frame();
        let same = frame
            .runs
            .iter()
            .all(|r| r.foreground == PALETTE.foreground);
        assert!(same, "{line:?}: {:?}", frame.runs);
    }
    // The server's own colours stay.
    let own = screen(60, 1, "\x1b[31mme@web\x1b[0m:~# ls").frame();
    assert_eq!(run(&own, "me@web").foreground, PALETTE.text[1]);
    assert_eq!(run(&own, ":~# ls").foreground, PALETTE.foreground);
    let own = screen(60, 1, "\x1b[1;32mme@web\x1b[0m:\x1b[1;34m~\x1b[0m# ls").frame();
    assert_eq!(run(&own, "me@web").foreground, PALETTE.text[2]);
    assert_eq!(run(&own, "~").foreground, PALETTE.text[4]);
    // Programs that use the whole screen decide for themselves.
    let program = screen(60, 1, "\x1b[?1049hme@web:~# ls").frame();
    assert_eq!(run(&program, "me@web:~# ls").foreground, PALETTE.foreground);
}
