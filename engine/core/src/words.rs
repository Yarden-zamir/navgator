//! Words that programs and people read.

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

/// One word for a shell, whatever is in it.
pub fn for_shell(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_words() {
        for (number, word, text) in [
            (1, "branch", "1 branch"),
            (2, "branch", "2 branches"),
            (0, "repo", "0 repos"),
            (2, "library", "2 libraries"),
            (2, "day", "2 days"),
            (3, "running part", "3 running parts"),
        ] {
            assert_eq!(count(number, word), text);
        }
        assert_eq!(for_shell("it's $HOME"), r"'it'\''s $HOME'");
    }
}
