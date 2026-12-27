//! Colours for the prompt of a shell that sends none, as it often is for `root`.

use std::ops::Range;

use alacritty_terminal::vte::ansi::Rgb;

use crate::{Palette, Run, Style};

/// Gives plain prompts the colours that most systems use: green for the user and the server, and
/// blue for the folder. `plain` is the colour of text that has none of its own.
pub(crate) fn coloured(runs: Vec<Run>, plain: Rgb, palette: &Palette) -> Vec<Run> {
    let mut out = Vec::with_capacity(runs.len());
    for run in runs {
        let untouched = run.col == 0
            && !run.single
            && run.foreground == plain
            && run.background.is_none()
            && run.style == Style::default();
        // Here every character takes one cell.
        let text: Vec<char> = if untouched {
            run.text.chars().collect()
        } else {
            vec![]
        };
        let Some((who, folder)) = parts(&text) else {
            out.push(run);
            continue;
        };
        let (user, place) = (palette.text[2], palette.text[4]);
        for (part, foreground) in [
            (0..who.start, plain),
            (who.clone(), user),
            (who.end..folder.start, plain),
            (folder.clone(), place),
            (folder.end..text.len(), plain),
        ] {
            if !part.is_empty() {
                out.push(Run {
                    col: part.start as u16,
                    cells: part.len() as u16,
                    text: text[part].iter().collect(),
                    foreground,
                    ..run.clone()
                });
            }
        }
    }
    out
}

/// Where the user with the server, and the folder, are in `me@web:~$ ` or `[me@web ~]$ `.
fn parts(text: &[char]) -> Option<(Range<usize>, Range<usize>)> {
    let framed = text.first() == Some(&'[');
    let start = usize::from(framed);
    let name = |from: usize| {
        let rest = text[from..].iter();
        let len = rest
            .take_while(|c| c.is_ascii_alphanumeric() || "._-".contains(**c))
            .count();
        (len > 0).then_some(from + len)
    };
    let at = name(start)?;
    if text.get(at) != Some(&'@') {
        return None;
    }
    let who = start..name(at + 1)?;
    let folder = who.end + 1;
    // The end of the prompt, with a space after it unless it is the end of the line.
    let ends = |at: usize| {
        matches!(text.get(at), Some('$' | '#')) && matches!(text.get(at + 1), None | Some(' '))
    };
    let end = if framed {
        (text.get(who.end) == Some(&' ')).then_some(())?;
        (folder..text.len()).find(|i| text[*i] == ']' && ends(i + 1))?
    } else {
        let known = matches!(text.get(folder), Some('~' | '/'));
        (text.get(who.end) == Some(&':') && known).then_some(())?;
        (folder..text.len()).find(|i| ends(*i))?
    };
    (end > folder).then_some((who, folder..end))
}
