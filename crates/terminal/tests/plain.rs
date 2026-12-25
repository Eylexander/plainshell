use plainshell_terminal::PlainText;

fn plain(pieces: &[&[u8]]) -> String {
    let mut plain = PlainText::new(1000);
    for piece in pieces {
        plain.write(piece);
    }
    assert!(!plain.is_cut());
    plain.text().to_owned()
}

#[test]
fn text_and_line_ends_stay() {
    assert_eq!(plain(&[b"one\ntwo\r\n\n\tthree"]), "one\ntwo\n\n\tthree");
}

#[test]
fn pieces_can_end_anywhere() {
    let bytes = "caf\u{e9} \x1b[1;31mred\x1b[0m \u{1f980}\r\nnext".as_bytes();
    for at in 0..bytes.len() {
        let (start, end) = bytes.split_at(at);
        assert_eq!(plain(&[start, end]), "caf\u{e9} red \u{1f980}\nnext");
    }
}

#[test]
fn nothing_can_control_the_screen() {
    let titles = b"\x1b]0;title\x07a\x1b]52;c;aGk=\x1b\\b\x1bPq#0\x1b\\c";
    assert_eq!(plain(&[titles]), "abc");
    assert_eq!(plain(&[b"a\x1b[2J\x1b[Hb\x07\x00\x7fc\xc2\x9bd"]), "abcd");
    assert_eq!(plain(&[b"bad \xff byte"]), "bad \u{fffd} byte");
}

#[test]
fn progress_replaces_its_line() {
    assert_eq!(plain(&[b"top\n10%\r50%\r100%\ndone\r"]), "top\n100%\ndone");
    assert_eq!(plain(&[b"top\n\x08\x08x|\x08/\x08-"]), "top\nx-");
}

#[test]
fn only_the_end_of_much_text_is_kept() {
    let mut plain = PlainText::new(1000);
    for i in 0..10_000 {
        plain.write(format!("line {i}\n").as_bytes());
        assert!(plain.text().len() <= 2000);
    }
    assert!(plain.is_cut());
    let text = plain.text();
    assert!(text.len() >= 1000 && text.starts_with("line "), "{text}");
    assert!(text.ends_with("line 9998\nline 9999\n"));

    // One write, and one line without an end.
    let mut plain = PlainText::new(1000);
    plain.write("\u{e9}".repeat(100_000).as_bytes());
    assert!((1000..=2000).contains(&plain.text().len()));
    assert!(plain.text().chars().all(|c| c == '\u{e9}'));
    plain.write(b"\rnew");
    assert_eq!(plain.text(), "new");
}
