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
}
