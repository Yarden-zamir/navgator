//! What the settings say about rules: what each one finds, and which others would
//! make the list shorter.

use crate::{
    catalog::{Catalog, Entry},
    config::Rule,
    item::flag,
    query::Filter,
};
use std::{cmp::Reverse, collections::BTreeMap};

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
pub fn rule_matches(catalog: &Catalog, when: &Filter, now: i64, most: usize) -> Matches {
    let entries = catalog.entries.iter();
    let found = entries.filter(|entry| when.matches(&entry.item, now));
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
/// `ideas` are those of the product.
pub fn suggest_rules(
    catalog: &Catalog,
    rules: &[Rule],
    ideas: &[(&str, &str)],
    now: i64,
) -> Vec<Suggested> {
    /// An owner with fewer items is in nobody's way.
    const MANY: usize = 5;
    const OWNERS: usize = 3;
    let ideas = ideas.iter().map(|(label, when)| (label.to_string(), Filter::from(when)));
    let mut ideas = ideas.collect::<Vec<_>>();

    // Whole owners that the user only watches from far away.
    let mut owners = BTreeMap::<&str, usize>::new();
    for Entry { item, hidden, .. } in &catalog.entries {
        let far = item.is(flag::REMOTE) && !item.is(flag::MINE) && item.opened.is_none();
        if let Some(prefix) = item.prefix.as_deref().filter(|_| far && hidden.is_none()) {
            *owners.entry(prefix.trim_end_matches('/')).or_default() += 1;
        }
    }
    let mut owners = Vec::from_iter(owners);
    owners.retain(|(owner, count)| !owner.is_empty() && *count >= MANY);
    owners.sort_by_key(|(_, count)| Reverse(*count));
    ideas.extend(owners.into_iter().take(OWNERS).map(|(owner, _)| {
        let label = format!("Hide what is only on the web from {owner}");
        (label, format!("@{owner} is:remote").into())
    }));

    let known = |when: &Filter| rules.iter().any(|rule| rule.when.text().trim() == &**when.text());
    ideas
        .into_iter()
        .filter(|(_, when)| !known(when))
        .map(|(label, when)| {
            let shown = catalog.entries.iter().filter(|entry| entry.hidden.is_none());
            let hides = shown.filter(|entry| when.matches(&entry.item, now));
            Suggested {
                label,
                hides: matches(hides, 4),
                rule: Rule { when, hide: Some(true), ..Rule::default() },
            }
        })
        .filter(|idea| idea.hides.count > 0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::{build, Marks},
        item::{Item, ItemId},
    };

    const DAY: i64 = 86_400;

    #[test]
    fn suggestions_say_what_they_would_hide() {
        let items = [
            ("reef", "remote archived", 10),
            ("tide", "remote", 200),
            ("kelp", "remote", 3),
            ("dune", "remote starred", 300),
            ("gull", "remote", 1),
            ("mast", "local", 400),
        ]
        .map(|(name, flags, age)| {
            let mut item = Item::new(ItemId::new(name), "repo", name);
            item.prefix = Some("harbor/".to_string());
            item.flags = flags.split(' ').map(str::to_string).collect();
            item.changed = Some(-age * DAY);
            item
        });
        let catalog = |rules: &[Rule]| {
            build(items.iter().map(|item| ("github", item)), &Marks::new(), rules, 0)
        };
        let known = [
            ("Hide archived repos", "is:archived"),
            ("Hide what is a template", "is:remote is:template"),
            ("Hide old ones", "is:remote kind:repo !is:mine !is:starred changed:>90d"),
        ];
        let ideas = suggest_rules(&catalog(&[]), &[], &known, 0);
        let told = ideas.iter().map(|idea| (&**idea.rule.when.text(), idea.hides.count));
        // Nothing for what finds nothing.
        assert!(told.eq([
            ("is:archived", 1),
            ("is:remote kind:repo !is:mine !is:starred changed:>90d", 1),
            ("@harbor is:remote", 5),
        ]));
        assert_eq!(ideas[1].hides.names, ["harbor/tide"]);

        // A rule that is there, or has nothing left to hide, is no idea.
        let rules = [ideas[0].rule.clone()];
        for (catalog, rules) in [(catalog(&[]), &rules[..]), (catalog(&rules), &[])] {
            let ideas = suggest_rules(&catalog, rules, &known, 0);
            assert!(!ideas.iter().any(|idea| idea.rule.when == "is:archived".into()));
        }
        let owner = rule_matches(&catalog(&rules), &"@harbor".into(), 0, 2);
        assert_eq!((owner.count, owner.names.len()), (6, 2));
    }
}
