//! What the right button was pressed on. The shell knows what can be done with
//! it.

use navgator_core::{doc::Link, item::Item};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Spot {
    /// The selected item.
    Item,
    /// The list itself, where no item is.
    List,
    /// A finished filter of the search.
    Chip(String),
    Tag(String),
    /// A tab of the preview, by its key, and whether it is in the lower row.
    Tab {
        below: bool,
        key: String,
    },
    /// A row of the preview that leads somewhere, and its text.
    Link(Link, String, Arc<Item>),
    /// Something to copy, and what it is called.
    Text(String, &'static str),
    /// A website, by the address that it has now.
    Site(String),
}
