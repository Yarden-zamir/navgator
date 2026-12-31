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
    let last = value.rfind('|').filter(|_| key.ends_with(':')).map_or(0, |at| at + 1);
    let (kept, needle) = value.split_at(last);

    let mut counts = BTreeMap::<&str, usize>::new();
    for entry in &catalog.entries {
        let mut seen = HashSet::new();
        for value in says(&entry.item, key) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::{build, Marks},
        item::{kind, Item, ItemId},
        query::Query,
    };

    // spec: docs/specs/search.md#2,8
    #[test]
    fn each_key_completes_with_counts() {
        let repo = |name: &str, owner: &str, tags: &[&str], lang: &str| {
            let mut item = Item::new(ItemId::new(name), kind::REPO, name);
            item.prefix = Some(owner.to_string());
            item.tags = tags.iter().map(ToString::to_string).collect();
            item.flags.insert("local".to_string());
            item.facts.insert("lang".to_string(), lang.to_string());
            item.facts.insert("files".to_string(), "Cargo.toml\nREADME.md".to_string());
            item
        };
        let mut items = [
            repo("tidepool", "acorn/", &["maps", "lang/rust"], "Rust"),
            repo("lantern", "acorn/", &["web"], "TypeScript"),
            repo("ferry-times", "ferry/", &["lang/rust"], "Jupyter Notebook"),
        ];
        items[0].flags.insert("dirty".to_string());
        let sources = ["My Projects", "My Projects", "github"];
        let catalog = build(sources.into_iter().zip(&items), &Marks::new(), &[], 0);
        for (typed, text, about) in [
            ("#", "#lang/rust", "2 items"),
            ("@", "@acorn", "2 items"),
            ("is:d", "is:dirty", "1 item"),
            ("!is:d", "!is:dirty", "1 item"),
            ("kind:", "kind:repo", "3 items"),
            ("has:c", "has:Cargo.toml", "3 items"),
            ("files:c", "files:Cargo.toml", "3 items"),
            ("lang:ru", "lang:Rust", "1 item"),
            ("lang:Rust|t", "lang:Rust|TypeScript", "1 item"),
            // A value with spaces stays one filter.
            ("in:", "in:\"My Projects\"", "2 items"),
            ("lang:Rust|jup", "lang:\"Rust|Jupyter Notebook\"", "1 item"),
            ("lang:\"Visual Basic|jup", "lang:\"Visual Basic|Jupyter Notebook\"", "1 item"),
        ] {
            let found = &complete(&catalog, &format!("x {typed} y"), 2 + typed.len())[0];
            assert_eq!((found.text.as_str(), found.about.as_str()), (text, about), "{typed}");
            assert_eq!(found.range.start, 2);
            assert_eq!(Query::parse(text).to_string(), text);
        }
        assert!(complete(&catalog, "tide", 4).is_empty());
    }

    // spec: docs/specs/search.md#8
    #[test]
    fn a_whole_text_is_no_suggestion() {
        let clip = |id: &str, holds: &str| {
            let mut item = Item::new(ItemId::new(id), kind::CLIP, id);
            item.facts.insert("holds".to_string(), holds.to_string());
            item
        };
        let long = "tide ".repeat(40);
        let items = [clip("a", "low\ntide"), clip("b", &long), clip("c", "moon")];
        let catalog =
            build(items.iter().map(|item| ("clipboard", item)), &Marks::default(), &[], 0);
        let found = complete(&catalog, "holds:", 6);
        let texts = found.iter().map(|one| one.text.as_str()).collect::<Vec<_>>();
        assert_eq!(texts, ["holds:moon"]);
    }

    // spec: docs/specs/search.md#7
    #[test]
    fn a_filter_is_finished_with_a_space() {
        let text = "@acorn !#old lang:rust tide in: \"two w\" #wip";
        assert_eq!(chips(text), [0..6, 7..12, 13..22]);
    }
}
