//! Small plugins: each brings a few things that one key does.

pub mod calculator;
pub mod commands;
pub mod dock;
pub mod emoji;
pub mod generator;
pub mod shortcuts;
pub mod system;
pub mod texts;

use navgator_core::{
    item::{kind::SHELF, Icon, Item, ItemId, Tier},
    plugin::{Action, Effect, Hand},
    problem::Problem,
    query::{Key, Query},
};

/// Something that Enter runs.
pub const COMMAND: &str = "command";
pub const COMMAND_SIGN: &str = "\u{f120}";

/// One that waits for a search. The list is for things to go to.
pub(crate) fn item(id: String, kind: &str, name: &str, sign: &str) -> Item {
    Item {
        icon: Icon::glyph(sign),
        aside: true,
        tier: Tier::Mine,
        ..Item::new(ItemId::new(id), kind, name)
    }
}

/// All that a plugin brings, on a shelf that says what that is.
pub(crate) fn shelf(
    id: &str,
    name: &str,
    icon: Option<Icon>,
    about: impl Into<String>,
    items: impl IntoIterator<Item = Item>,
) -> Vec<Item> {
    let shelf = Item { icon, about: Some(about.into()), ..Item::new(ItemId::new(id), SHELF, name) };
    let parent = Some(shelf.id.clone());
    let items = items.into_iter().map(|item| Item { parent: parent.clone(), ..item });
    std::iter::once(shelf).chain(items).collect()
}

/// What a search looks for, and whether it is for this plugin alone. Words in
/// quotes stay together.
pub(crate) fn asked(text: &str, plugin: &str) -> (Vec<String>, bool) {
    let query = Query::parse(text);
    let only = query.terms.iter().any(|term| !term.not && term.test.asks(&Key::In, plugin));
    let words = query.words().map(str::to_string);
    (words.collect(), only)
}

fn paste(text: impl Into<String>, paste: bool) -> Effect {
    Effect::Hand { what: Hand::Text(text.into()), paste }
}

/// Paste it, or only copy it.
pub(crate) fn hands(rank: i32) -> [Action; 2] {
    [
        Action::new("paste", "Paste", "\u{f0ea}").rank(rank),
        Action::new("copy", "Copy", "\u{f0c5}").rank(rank - 1),
    ]
}

pub(crate) fn unknown() -> Problem {
    Problem::new("This cannot be done with it")
}
