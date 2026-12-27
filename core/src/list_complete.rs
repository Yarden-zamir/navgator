//! Autocomplete suggestions and finished-chip detection for the search box.

use crate::{catalog::Catalog, query::quoted, rank};
use std::{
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

/// The kind of a finished filter chip in the search text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChipKind {
    Below,
    Tag,
    Is,
    Kind,
    In,
    Has,
    Fact(String),
}

/// A finished structured filter token in the search box (followed by whitespace).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    /// Exact byte range in the input text.
    pub range: Range<usize>,
    pub not: bool,
    pub kind: ChipKind,
    pub value: String,
}

/// Find the finished structured filter chips in `text`.
///
/// A token counts as a finished chip only when it is a valid structured filter
/// (`@`, `#`, `is:`, `kind:`, `in:`, `has:`, `<fact>:`) and is followed by
/// whitespace so the user has committed it with Space or Tab.
pub fn chips(text: &str) -> Vec<Chip> {
    let mut out = Vec::new();
    for (range, finished) in scan_tokens(text) {
        if !finished {
            continue;
        }
        let raw = &text[range.clone()];
        if let Some(chip) = parse_chip(raw, range) {
            out.push(chip);
        }
    }
    out
}

/// What can follow at `cursor`: tags after `#`, places after `@`, values after
/// `is:`, `in:`, `kind:`, `has:`, `lang:` and any fact, with item counts, best
/// match first.
pub fn complete(catalog: &Catalog, text: &str, cursor: usize) -> Vec<Completion> {
    let cursor = clamp_char_boundary(text, cursor);
    let Some(token_range) = token_at(text, cursor) else {
        return Vec::new();
    };
    let raw = &text[token_range.start..cursor];
    if raw.is_empty() {
        return Vec::new();
    }

    let (neg, body) = match raw.strip_prefix(['!', '-']) {
        Some(rest) if !rest.is_empty() => (&raw[..1], rest),
        _ => ("", raw),
    };

    let (prefix, kept, needle, counts) = if let Some(rest) = body.strip_prefix('#') {
        (
            "#".to_string(),
            String::new(),
            strip_quotes(rest),
            collect_tags(catalog),
        )
    } else if let Some(rest) = body.strip_prefix('@') {
        (
            "@".to_string(),
            String::new(),
            strip_quotes(rest),
            collect_scopes(catalog),
        )
    } else if let Some((key, rest)) = body
        .split_once(':')
        .filter(|(k, _)| !k.is_empty() && k.chars().all(|ch| ch.is_ascii_lowercase()))
    {
        // Support multi-value `|` lists: complete only the segment after the last `|`.
        let (kept, needle) = match rest.rsplit_once('|') {
            // The quotes go around the whole list again.
            Some((head, tail)) => (format!("{}|", head.replace('"', "")), strip_quotes(tail)),
            None => (String::new(), strip_quotes(rest)),
        };
        let counts = match key {
            "is" => collect_flags(catalog),
            "in" => collect_sources(catalog),
            "kind" => collect_kinds(catalog),
            "has" => collect_files(catalog),
            _ => collect_fact(catalog, key),
        };
        (format!("{key}:"), kept, needle, counts)
    } else {
        return Vec::new();
    };

    let prefix = format!("{neg}{prefix}");
    rank_completions(token_range, &prefix, &kept, needle, counts)
}

fn rank_completions(
    range: Range<usize>,
    prefix: &str,
    kept: &str,
    needle: &str,
    counts: BTreeMap<String, usize>,
) -> Vec<Completion> {
    let mut scored: Vec<(i32, usize, String)> = Vec::new();
    for (value, count) in counts {
        if count == 0 {
            continue;
        }
        let match_score = if needle.is_empty() {
            0
        } else if let Some(found) = rank::fuzzy(needle, &value) {
            found.score
        } else {
            continue;
        };
        scored.push((match_score, count, value));
    }

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.to_lowercase().cmp(&b.2.to_lowercase()))
    });

    scored
        .into_iter()
        .map(|(_, count, value)| {
            let about = if count == 1 {
                "1 item".to_string()
            } else {
                format!("{count} items")
            };
            Completion {
                range: range.clone(),
                text: format!("{prefix}{}", quoted(&format!("{kept}{value}"))),
                about,
            }
        })
        .collect()
}

fn collect_tags(catalog: &Catalog) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &catalog.entries {
        let mut seen = HashSet::new();
        for tag in &entry.item.tags {
            if seen.insert(tag.to_lowercase()) {
                *counts.entry(tag.clone()).or_default() += 1;
            }
        }
    }
    counts
}

fn collect_scopes(catalog: &Catalog) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &catalog.entries {
        let mut seen = HashSet::new();
        for above in &entry.above {
            if !above.is_empty() && seen.insert(above.to_lowercase()) {
                *counts.entry(above.clone()).or_default() += 1;
            }
        }
        if let Some(prefix) = entry.item.prefix.as_deref() {
            let trimmed = prefix.trim_end_matches('/');
            if !trimmed.is_empty() && seen.insert(trimmed.to_lowercase()) {
                *counts.entry(trimmed.to_string()).or_default() += 1;
            }
        }
    }
    counts
}

fn collect_flags(catalog: &Catalog) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &catalog.entries {
        for flag in &entry.item.flags {
            *counts.entry(flag.clone()).or_default() += 1;
        }
    }
    counts
}

fn collect_sources(catalog: &Catalog) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &catalog.entries {
        for source in &entry.sources {
            *counts.entry(source.clone()).or_default() += 1;
        }
    }
    counts
}

fn collect_kinds(catalog: &Catalog) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &catalog.entries {
        *counts.entry(entry.item.kind.clone()).or_default() += 1;
    }
    counts
}

