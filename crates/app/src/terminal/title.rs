//! The name that a program gives its window. It comes from the server, so it is never shown alone.

use gpui_kit::SharedString;

/// Longer ones do not fit anywhere.
const MAX_CHARS: usize = 80;

/// Makes a title fit to stand after the name of the server. `None` if nothing is left.
pub(super) fn clean(title: &str) -> Option<SharedString> {
    let spaces = |c: char| if c.is_whitespace() { ' ' } else { c };
    let title: String = title
        .chars()
        .map(spaces)
        .filter(|c| !disturbs(*c))
        .collect();
    let mut title = title.trim();
    // Most shells start with this, and the tab says already where it is.
    if let Some((place, rest)) = title.split_once(':')
        && place.contains('@')
        && !place.contains(' ')
    {
        title = rest.trim();
    }
    let short: String = title.chars().take(MAX_CHARS).collect();
    (!short.is_empty()).then(|| short.trim_end().to_owned().into())
}

/// Whether a character changes how the text around it looks.
fn disturbs(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
        || c == '\u{feff}'
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn a_title_fits_after_the_name_of_the_server() {
        for (title, shown) in [
            ("vim", "vim"),
            ("admin@web-1: ~/project", "~/project"),
            ("admin@web-1:/etc", "/etc"),
            ("  cargo\ttest\n--all ", "cargo test --all"),
            ("mail to a@b: hello", "mail to a@b: hello"),
            ("\u{202e}evil\u{0} \u{200b}name\u{1b}", "evil name"),
        ] {
            assert_eq!(clean(title).as_deref(), Some(shown), "{title:?}");
        }
        for nothing in ["", " \t", "admin@web-1:", "\u{200f}"] {
            assert_eq!(clean(nothing), None, "{nothing:?}");
        }
        assert_eq!(clean(&"é".repeat(5000)).unwrap().chars().count(), 80);
    }
}
