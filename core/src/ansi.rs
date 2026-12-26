//! The colors of a terminal, as lines of a preview.

use crate::doc::{Span, Tone};

/// `None` when the text has no codes of a terminal.
pub fn lines(text: &str) -> Option<Vec<Vec<Span>>> {
    text.contains('\u{1b}').then(|| {
        let mut style = Span::default();
        let lines = text.lines().map(|line| spans(line, &mut style));
        lines.collect()
    })
}

/// `style` goes on from line to line, as in a terminal.
fn spans(line: &str, style: &mut Span) -> Vec<Span> {
    let mut spans = Vec::<Span>::new();
    let mut rest = line;
    let mut add = |text: &str, style: &Span| {
        let text = text.replace('\r', "");
        if !text.is_empty() {
            spans.push(Span {
                text,
                ..style.clone()
            });
        }
    };
    while let Some(start) = rest.find('\u{1b}') {
        add(&rest[..start], style);
        rest = &rest[start + 1..];
        if let Some(code) = rest.strip_prefix('[') {
            let Some(end) = code.find(|ch: char| ('@'..='~').contains(&ch)) else {
                return spans;
            };
            if code[end..].starts_with('m') {
                paint(&code[..end], style);
            }
            rest = &code[end + 1..];
        } else if let Some(title) = rest.strip_prefix(']') {
            // A title or a link: up to the bell or `ESC \`.
            let end = title.find(['\u{7}', '\u{1b}']).unwrap_or(title.len());
            let end = &title[end..];
            rest = end
                .strip_prefix('\u{7}')
                .or(end.strip_prefix("\u{1b}\\"))
                .unwrap_or(end);
        }
    }
    add(rest, style);
    spans
}

fn paint(codes: &str, style: &mut Span) {
    let mut codes = codes
        .split([';', ':'])
        .map(|code| code.parse::<u16>().unwrap_or(0));
    while let Some(code) = codes.next() {
        match code {
            0 => *style = Span::default(),
            1 => style.bold = true,
            2 => style.tone = Tone::Quiet,
            22 => style.bold = false,
            39 => style.tone = Tone::Plain,
            30..=37 => style.tone = tone(code - 30),
            90..=97 => style.tone = tone(code - 90 + 8),
            38 | 48 => {
                // Eight bits, or red, green and blue.
                let color = match codes.next() {
                    Some(5) => codes.next(),
                    _ => {
                        codes.by_ref().take(3).for_each(drop);
                        None
                    }
                };
                if let (38, Some(color @ 0..=15)) = (code, color) {
                    style.tone = tone(color);
                }
            }
            _ => {}
        }
    }
}

fn tone(color: u16) -> Tone {
    match color % 8 {
        1 => Tone::Red,
        2 => Tone::Green,
        3 => Tone::Yellow,
        4 => Tone::Blue,
        5 => Tone::Purple,
        6 => Tone::Cyan,
        _ if color == 8 => Tone::Quiet,
        // Black and white are the color of the text in one theme each.
        _ => Tone::Plain,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_become_tones() {
        assert_eq!(lines("plain"), None);
        let text = "\u{1b}[1;33mabc\u{1b}[m def\u{1b}[38;5;2m\nok\u{1b}[0m \u{1b}]8;;http://x\u{7}link\u{1b}]8;;\u{7}\u{1b}[2K";
        let lines = lines(text).expect("colors");
        let show = |line: &Vec<Span>| {
            let spans = line.iter();
            spans
                .map(|span| (span.text.clone(), span.tone, span.bold))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            show(&lines[0]),
            [
                ("abc".to_string(), Tone::Yellow, true),
                (" def".to_string(), Tone::Plain, false)
            ]
        );
        assert_eq!(
            show(&lines[1]),
            [
                ("ok".to_string(), Tone::Green, false),
                (" ".to_string(), Tone::Plain, false),
                ("link".to_string(), Tone::Plain, false)
            ]
        );
    }
}
