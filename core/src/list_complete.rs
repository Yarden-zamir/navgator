//! What can follow in the search box, and which of its filters are finished.

use crate::{
    catalog::{Catalog, Entry},
    query::{self, places, quoted, split_key, Test},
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
    let last = value.rfind('|').filter(|_| key.ends_with(':')).map_or(0, |at| at + 1);
    let (kept, needle) = value.split_at(last);

    let mut counts = BTreeMap::<&str, usize>::new();
    for entry in &catalog.entries {
        let mut seen = HashSet::new();
        for value in values(entry, key) {
            if !value.is_empty() && seen.insert(value.to_lowercase()) {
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

/// What an entry says about a key.
fn values<'a>(entry: &'a Entry, key: &str) -> Vec<&'a str> {
    let item = &entry.item;
    let owner = item.prefix.iter().map(|prefix| prefix.trim_end_matches('/'));
    match key {
        "#" => item.tags.iter().map(String::as_str).collect(),
        "@" => entry.above.iter().map(String::as_str).chain(owner).collect(),
        "is:" => item.flags.iter().map(String::as_str).collect(),
        "in:" => entry.sources.iter().map(String::as_str).collect(),
        "kind:" => vec![&item.kind],
        "has:" => item.fact("files").map_or(Vec::new(), |files| files.split('\n').collect()),
        fact => item.fact(fact.trim_end_matches(':')).into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::{build, Marks},
        item::{kind, Item, ItemId},
    };

    fn catalog() -> Catalog {
        let mut a = Item::new(ItemId::path("/code/acorn/tidepool"), kind::REPO, "tidepool");
        a.prefix = Some("acorn/".to_string());
        a.tags = vec!["maps".to_string(), "lang/rust".to_string()];
        a.flags.insert("dirty".to_string());
        a.flags.insert("local".to_string());
        a.facts.insert("lang".to_string(), "Rust".to_string());
        a.facts.insert("files".to_string(), "Cargo.toml\nREADME.md".to_string());

        let mut b = Item::new(ItemId::path("/code/acorn/lantern"), kind::REPO, "lantern");
        b.prefix = Some("acorn/".to_string());
        b.tags = vec!["web".to_string()];
        b.flags.insert("local".to_string());
        b.facts.insert("lang".to_string(), "TypeScript".to_string());

        let mut c = Item::new(ItemId::path("/code/ferry/ferry-times"), kind::REPO, "ferry-times");
        c.prefix = Some("ferry/".to_string());
        c.tags = vec!["lang/rust".to_string()];
        c.flags.insert("local".to_string());
        c.facts.insert("lang".to_string(), "Rust".to_string());

        build([("code", &a), ("code", &b), ("github", &c)], &Marks::new(), &[], 0)
    }

    #[test]
    fn completes_tags_scopes_flags_sources_kinds_and_facts_with_counts() {
        let cat = catalog();

        let tags = complete(&cat, "#", 1);
        assert_eq!(tags[0].text, "#lang/rust");
        assert_eq!(tags[0].about, "2 items");
        assert_eq!(tags[0].range, 0..1);

        let scopes = complete(&cat, "@", 1);
        assert_eq!(scopes[0].text, "@acorn");
        assert_eq!(scopes[0].about, "2 items");

        let flags = complete(&cat, "is:d", 4);
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].text, "is:dirty");
        assert_eq!(flags[0].about, "1 item");

        let sources = complete(&cat, "in:", 3);
        assert_eq!(sources[0].text, "in:code");
        assert_eq!(sources[0].about, "2 items");

        let kinds = complete(&cat, "kind:", 5);
        assert_eq!(kinds[0].text, "kind:repo");
        assert_eq!(kinds[0].about, "3 items");

        let langs = complete(&cat, "lang:r", 6);
        assert_eq!(langs[0].text, "lang:Rust");
        assert_eq!(langs[0].about, "2 items");

        let multi = complete(&cat, "lang:Rust|t", 11);
        assert_eq!(multi[0].text, "lang:Rust|TypeScript");

        let neg = complete(&cat, "!is:d", 5);
        assert_eq!(neg[0].text, "!is:dirty");

        let files = complete(&cat, "has:c", 5);
        assert_eq!(files[0].text, "has:Cargo.toml");
    }

    #[test]
    fn a_filter_is_finished_with_a_space() {
        assert_eq!(chips("@acorn !#old lang:rust tide in: \"two w\" #wip"), [0..6, 7..12, 13..22]);
    }

    #[test]
    fn a_value_with_spaces_stays_one_filter() {
        let mut item = Item::new(ItemId::path("/code/reef"), kind::REPO, "reef");
        item.facts.insert("lang".to_string(), "Jupyter Notebook".to_string());
        let cat = build([("My Projects", &item)], &Marks::new(), &[], 0);
        for (typed, text) in [
            ("in:My", "in:\"My Projects\""),
            ("!lang:jup", "!lang:\"Jupyter Notebook\""),
            ("lang:Rust|jup", "lang:\"Rust|Jupyter Notebook\""),
            ("lang:\"Visual Basic|jup", "lang:\"Visual Basic|Jupyter Notebook\""),
        ] {
            let found = complete(&cat, typed, typed.len());
            assert_eq!(found[0].text, text);
            let query = crate::query::Query::parse(text);
            assert_eq!(query.terms.len(), 1);
            assert_eq!(query.to_string(), text);
        }
    }
}
