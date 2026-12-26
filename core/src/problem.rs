//! What went wrong, why, and what the user can do about it now.

use crate::plugin::Action;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    /// What did not happen, in the words of the user: "No remote branches".
    pub title: String,
    /// The reason, such as the message of the tool that failed. Never put a
    /// secret in here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    /// Ways out, best first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<Action>,
    /// Trying the same again can help, for example without a network.
    #[serde(default)]
    pub again: bool,
}

impl Problem {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            cause: None,
            fixes: Vec::new(),
            again: false,
        }
    }

    pub fn because(mut self, cause: impl fmt::Display) -> Self {
        let cause = cause.to_string();
        self.cause = Some(cause.trim().to_string()).filter(|cause| !cause.is_empty());
        self
    }

    pub fn fix(mut self, action: Action) -> Self {
        self.fixes.push(action);
        self
    }

    pub fn try_again(mut self) -> Self {
        self.again = true;
        self
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.title)?;
        match &self.cause {
            Some(cause) => write!(out, ": {cause}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for Problem {}
