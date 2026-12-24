//! Output of a command as plain text, for showing without a terminal.

use alacritty_terminal::vte::{Parser, Perform};

/// Collects text and leaves out everything that would control a terminal.
pub struct PlainText {
    parser: Parser,
    sheet: Sheet,
}

struct Sheet {
    text: String,
    /// Where the last line starts.
    line: usize,
    /// Whether the next character starts that line again, as progress bars do.
    returned: bool,
    limit: usize,
    cut: bool,
}

impl PlainText {
    /// Keeps at least the last `limit` bytes, and never more than twice that.
    pub fn new(limit: usize) -> Self {
        Self {
            parser: Parser::new(),
            sheet: Sheet {
                text: String::new(),
                line: 0,
                returned: false,
                limit,
                cut: false,
            },
        }
    }

    pub fn write(&mut self, bytes: &[u8]) {
        // Pieces, so that one large write cannot go far over the limit.
        for piece in bytes.chunks(self.sheet.limit.div_ceil(4).max(1)) {
            self.parser.advance(&mut self.sheet, piece);
            self.sheet.shorten();
        }
    }

    pub fn text(&self) -> &str {
        &self.sheet.text
    }

    /// Whether the start is missing because there was too much.
    pub fn is_cut(&self) -> bool {
        self.sheet.cut
    }
}

impl Sheet {
    fn push(&mut self, c: char) {
        if self.returned {
            self.text.truncate(self.line);
            self.returned = false;
        }
        self.text.push(c);
    }

    fn shorten(&mut self) {
        // Doing this rarely keeps it cheap.
        if self.text.len() <= self.limit + self.limit / 2 {
            return;
        }
        let mut start = self.text.len() - self.limit;
        while !self.text.is_char_boundary(start) {
            start -= 1;
        }
        // Starts with a whole line, unless that would lose much more.
        let before = &self.text[..start];
        if let Some(end) = before
            .rfind('\n')
            .filter(|end| start - end < self.limit / 4)
        {
            start = end + 1;
        }
        self.text.drain(..start);
        self.line = self.line.saturating_sub(start);
        self.cut = true;
    }
}

impl Perform for Sheet {
    fn print(&mut self, c: char) {
        if !c.is_control() {
            self.push(c);
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            b'\n' => {
                self.returned = false;
                self.text.push('\n');
                self.line = self.text.len();
            }
            b'\r' => self.returned = true,
            b'\t' => self.push('\t'),
            // Backspace, which spinners and old manual pages use.
            8 if self.text.len() > self.line => {
                self.text.pop();
            }
            _ => {}
        }
    }
}
