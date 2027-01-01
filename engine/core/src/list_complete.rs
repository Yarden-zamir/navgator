//! What can follow in the search box, and which of its filters are finished.

// spec: docs/specs/search.md

use crate::{
    catalog::Catalog,
    query::{self, places, quoted, says, split_key, Test},
    rank::{self, Fit},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashSet},
    ops::Range,
};

/// A way to go on with the text at the cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    /// Replace these bytes of the text.
    pub range: Range<usize>,
    pub text: String,
    /// Such as "12 items".
    pub about: String,
}

/// Where the finished filters are, such as `#maps`: the user has put a space
/// behind them.
pub fn chips(text: &str) -> Vec<Range<usize>> {
    let is_filter = |range: &Range<usize>| {
        let term = query::term(&text[range.clone()]);
        term.is_some_and(|term| !matches!(term.test, Test::Text { .. }))
    };
    let finished = places(text).into_iter().filter(|(_, finished)| *finished);
    finished.map(|(range, _)| range).filter(is_filter).collect()
}

/// A longer value is a text, such as something copied, and nobody types it.
const LONGEST: usize = 80;

/// What can follow at `cursor`: tags after `#`, places after `@`, and values
/// after `is:`, `in:`, `kind:`, `has:`, `lang:` and any fact. The best match
/// comes first.
pub fn complete(catalog: &Catalog, text: &str, cursor: usize) -> Vec<Completion> {
    let cursor = text.floor_char_boundary(cursor);
    let mut places = places(text).into_iter().map(|(range, _)| range);
    let Some(range) = places.find(|range| (range.start..=range.end).contains(&cursor)) else {
        return Vec::new();
    };
    let typed = &text[range.start..cursor];
    let term = typed.strip_prefix(['!', '-']).unwrap_or(typed);
    let Some((key, value)) = split_key(term) else {
        return Vec::new();
    };
    let start = &typed[..typed.len() - value.len()];
    // The quotes go around the whole value again.
    let value = value.replace('"', "");
    // Of a list such as `rust|go`, only the last one.
    let last = value.rfind('|').filter(|_| key.has_choices()).map_or(0, |at| at + 1);
    let (kept, needle) = value.split_at(last);

    let mut counts = BTreeMap::<&str, usize>::new();
    for entry in &catalog.entries {
        let mut seen = HashSet::new();
        for value in says(&entry.item, &key) {
            let fits =
                !value.is_empty() && value.len() <= LONGEST && !value.contains(char::is_control);
            if fits && seen.insert(value.to_lowercase()) {
                *counts.entry(value).or_default() += 1;
            }
        }
    }
    let found = counts.into_iter().filter_map(|(value, count)| {
        let score = match needle {
            "" => 0,
            needle => rank::find(needle, value, Fit::Loose)?.score,
        };
        Some((Reverse((score, count)), value.to_lowercase(), value))
    });
    let mut found = found.collect::<Vec<_>>();
    found.sort();
    let found = found.into_iter().map(|(Reverse((_, count)), _, value)| Completion {
        range: range.clone(),
        text: format!("{start}{}", quoted(&format!("{kept}{value}"))),
        about: format!("{count} item{}", if count == 1 { "" } else { "s" }),
    });
    found.collect()
}
