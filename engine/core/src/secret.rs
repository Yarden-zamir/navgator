//! A text that nobody may keep.

use serde::{Deserialize, Serialize};

/// It is a plain text for a plugin and in no log: only [`Secret::reveal`]
/// gives it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Secret")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::{Effect, Hand, Outcome, Step};
    use serde_json::json;

    // spec: docs/specs/clipboard.md#14
    #[test]
    fn a_secret_is_in_no_log_and_a_text_for_a_plugin() {
        let what = Hand::Secret(Secret::new("reef"));
        assert_eq!(serde_json::to_value(&what).unwrap(), json!({ "secret": "reef" }));
        assert_eq!(serde_json::from_value::<Hand>(json!({ "secret": "reef" })).unwrap(), what);
        let step = Step::Finished(Outcome::default().then(Effect::Hand { what, paste: true }));
        assert!(!format!("{step:?} {step:#?}").contains("reef"));
    }
}