fn collect_files(catalog: &Catalog) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &catalog.entries {
        if let Some(files) = entry.item.facts.get("files") {
            let mut seen = HashSet::new();
            for file in files.split('\n').filter(|file| !file.is_empty()) {
                if seen.insert(file.to_lowercase()) {
                    *counts.entry(file.to_string()).or_default() += 1;
                }
            }
        }
    }
    counts
}

fn collect_fact(catalog: &Catalog, key: &str) -> BTreeMap<String, usize> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &catalog.entries {
        for (fact_key, value) in &entry.item.facts {
            if fact_key.eq_ignore_ascii_case(key) && !value.is_empty() {
                *counts.entry(value.clone()).or_default() += 1;
            }
        }
    }
    counts
}

fn strip_quotes(text: &str) -> &str {
    text.trim_matches('"')
}

fn clamp_char_boundary(text: &str, cursor: usize) -> usize {
    let mut pos = cursor.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

/// Scan whitespace-delimited tokens respecting `"..."` quotes, returning each
/// token's byte range and whether it is followed by whitespace.
fn scan_tokens(text: &str) -> Vec<(Range<usize>, bool)> {
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;
    let mut quoted = false;

    for (idx, ch) in text.char_indices() {
        match ch {
            '"' => {
                if start.is_none() {
                    start = Some(idx);
                }
                quoted = !quoted;
            }
            ch if ch.is_whitespace() && !quoted => {
                if let Some(s) = start.take() {
                    tokens.push((s..idx, true));
                }
            }
            _ => {
                if start.is_none() {
                    start = Some(idx);
                }
            }
        }
    }
    if let Some(s) = start {
        tokens.push((s..text.len(), false));
    }
    tokens
}

fn token_at(text: &str, cursor: usize) -> Option<Range<usize>> {
    scan_tokens(text)
        .into_iter()
        .map(|(range, _)| range)
        .find(|range| cursor >= range.start && cursor <= range.end)
}

fn parse_chip(raw: &str, range: Range<usize>) -> Option<Chip> {
    let (not, body) = match raw.strip_prefix(['!', '-']) {
        Some(rest) if !rest.is_empty() => (true, rest),
        Some(_) => return None,
        None => (false, raw),
    };
    let clean = |text: &str| {
        let text = text.replace('"', "");
        (!text.is_empty()).then_some(text)
    };
    let (kind, value) = if let Some(rest) = body.strip_prefix('@') {
        (ChipKind::Below, clean(rest)?)
    } else if let Some(rest) = body.strip_prefix('#') {
        (ChipKind::Tag, clean(rest)?)
    } else if let Some((key, rest)) = body
        .split_once(':')
        .filter(|(k, _)| !k.is_empty() && k.chars().all(|ch| ch.is_ascii_lowercase()))
    {
        let value = clean(rest)?;
        let kind = match key {
            "is" => ChipKind::Is,
            "kind" => ChipKind::Kind,
            "in" => ChipKind::In,
            "has" => ChipKind::Has,
            other => ChipKind::Fact(other.to_string()),
        };
        (kind, value)
    } else {
        return None;
    };
    Some(Chip {
        range,
        not,
        kind,
        value,
    })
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
        a.facts
            .insert("files".to_string(), "Cargo.toml\nREADME.md".to_string());

        let mut b = Item::new(ItemId::path("/code/acorn/lantern"), kind::REPO, "lantern");
        b.prefix = Some("acorn/".to_string());
        b.tags = vec!["web".to_string()];
        b.flags.insert("local".to_string());
        b.facts.insert("lang".to_string(), "TypeScript".to_string());

        let mut c = Item::new(
            ItemId::path("/code/ferry/ferry-times"),
            kind::REPO,
            "ferry-times",
        );
        c.prefix = Some("ferry/".to_string());
        c.tags = vec!["lang/rust".to_string()];
        c.flags.insert("local".to_string());
        c.facts.insert("lang".to_string(), "Rust".to_string());

        build(
            [("code", &a), ("code", &b), ("github", &c)],
            &Marks::new(),
            &[],
            0,
        )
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
    fn chips_only_marks_finished_structured_terms() {
        let found = chips("@acorn !#archived lang:rust tide #wip");
        assert_eq!(found.len(), 3);
        assert_eq!(
            found[0],
            Chip {
                range: 0..6,
                not: false,
                kind: ChipKind::Below,
                value: "acorn".to_string(),
            }
        );
        assert_eq!(
            found[1],
            Chip {
                range: 7..17,
                not: true,
                kind: ChipKind::Tag,
                value: "archived".to_string(),
            }
        );
        assert_eq!(
            found[2],
            Chip {
                range: 18..27,
                not: false,
                kind: ChipKind::Fact("lang".to_string()),
                value: "rust".to_string(),
            }
        );
    }

    #[test]
    fn a_value_with_spaces_stays_one_filter() {
        let mut item = Item::new(ItemId::path("/code/reef"), kind::REPO, "reef");
        item.facts
            .insert("lang".to_string(), "Jupyter Notebook".to_string());
        let cat = build([("My Projects", &item)], &Marks::new(), &[], 0);
        for (typed, text) in [
            ("in:My", "in:\"My Projects\""),
            ("!lang:jup", "!lang:\"Jupyter Notebook\""),
            ("lang:Rust|jup", "lang:\"Rust|Jupyter Notebook\""),
            (
                "lang:\"Visual Basic|jup",
                "lang:\"Visual Basic|Jupyter Notebook\"",
            ),
        ] {
            let found = complete(&cat, typed, typed.len());
            assert_eq!(found[0].text, text);
            let query = crate::query::Query::parse(text);
            assert_eq!(query.terms.len(), 1);
            assert_eq!(query.to_string(), text);
        }
    }
}
