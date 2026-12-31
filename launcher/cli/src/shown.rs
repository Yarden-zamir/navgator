//! What the command line prints. What others wrote, such as a name or a message,
//! comes with it, and in a terminal a control character is a command. So each
//! text says what it is.

use serde::Serialize;

pub struct Shown(String);

impl std::ops::Deref for Shown {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

/// Letter by letter: our own words, or a path that a shell goes to.
pub fn exact(text: impl Into<String>) -> Shown {
    Shown(text.into())
}

/// For a person, in one line.
pub fn line(text: &str) -> String {
    text.replace(char::is_control, " ")
}

/// For a person, in as many lines as it has.
pub fn lines(text: &str) -> Shown {
    Shown(text.split('\n').map(line).collect::<Vec<_>>().join("\n"))
}

/// JSON for a program, which reads the same letters. JSON itself leaves some of
/// the control characters as they are.
pub fn json(value: &impl Serialize) -> crate::Said {
    let text = serde_json::to_string(value)?;
    let safe = text.chars().map(|sign| match sign.is_control() {
        true => format!("\\u{:04x}", u32::from(sign)),
        false => sign.to_string(),
    });
    Ok(Some(Shown(safe.collect())))
}
