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
    item::{Icon, Item, ItemId, Tier},
    plugin::{Action, Batch, Effect, Hand, Outcome, Sink},
    problem::Problem,
    query::{Key, Query, Test},
};
use serde_json::{json, Value};

/// Something that Enter runs.
pub const COMMAND: &str = "command";
pub const COMMAND_SIGN: &str = "\u{f120}";

/// A source without options.
pub(crate) fn plain() -> Option<Value> {
    Some(json!({ "type": "object", "properties": {} }))
}

/// One that waits for a search. The list is for things to go to.
pub(crate) fn item(id: String, kind: &str, name: &str, sign: &str) -> Item {
    Item {
        icon: Icon::glyph(sign),
        aside: true,
        tier: Tier::Mine,
        ..Item::new(ItemId::new(id), kind, name)
    }
}

/// The words of a search, and whether it is for this plugin alone.
fn asked(text: &str, plugin: &str) -> (String, bool) {
    let query = Query::parse(text);
    let only = query.terms.iter().any(|term| !term.not && term.test.asks(&Key::In, plugin));
    let words = query.terms.iter().filter_map(|term| match &term.test {
        Test::Text { text, .. } if !term.not => Some(text.as_str()),
        _ => None,
    });
    (words.collect::<Vec<_>>().join(" "), only)
}

pub(crate) fn list(items: Vec<Item>, sink: &Sink<Batch>) {
    sink.put(Batch::Put(items));
    sink.put(Batch::Complete);
    sink.done(Ok(()));
}

pub(crate) fn found(items: Vec<Item>, sink: &Sink<Batch>) {
    sink.put(Batch::Put(items));
    sink.done(Ok(()));
}

fn paste(text: impl Into<String>, paste: bool) -> Outcome {
    Outcome::default().then(Effect::Hand { what: Hand::Text(text.into()), paste })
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
