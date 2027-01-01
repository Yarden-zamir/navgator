//! What can follow in the search box, and which of its filters are finished.

// spec: docs/specs/search.md

use crate::{
    catalog::{Catalog, Entry},
    query::{self, places, quoted, says, split_key, Key, Test},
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

/// Something that a search can ask about: what it starts with, its name and
/// some values that there are.
#[derive(Clone, Debug, PartialEq)]
pub struct Start {
    pub text: String,
    pub name: String,
    pub such: String,
}

/// What a search can ask about these items, for somebody who does not know how
/// it is written.
pub fn starts(catalog: &Catalog) -> Vec<Start> {
    /// More values than this are names and not kinds of something.
    const FEW: usize = 40;
    const FACTS: usize = 5;
    /// So many items are enough for examples, however many there are.
    const LOOKED: usize = 1000;
    let some = || catalog.entries.iter().step_by(catalog.entries.len() / LOOKED + 1);
    let mut facts = BTreeMap::<&str, (usize, HashSet<&str>)>::new();
    for (key, value) in some().flat_map(|entry| &entry.item.facts) {
        let (count, values) = facts.entry(key).or_default();
        *count += 1;
        values.insert(value);
    }
    let known = ["files", "view", "changed", "created", "opened", "recent"];
    facts.retain(|key, (_, values)| (2..=FEW).contains(&values.len()) && !known.contains(key));
    let mut facts = facts.into_iter().collect::<Vec<_>>();
    facts.sort_by_key(|(_, (count, _))| Reverse(*count));
    let facts = facts.into_iter().take(FACTS).map(|(key, _)| (format!("{key}:"), key));
    let own = [("is:", "state"), ("kind:", "kind"), ("#", "tag"), ("@", "inside of")];
    let own = own.into_iter().chain([("in:", "source"), ("changed:", "changed")]);
    let all = own.map(|(text, name)| (text.to_string(), name)).chain(facts);
    let all = all.filter_map(|(text, name)| {
        let (key, _) = split_key(&text)?;
        let such = match key {
            Key::Time(_) => "in the last day, over a year ago".to_string(),
            key => {
                let mut counts = count(some(), &key);
                if counts.is_empty() {
                    counts = count(catalog.entries.iter(), &key);
                }
                let mut all = counts.into_iter().collect::<Vec<_>>();
                all.sort_by_key(|(_, count)| Reverse(*count));
                all.into_iter().take(3).map(|(value, _)| value).collect::<Vec<_>>().join(", ")
            }
        };
        let name = name[..1].to_uppercase() + &name[1..];
        (!such.is_empty()).then_some(Start { text, name, such })
    });
    all.collect()
}

/// A longer value is a text, such as something copied, and nobody types it.
const LONGEST: usize = 80;

/// How many of these items say each value, such as each tag.
fn count<'a>(entries: impl Iterator<Item = &'a Entry>, key: &Key) -> BTreeMap<&'a str, usize> {
    let mut counts = BTreeMap::new();
    for entry in entries {
        let mut all = says(&entry.item, key);
        all.retain(|value| {
            !value.is_empty() && value.len() <= LONGEST && !value.contains(char::is_control)
        });
        // An item counts once, however it writes the value. Most have only a few,
        // and those need no copies to compare.
        let small = all.len() <= 4 && all.iter().all(|value| value.is_ascii());
        let twice = |at: usize| all[..at].iter().any(|one| one.eq_ignore_ascii_case(all[at]));
        if !small || (1..all.len()).any(twice) {
            let mut seen = HashSet::new();
            all.retain(|value| seen.insert(value.to_lowercase()));
        }
        for value in all {
            *counts.entry(value).or_default() += 1;
        }
    }
    counts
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
    if let Key::Time(_) = key {
        let ages = ["<1d", "<7d", "<30d", ">30d", ">90d", ">1y"].into_iter();
        let ages = ages.filter(|age| age.starts_with(value)).map(|age| {
            let text = format!("{start}{age}");
            let about = query::told(&text).pop().map(|(_, told)| told).unwrap_or_default();
            Completion { range: range.clone(), text, about }
        });
        return ages.collect();
    }
    // The quotes go around the whole value again.
    let value = value.replace('"', "");
    // Of a list such as `rust|go`, only the last one.
    let last = value.rfind('|').filter(|_| key.has_choices()).map_or(0, |at| at + 1);
    let (kept, needle) = value.split_at(last);

    let counts = count(catalog.entries.iter(), &key);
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
        item::{Item, ItemId},
        query::Query,
    };

    // spec: docs/specs/search.md#2,8
    #[test]
    fn each_key_completes_with_counts() {
        let repo = |name: &str, owner: &str, tags: &[&str], lang: &str| {
            let mut item = Item::new(ItemId::new(name), "repo", name);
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
            let mut item = Item::new(ItemId::new(id), "clip", id);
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

    // spec: docs/specs/forms.md#12
    #[test]
    fn a_search_can_be_picked_and_reads_in_plain_words() {
        let repo = |name: &str, lang: &str| {
            let mut item = Item::new(ItemId::new(name), "repo", name);
            item.facts.insert("lang".to_string(), lang.to_string());
            item.facts.insert("files".to_string(), name.to_string());
            item
        };
        let items = [repo("tide", "Rust"), repo("reef", "Go")];
        let catalog = build(items.iter().map(|item| ("code", item)), &Marks::new(), &[], 0);
        let all = starts(&catalog).into_iter().map(|one| format!("{}={}", one.name, one.such));
        let want = [
            "Kind=repo",
            "Source=code",
            "Changed=in the last day, over a year ago",
            "Lang=Go, Rust",
        ];
        assert_eq!(all.collect::<Vec<_>>(), want, "nothing that no item has");
        let text = "!is:archived lang:rust|go changed:>90d opened:<1w #maps stars:>5 tide";
        let told = query::told(text).into_iter().map(|(_, told)| told).collect::<Vec<_>>();
        assert_eq!(
            told.join(", "),
            "Not archived, Lang: rust or go, Changed over 90 days ago, Opened in the last week, \
             Tag maps, Stars: above 5, Says “tide”"
        );
    }

    // spec: docs/specs/search.md#7
    #[test]
    fn a_filter_is_finished_with_a_space() {
        let text = "@acorn !#old lang:rust tide in: \"two w\" #wip";
        assert_eq!(chips(text), [0..6, 7..12, 13..22]);
    }
}
