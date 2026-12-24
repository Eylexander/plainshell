use termirust_terminal::{HighlightKind, Palette, Scroll, Size, Step, Terminal};

fn terminal(output: &str) -> Terminal {
    let (terminal, mut feeder) = Terminal::new(Size { cols: 20, rows: 2 }, |_| ());
    feeder.feed(output.as_bytes());
    terminal
}

/// The highlighted current match, as the line it is on and its column.
fn current(t: &Terminal) -> Option<(String, u16)> {
    let frame = t.frame(&Palette::DARK);
    let kind = HighlightKind::FoundCurrent;
    let h = frame.highlights.iter().find(|h| h.kind == kind)?;
    let line = t.text().lines().nth(h.row.into())?.trim_end().to_owned();
    Some((line, h.col))
}

#[test]
fn moves_through_history_and_wraps_round() {
    let t = terminal("one error\r\ntwo\r\nthree error\r\nfour\r\nfive");
    let at = |line: &str, col| Some((line.to_owned(), col));
    assert!(t.find("error", Step::Nearest));
    assert_eq!(current(&t), at("three error", 6));
    t.find("error", Step::Up);
    assert_eq!(current(&t), at("one error", 4));
    t.find("error", Step::Up);
    assert_eq!(current(&t), at("three error", 6));
    t.find("error", Step::Down);
    assert_eq!(current(&t), at("one error", 4));
    t.clear_find();
    assert!(t.frame(&Palette::DARK).highlights.is_empty());
}

#[test]
fn typing_more_stays_on_the_match() {
    let t = terminal("error a\r\nerror b\r\nx\r\ny\r\nz");
    t.find("err", Step::Nearest);
    t.find("err", Step::Up);
    t.find("error", Step::Nearest);
    assert_eq!(current(&t), Some(("error a".into(), 0)));
}

#[test]
fn query_is_plain_text() {
    let t = terminal("abc a.c [x] a\\b");
    for (query, column) in [("a.c", 4), ("[x]", 8), ("a\\b", 12)] {
        assert!(t.find(query, Step::Nearest), "{query}");
        assert_eq!(current(&t).unwrap().1, column, "{query}");
    }
    assert!(!t.find("missing", Step::Nearest));
    assert!(!t.find("", Step::Nearest));
}

#[test]
fn every_visible_match_is_highlighted() {
    let t = terminal("aa b aa\r\naa");
    t.find("aa", Step::Nearest);
    assert_eq!(t.frame(&Palette::DARK).highlights.len(), 3);
}

#[test]
fn survives_the_match_leaving_the_history() {
    let (t, mut feeder) = Terminal::new(Size { cols: 20, rows: 2 }, |_| ());
    feeder.feed(b"needle\r\n");
    assert!(t.find("needle", Step::Nearest));
    feeder.feed("line\r\n".repeat(10_100).as_bytes());
    t.scroll(Scroll::Bottom);
    assert!(!t.find("needle", Step::Up));
}

#[test]
fn case_never_matters() {
    let t = terminal("An Error (1)");
    for query in ["error", "ERROR", "an Error (1)"] {
        assert!(t.find(query, Step::Nearest), "{query}");
    }
}
