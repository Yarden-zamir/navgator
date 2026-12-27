//! Rule inspection helpers for settings: live match counts and why an item is
//! hidden.

use crate::{
    catalog::{Catalog, Entry, Mark, Marks},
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
    /// Something above it is hidden: its name.
    Below(String),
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

/// What a search finds, for a rule that the user writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Matches {
    pub count: usize,
    /// The first ones, with the owner in front.
    pub names: Vec<String>,
}

fn matches<'a>(entries: impl Iterator<Item = &'a Entry>, most: usize) -> Matches {
    let mut found = Matches::default();
    for entry in entries {
        found.count += 1;
        if found.names.len() < most {
            let prefix = entry.item.prefix.as_deref().unwrap_or_default();
            found.names.push(format!("{prefix}{}", entry.item.name));
        }
    }
    found
}

/// The items that `when` finds, with the names of the first `most`.
pub fn rule_matches(catalog: &Catalog, when: &str, now: i64, most: usize) -> Matches {
    let query = Query::parse(when);
    let entries = catalog.entries.iter();
    let found = entries.filter(|entry| query.matches(&entry.item, entry.around(now)));
    matches(found, most)
}

/// A rule that would make the list shorter.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggested {
    pub label: String,
    pub rule: Rule,
    /// Those that show now and would not any more.
    pub hides: Matches,
}

/// Rules that would hide something now, for the user to take with one click.
pub fn suggest_rules(catalog: &Catalog, rules: &[Rule], now: i64) -> Vec<Suggested> {
    /// An owner with fewer items is in nobody's way.
    const MANY: usize = 5;
    const OWNERS: usize = 3;
    let mut ideas = [
        ("Hide archived repos", "is:archived"),
        ("Hide forks that nobody touched", "is:remote is:untouched"),
        (
            "Hide repos of others without a push in 90 days",
            "is:remote kind:repo !is:mine !is:starred changed:>90d",
        ),
        (
            "Hide templates that are not cloned",
            "is:remote is:template",
        ),
    ]
    .map(|(label, when)| (label.to_string(), when.to_string()))
    .to_vec();

    // Whole owners that the user only watches from far away.
    let mut owners = std::collections::BTreeMap::<&str, usize>::new();
    let far = |entry: &&Entry| {
        entry.item.is("remote")
            && !entry.item.is("mine")
            && !entry.hidden
            && entry.item.opened.is_none()
    };
    for entry in catalog.entries.iter().filter(far) {
        if let Some(prefix) = &entry.item.prefix {
            *owners.entry(prefix.trim_end_matches('/')).or_default() += 1;
        }
    }
    let mut owners = owners.into_iter().collect::<Vec<_>>();
    owners.retain(|(owner, count)| !owner.is_empty() && *count >= MANY);
    owners.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    ideas.extend(owners.into_iter().take(OWNERS).map(|(owner, _)| {
        let label = format!("Hide what is only on the web from {owner}");
        (label, format!("@{owner} is:remote"))
    }));

    let known = |when: &str| rules.iter().any(|rule| rule.when.trim() == when);
    ideas
        .into_iter()
        .filter(|(_, when)| !known(when))
        .map(|(label, when)| {
            let query = Query::parse(&when);
            let shown = catalog.entries.iter().filter(|entry| !entry.hidden);
            let hides = shown.filter(|entry| query.matches(&entry.item, entry.around(now)));
            Suggested {
                label,
                hides: matches(hides, 4),
                rule: Rule {
                    when,
                    hide: Some(true),
                    ..Rule::default()
                },
            }
        })
        .filter(|idea| idea.hides.count > 0)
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
    if let Some(hidden) = Mark::of(&catalog.names(id), marks).hidden {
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
        _ => {
            let parent = &catalog.entries[entry.parent?];
            let below = entry.hidden && parent.hidden;
            below.then(|| HiddenReason::Below(parent.item.name.clone()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::build,
        item::{kind, Item},
    };

    #[test]
    fn suggestions_say_what_they_would_hide() {
        let day = 86_400;
        let repo = |name: &str, flags: &[&str], age: i64| {
            let id = ItemId::new(format!("github:harbor/{name}"));
            let mut item = Item::new(id, kind::REPO, name);
            item.prefix = Some("harbor/".to_string());
            item.flags = flags.iter().map(ToString::to_string).collect();
            item.changed = Some(1_000 * day - age * day);
            item
        };
        let items = [
            repo("reef", &["remote", "archived"], 10),
            repo("tide", &["remote"], 200),
            repo("kelp", &["remote"], 3),
            repo("dune", &["remote", "starred"], 300),
            repo("gull", &["remote"], 1),
            repo("mast", &["local"], 400),
        ];
        let found = || items.iter().map(|item| ("github", item));
        let now = 1_000 * day;
        let catalog = build(found(), &Marks::new(), &[], now);
        let ideas = suggest_rules(&catalog, &[], now);
        let told = ideas
            .iter()
            .map(|idea| (idea.rule.when.as_str(), idea.hides.count))
            .collect::<Vec<_>>();
        assert_eq!(
            told,
            [
                ("is:archived", 1),
                ("is:remote kind:repo !is:mine !is:starred changed:>90d", 1),
                ("@harbor is:remote", 5),
            ],
            "nothing for what finds nothing"
        );
        assert_eq!(ideas[1].hides.names, ["harbor/tide"]);

        // A rule that is there, or has nothing left to hide, is no idea.
        let rules = vec![ideas[0].rule.clone()];
        let catalog = build(found(), &Marks::new(), &rules, now);
        let ideas = suggest_rules(&catalog, &rules, now);
        assert!(!ideas.iter().any(|idea| idea.rule.when == "is:archived"));
        let owner = rule_matches(&catalog, "@harbor", now, 2);
        assert_eq!((owner.count, owner.names.len()), (6, 2));
    }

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

    #[test]
    fn a_mark_under_another_name_is_a_reason_too() {
        let mut clone = Item::new(ItemId::path("/c/tide"), kind::REPO, "tide");
        clone.same_as = vec!["git:x/tide".to_string()];
        let mut page = Item::new(ItemId::new("github:x/tide"), kind::REPO, "tide");
        page.same_as.clone_from(&clone.same_as);
        page.tier = crate::item::Tier::Mine;
        let hide = Mark {
            hidden: Some(true),
            ..Mark::default()
        };
        let marks = Marks::from([(page.id.clone(), hide)]);
        let catalog = build([("code", &clone), ("github", &page)], &marks, &[], 0);
        assert!(catalog.get(&clone.id).is_some_and(|entry| entry.hidden));
        assert_eq!(
            why_hidden(&catalog, &clone.id, &marks, &[], 0),
            Some(HiddenReason::UserMark)
        );
    }
}
