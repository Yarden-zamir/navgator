//! Lists and commands as one line of text, and back.

/// `a, "b, c"` for a list of names.
pub fn join_list(all: &[String]) -> String {
    let quoted = all.iter().map(|text| {
        if text.contains([',', '"']) || text.trim() != text || text.is_empty() {
            format!("\"{}\"", text.replace('"', "\\\""))
        } else {
            text.clone()
        }
    });
    quoted.collect::<Vec<_>>().join(", ")
}

pub fn split_list(text: &str) -> Vec<String> {
    split(text, |ch| ch == ',', true)
}

/// A program and its arguments, as in a shell but without its magic.
pub fn join_words(all: &[String]) -> String {
    let quoted = all.iter().map(|text| {
        if text.is_empty() || text.contains([' ', '"', '\'', '\\']) {
            format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            text.clone()
        }
    });
    quoted.collect::<Vec<_>>().join(" ")
}

pub fn split_words(text: &str) -> Vec<String> {
    split(text, char::is_whitespace, false)
}

fn split(text: &str, ends: impl Fn(char) -> bool, trim: bool) -> Vec<String> {
    let mut all = Vec::new();
    let (mut part, mut quote, mut quoted) = (String::new(), None, false);
    let mut push = |part: &mut String, quoted: &mut bool| {
        let text = std::mem::take(part);
        let text = if trim && !*quoted {
            text.trim().to_string()
        } else {
            text
        };
        if !text.is_empty() || *quoted {
            all.push(text);
        }
        *quoted = false;
    };
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match (ch, quote) {
            ('\\', Some('"')) => part.extend(chars.next()),
            (ch, Some(open)) if ch == open => quote = None,
            (ch, Some(_)) => part.push(ch),
            ('"' | '\'', None) if part.trim().is_empty() => {
                part.clear();
                (quote, quoted) = (Some(ch), true);
            }
            (ch, None) if ends(ch) => push(&mut part, &mut quoted),
            // Between the closing quote and the comma.
            (ch, None) if trim && quoted && ch.is_whitespace() => {}
            (ch, None) => part.push(ch),
        }
    }
    push(&mut part, &mut quoted);
    all
}

/// "3 repos", "1 repo", "2 branches".
pub fn count(number: usize, word: &str) -> String {
    if number == 1 {
        return format!("1 {word}");
    }
    let many = if word.ends_with(['s', 'x']) || word.ends_with("ch") {
        format!("{word}es")
    } else if word.ends_with('y') && !["ay", "ey", "oy"].iter().any(|end| word.ends_with(end)) {
        format!("{}ies", &word[..word.len() - 1])
    } else {
        format!("{word}s")
    };
    format!("{number} {many}")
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

/// `Run the tests` as an id: `run-the-tests`.
pub fn slug(text: &str) -> String {
    let lower = text.to_lowercase();
    let words = lower
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_commands_come_back() {
        for all in [
            vec!["mine", "starred"],
            vec!["a, b", "say \"x\"", " c"],
            vec![],
        ] {
            let all = all.into_iter().map(str::to_string).collect::<Vec<_>>();
            assert_eq!(split_list(&join_list(&all)), all);
        }
        for all in [
            vec!["code", "{path}"],
            vec!["sh", "-c", "echo \"it's\" \\n", ""],
        ] {
            let all = all.into_iter().map(str::to_string).collect::<Vec<_>>();
            assert_eq!(split_words(&join_words(&all)), all);
        }
        assert_eq!(split_list(" a ,, b,"), ["a", "b"]);
        assert_eq!(
            split_words("open -a 'Visual Studio Code'  {path}"),
            ["open", "-a", "Visual Studio Code", "{path}"]
        );
    }

    #[test]
    fn numbers_have_words() {
        assert_eq!(count(1, "branch"), "1 branch");
        assert_eq!(count(2, "branch"), "2 branches");
        assert_eq!(count(0, "repo"), "0 repos");
        assert_eq!(count(2, "library"), "2 libraries");
        assert_eq!(count(2, "key"), "2 keys");
        assert_eq!(bytes(2_440_000), "2.4 MB");
        assert_eq!(slug("Run the tests!"), "run-the-tests");
    }
}
