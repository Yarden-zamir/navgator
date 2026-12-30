//! One newline-terminated JSON request and reply per Unix stream.
use crate::{item::ItemId, problem::Problem};
use serde::{Deserialize, Serialize};

/// Relative to Place::Cache.
pub const SOCKET: &str = "app.sock";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Request {
    Pick {
        query: String,
    },
    Open {
        id: ItemId,
    },
    /// These move the panel and are answered with `Opened` at once.
    Show,
    Toggle,
    /// Show the panel with this search.
    Search {
        text: String,
    },
    Settings,
    Actions {
        path: Option<String>,
    },
    Create {
        recipe: Option<String>,
        path: Option<String>,
    },
    /// Create something near `path`, and wait until it is there. `Create` only
    /// opens the dialog.
    Make {
        text: String,
        path: Option<String>,
    },
    Quit,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    Picked(String),
    /// The path of what was made.
    Made(String),
    Opened,
    Cancelled,
    Failed(Problem),
}
