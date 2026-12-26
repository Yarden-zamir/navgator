//! One newline-terminated JSON request and reply per Unix stream.
use crate::{item::ItemId, problem::Problem};
use serde::{Deserialize, Serialize};

/// Relative to Place::Cache.
pub const SOCKET: &str = "app.sock";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Request {
    Pick { query: String },
    Open { id: ItemId },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    Picked(String),
    Opened,
    Cancelled,
    Failed(Problem),
}
