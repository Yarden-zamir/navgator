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

/// A program and its arguments, with the quotes of a shell but without its
/// magic: a backslash and a dollar are what they are.
pub fn split_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    // `Some` once a word began, so that "" counts as an empty one.
    let mut word: Option<String> = None;
    let mut quote = None;
    for ch in text.chars() {
        match quote {
            Some(open) if ch == open => quote = None,
            Some(_) => word.get_or_insert_default().push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                word.get_or_insert_default();
            }
            None if ch.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_default().push(ch),
        }
    }
    words.extend(word);
    words
}

/// `Run the tests` as an id: `run-the-tests`.
pub fn slug(text: &str) -> String {
    let lower = text.to_lowercase();
    let words = lower.split(|ch: char| !ch.is_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join("-")
}
