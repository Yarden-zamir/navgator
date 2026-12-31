//! When a search goes beyond the lists, and with which words.

// spec: docs/specs/search.md

use super::Host;
use crate::query::{Key, Query, Test};
use std::sync::Arc;

/// So many results need no others from the sources.
const ENOUGH: usize = 8;
/// Fewer letters say too little.
const SHORTEST: usize = 3;

impl Host {
    /// Ask the sources for more of what the user typed. `here` is how much of it
    /// the lists hold.
    pub fn look_beyond(self: &Arc<Self>, text: &str, here: usize) {
        let query = Query::parse(text);
        // What a plugin looks up only now is a question of its own. The rest of
        // the words would lead others astray.
        let mut parts = query.terms.iter().map(ToString::to_string);
        if let Some(part) = parts.find(|part| self.is_on_request(part)) {
            return self.search_in(&part, true);
        }
        let text = if says_enough(&query) { text } else { "" };
        self.search_in(text, here < ENOUGH);
    }

    /// Some plugin looks this up only when asked.
    fn is_on_request(&self, part: &str) -> bool {
        let plugins = self.all_plugins();
        let mut parts = plugins.iter().flat_map(|(info, _)| &info.on_request);
        parts.any(|one| one == part)
    }
}

fn says_enough(query: &Query) -> bool {
    // An owner is enough: the sources know what else they have. So is a source:
    // `in:emoji` shows all of them.
    let names_a_place = query
        .terms
        .iter()
        .any(|term| !term.not && matches!(term.test, Test::Says { key: Key::Above | Key::In, .. }));
    names_a_place || query.words().collect::<Vec<_>>().join(" ").chars().count() >= SHORTEST
}
