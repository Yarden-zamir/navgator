//! Lists and commands as one line of text, and back.

pub use navgator_core::words::{count, slug, split_words};

/// `a, "b, c"` for a list of names.
pub fn join_list(all: &[String]) -> String {
    let quoted = all.iter().map(|text| {
        if text.contains([',', '"']) || text.trim() != text || text.is_empty() {
            format!("\"{}\"", text.replace('\\', r"\\").replace('"', r#"\""#))
        } else {
            text.clone()
        }
    });
    quoted.collect::<Vec<_>>().join(", ")
}

pub fn split_list(text: &str) -> Vec<String> {
    let mut all = Vec::new();
    let (mut part, mut open, mut quoted) = (String::new(), false, false);
    let mut chars = text.chars().chain([',']);
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if open => part.extend(chars.next()),
            '"' if open => open = false,
            '"' if part.trim().is_empty() => {
                part.clear();
                (open, quoted) = (true, true);
            }
            ',' if !open => {
                let text = std::mem::take(&mut part);
                if quoted {
                    all.push(text);
                } else if !text.trim().is_empty() {
                    all.push(text.trim().to_string());
                }
                quoted = false;
            }
            // Between the closing quote and the comma.
            ch if quoted && !open && ch.is_whitespace() => {}
            ch => part.push(ch),
        }
    }
    all
}

/// The text that [`split_words`] reads back as the same program and arguments.
pub fn join_words(all: &[String]) -> String {
    let quoted = all.iter().map(|text| {
        let plain = !text.contains(|ch: char| ch.is_whitespace() || ch == '"' || ch == '\'');
        if plain && !text.is_empty() {
            text.clone()
        } else if !text.contains('"') {
            format!("\"{text}\"")
        } else {
            // A single quote inside gets double quotes of its own.
            format!("'{}'", text.replace('\'', "'\"'\"'"))
        }
    });
    quoted.collect::<Vec<_>>().join(" ")
}

/// `2.4 MB`.
pub fn bytes(size: u64) -> String {
    match size {
        ..1_000 => count(size as usize, "byte"),
        1_000..1_000_000 => format!("{} KB", size / 1_000),
        1_000_000..1_000_000_000 => format!("{:.1} MB", size as f64 / 1e6),
        _ => format!("{:.1} GB", size as f64 / 1e9),
    }
}

/// What a text says first, in one sentence, and how that works: what stands in
/// brackets and all that follows.
pub fn plain(text: &str) -> (String, String) {
    let (mut first, mut inside) = (String::new(), Vec::<String>::new());
    let (mut depth, mut quoted, mut end) = (0, false, text.len());
    let mut chars = text.char_indices().peekable();
    while let Some((at, sign)) = chars.next() {
        let next = chars.peek().map(|(_, next)| *next);
        match sign {
            '\n' => {
                end = at;
                break;
            }
            '"' => quoted = !quoted,
            '(' if !quoted => {
                depth += 1;
                if depth == 1 {
                    first.truncate(first.trim_end().len());
                    inside.push(String::new());
                    continue;
                }
            }
            ')' if depth > 0 && !quoted => {
                depth -= 1;
                if depth == 0 {
                    continue;
                }
            }
            '.' if depth == 0 && !quoted && matches!(next, None | Some(' ' | '\n')) => {
                end = at + 1;
                break;
            }
            _ => {}
        }
        match inside.last_mut() {
            Some(inside) if depth > 0 => inside.push(sign),
            _ => first.push(sign),
        }
    }
    if first.trim().is_empty() {
        return (text.to_string(), String::new());
    }
    let mut how = inside.join("; ");
    let rest = text[end..].trim();
    if !how.is_empty() && !rest.is_empty() {
        how.push_str(if rest.contains('\n') { ".\n" } else { ". " });
    }
    (first, how + rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dice::cases;

    #[test]
    fn what_the_form_shows_reads_back_the_same() {
        cases(2_000, |dice| {
            let all = dice.some(4, |dice| dice.text("ab ,\"'\\\n", 5));
            assert_eq!(split_list(&join_list(&all)), all);
            assert_eq!(split_words(&join_words(&all)), all);
        });
        assert_eq!(split_list(" a ,, b,"), ["a", "b"]);
        assert_eq!([2_440, 2_440_000].map(bytes), ["2 KB", "2.4 MB"]);
    }

    // spec: docs/specs/settings.md#24
    #[test]
    fn a_text_says_first_what_it_does() {
        for (text, first, how) in [
            ("Paste an emoji (the Unicode list)", "Paste an emoji", "the Unicode list"),
            (
                "Goes there (git add), such as ~/a.b. {repo} is it.",
                "Goes there, such as ~/a.b",
                "git add. {repo} is it.",
            ),
            (
                "How to make it.\nClone: Files.\nBare: None.",
                "How to make it",
                "Clone: Files.\nBare: None.",
            ),
            ("Apps, such as \"Zed (beta)\"", "Apps, such as \"Zed (beta)\"", ""),
            ("(only this)", "(only this)", ""),
            ("", "", ""),
        ] {
            assert_eq!(plain(text), (first.to_string(), how.to_string()));
        }
    }
}
