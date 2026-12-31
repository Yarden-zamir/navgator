//! What others wrote, such as a name or a message, on its way to a terminal.
//! There a control character is a command.

/// For a person, in one line.
pub fn line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// For a person, in as many lines as it has.
pub fn lines(text: &str) -> String {
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// JSON for a program, which reads the same letters. JSON itself leaves some of
/// the control characters as they are.
pub fn json(text: &str) -> String {
    let safe = text.chars().map(|sign| match sign.is_control() {
        true => format!("\\u{:04x}", u32::from(sign)),
        false => sign.to_string(),
    });
    safe.collect()
}
