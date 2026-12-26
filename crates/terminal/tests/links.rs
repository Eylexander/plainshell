use plainshell_terminal::{Cell, Link, Scroll, Size, Terminal};

fn terminal(cols: u16, output: &str) -> Terminal {
    let (terminal, mut feeder) = Terminal::new(Size { cols, rows: 4 }, |_| ());
    feeder.feed(output.as_bytes());
    terminal
}

fn link(t: &Terminal, row: u16, col: u16) -> Option<Link> {
    t.link_at(Cell { row, col })
}

/// The address at the first `@` of a line, which is not part of the output itself.
fn address(line: &str) -> Option<String> {
    let col = line.chars().position(|c| c == '@').unwrap();
    let t = terminal(120, &line.replacen('@', "", 1));
    Some(link(&t, 0, col as u16)?.address)
}

#[test]
fn an_address_is_a_link_from_its_start_to_its_end() {
    let t = terminal(80, "see https://example.org/a?b=c#d now");
    for col in [4, 15, 30] {
        let link = link(&t, 0, col).unwrap();
        assert_eq!(link.address, "https://example.org/a?b=c#d");
        let area = link.areas[0];
        assert_eq!((area.row, area.col, area.cells), (0, 4, 27));
        assert_eq!(link.areas.len(), 1);
    }
    for col in [0, 3, 31, 33, 70] {
        assert_eq!(link(&t, 0, col), None, "{col}");
    }
    assert_eq!(link(&t, 2, 5), None);
}

#[test]
fn what_surrounds_an_address_is_not_part_of_it() {
    for (line, expected) in [
        ("Open http://a.o@rg/x.", "http://a.org/x"),
        ("(see https://a.o@rg/x)", "https://a.org/x"),
        ("[docs](https://a.o@rg/x), and", "https://a.org/x"),
        ("https://a.org/x_(@y)!", "https://a.org/x_(y)"),
        ("\"https://a.o@rg\"", "https://a.org"),
        ("'https://a.o@rg',", "https://a.org"),
        ("<https://a.o@rg>", "https://a.org"),
        ("url=https://a.o@rg:8443/;", "https://a.org:8443/"),
        ("(http://a.org),(http://b@.org)", "http://b.org"),
        ("│https://a.o@rg│", "https://a.org"),
        ("http://[::1]:80@80/", "http://[::1]:8080/"),
        ("HTTPS://A.o@rg", "HTTPS://A.org"),
        ("https://a.org/caf@é", "https://a.org/café"),
    ] {
        assert_eq!(address(line).as_deref(), Some(expected), "{line}");
    }
}

#[test]
fn only_web_addresses_are_links() {
    for line in [
        "file:///etc/pas@swd",
        "ssh://a.o@rg/",
        "javascript:al@ert(1)",
        "https:@//",
        "http://@.",
        "a.o@rg/x",
    ] {
        assert_eq!(address(line), None, "{line}");
    }
}

#[test]
fn a_wrapped_address_is_one_link() {
    let t = terminal(10, "ab https://example.org/x yz");
    for (row, col) in [(0, 3), (1, 0), (2, 3)] {
        let link = link(&t, row, col).unwrap();
        assert_eq!(link.address, "https://example.org/x");
        let areas: Vec<_> = link.areas.iter().map(|a| (a.row, a.col, a.cells)).collect();
        assert_eq!(areas, [(0, 3, 7), (1, 0, 10), (2, 0, 4)]);
    }
    assert_eq!(link(&t, 2, 5), None);
    // Lines that the program ended itself do not belong together.
    let t = terminal(20, "https://example.org/\r\nnext");
    assert_eq!(link(&t, 0, 1).unwrap().address, "https://example.org/");
    assert_eq!(link(&t, 1, 1), None);
}

#[test]
fn links_are_found_in_the_history() {
    let t = terminal(40, "https://old.org\r\n1\r\n2\r\n3\r\n4");
    assert_eq!(link(&t, 0, 1), None);
    t.scroll(Scroll::Top);
    assert_eq!(link(&t, 0, 1).unwrap().address, "https://old.org");
}

#[test]
fn a_program_can_give_text_an_address() {
    let marked = |address: &str| {
        let t = terminal(
            40,
            &format!("a \x1b]8;;{address}\x1b\\the docs\x1b]8;;\x1b\\ b"),
        );
        (link(&t, 0, 0), link(&t, 0, 5), link(&t, 0, 10))
    };
    let (before, on, after) = marked("https://a.org/x");
    let on = on.unwrap();
    assert_eq!(on.address, "https://a.org/x");
    assert_eq!((on.areas[0].col, on.areas[0].cells), (2, 8));
    assert_eq!((before, after), (None, None));

    for refused in [
        "file:///C:/Windows/System32/calc.exe",
        "javascript:alert(1)",
        "ms-settings:",
        "https://a.org/\u{202e}x",
        "https://a.org/ b",
        "https://a.org/\"b",
        "https://",
    ] {
        assert_eq!(marked(refused).1, None, "{refused}");
    }
}
