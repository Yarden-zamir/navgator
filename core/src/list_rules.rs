//! Rule inspection helpers for settings: live match counts and why an item is
//! hidden.

use crate::{
    catalog::{Catalog, Marks},
    config::Rule,
    item::ItemId,
    query::Query,
};

/// Why an item is currently hidden from the default list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HiddenReason {
    /// The user hid this item directly.
    UserMark,
    /// A config rule hid this item.
    Rule { index: usize, when: String },
}

/// How many items in `catalog` match `when` at timestamp `now`.
pub fn rule_count(catalog: &Catalog, when: &str, now: i64) -> usize {
    let query = Query::parse(when);
    catalog
        .entries
        .iter()
        .filter(|entry| query.matches(&entry.item, entry.around(now)))
        .count()
}

/// Match count for each rule in `rules`, in order.
pub fn rule_counts(catalog: &Catalog, rules: &[Rule], now: i64) -> Vec<usize> {
    rules
        .iter()
        .map(|rule| rule_count(catalog, &rule.when, now))
        .collect()
}

/// Explain why `id` is hidden, or `None` if it is visible.
///
/// Mirrors [`crate::catalog::build`]: user marks override rules, and later
/// matching rules override earlier ones.
pub fn why_hidden(
    catalog: &Catalog,
    id: &ItemId,
    marks: &Marks,
    rules: &[Rule],
    now: i64,
) -> Option<HiddenReason> {
    if let Some(hidden) = marks.get(id).and_then(|mark| mark.hidden) {
        return hidden.then_some(HiddenReason::UserMark);
    }
    let entry = catalog.get(id)?;
    let around = entry.around(now);
    let mut last_hide: Option<(usize, bool)> = None;
    for (index, rule) in rules.iter().enumerate() {
        if let Some(hide) = rule.hide {
            if Query::parse(&rule.when).matches(&entry.item, around) {
                last_hide = Some((index, hide));
            }
        }
    }
    match last_hide {
        Some((index, true)) => Some(HiddenReason::Rule {
            index,
            when: rules[index].when.clone(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::{build, Mark},
        item::{kind, Item},
    };

    #[test]
    fn rule_counts_and_why_hidden_match_catalog_semantics() {
        let mut archived = Item::new(ItemId::new("github:acorn/old"), kind::REPO, "old");
        archived.flags.insert("archived".to_string());
        let active = Item::new(ItemId::new("github:acorn/live"), kind::REPO, "live");

        let rules = [
            Rule {
                when: "is:archived".to_string(),
                hide: Some(true),
                ..Rule::default()
            },
            Rule {
                when: "in:github".to_string(),
                boost: Some(1),
                ..Rule::default()
            },
        ];

        let catalog = build(
            [("github", &archived), ("github", &active)],
            &Marks::new(),
            &rules,
            0,
        );
        assert_eq!(rule_counts(&catalog, &rules, 0), vec![1, 2]);
        assert_eq!(
            why_hidden(&catalog, &archived.id, &Marks::new(), &rules, 0),
            Some(HiddenReason::Rule {
                index: 0,
                when: "is:archived".to_string(),
            })
        );
        assert_eq!(
            why_hidden(&catalog, &active.id, &Marks::new(), &rules, 0),
            None
        );

        // User mark overrides rules in both directions.
        let mut marks = Marks::new();
        marks.insert(
            archived.id.clone(),
            Mark {
                hidden: Some(false),
                ..Mark::default()
            },
        );
        marks.insert(
            active.id.clone(),
            Mark {
                hidden: Some(true),
                ..Mark::default()
            },
        );
        assert_eq!(why_hidden(&catalog, &archived.id, &marks, &rules, 0), None);
        assert_eq!(
            why_hidden(&catalog, &active.id, &marks, &rules, 0),
            Some(HiddenReason::UserMark)
        );
    }
}
