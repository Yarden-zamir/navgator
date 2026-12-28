//! Everything there is, merged and ruled: what the front end lists.

use crate::{
    config::{self, Arrangement, Rule},
    item::{add_new, Item, ItemId, Tier},
    problem::Problem,
    query::Query,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// An item with its place in the list.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    /// It knows its sources and what is above it.
    pub item: Item,
    /// A rule or the user hides it. A search can still ask for it.
    pub hidden: bool,
    pub boost: i32,
    pub note: Option<String>,
    pub parent: Option<usize>,
    /// In the order of the sources.
    pub children: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub source: String,
    pub plugin: String,
    pub items: usize,
    pub loading: bool,
    /// The last look failed. The items are those of the last good one.
    pub problem: Option<Problem>,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    /// Grows with each change.
    pub version: u64,
    pub entries: Vec<Entry>,
    /// Entries without a parent.
    pub roots: Vec<usize>,
    pub sources: Vec<Status>,
    index: HashMap<ItemId, usize>,
}

impl Catalog {
    /// Also finds an item by an id that merged into it.
    pub fn at(&self, id: &ItemId) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn get(&self, id: &ItemId) -> Option<&Entry> {
        Some(&self.entries[self.at(id)?])
    }

    /// Everything above an entry, the nearest first.
    pub fn above(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.entries[at].parent, |at| self.entries[*at].parent)
    }

    /// Every id of the same thing, that of its entry first.
    pub fn names(&self, id: &ItemId) -> Vec<ItemId> {
        let Some(at) = self.at(id) else {
            return vec![id.clone()];
        };
        let own = &self.entries[at].item.id;
        let names = self.index.iter().filter(|(_, to)| **to == at).map(|(id, _)| id.clone());
        let mut names = names.collect::<Vec<_>>();
        names.sort_by_cached_key(|id| (id != own, id.clone()));
        names
    }
}

/// What the user said about an item. It outlives every scan.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    /// In place of the tags that the sources bring.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The name to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opened: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    /// The rows of its previews, when they are not those of other items.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previews: Option<Arrangement>,
}

pub type Marks = BTreeMap<ItemId, Mark>;

impl Mark {
    /// What the user said about a thing under any of its names. The first name
    /// counts most.
    pub fn of(names: &[ItemId], marks: &Marks) -> Self {
        let mut all = Self::default();
        for mark in names.iter().filter_map(|id| marks.get(id)) {
            all.tags = all.tags.or_else(|| mark.tags.clone());
            all.note = all.note.or_else(|| mark.note.clone());
            all.name = all.name.or_else(|| mark.name.clone());
            all.hidden = all.hidden.or(mark.hidden);
            all.previews = all.previews.or_else(|| mark.previews.clone());
            all.opened = all.opened.max(mark.opened);
        }
        all
    }
}

/// Merge what the sources brought. `found` is in the order of the config: the
/// first source that brings an item owns it.
pub fn build<'a>(
    found: impl IntoIterator<Item = (&'a str, &'a Item)>,
    marks: &Marks,
    rules: &[Rule],
    now: i64,
) -> Catalog {
    let mut catalog = Catalog::default();
    for (source, item) in found {
        catalog.add(source, item);
    }
    catalog.join_same_things();
    catalog.link();
    let said = catalog.said(marks);
    catalog.mark(&said);
    catalog.rule(rules, now);
    catalog.hide(&said);
    catalog
}

impl Catalog {
    fn add(&mut self, source: &str, item: &Item) {
        let sources = vec![source.to_string()];
        let item = Item { sources, above: Vec::new(), ..item.clone() };
        match self.at(&item.id) {
            Some(at) => self.entries[at].item.absorb(&item),
            None => {
                self.index.insert(item.id.clone(), self.entries.len());
                self.entries.push(Entry { item, ..Entry::default() });
            }
        }
    }

    /// A repo on GitHub and its clone are one thing. Two clones stay two.
    fn join_same_things(&mut self) {
        let old = std::mem::take(&mut self.entries);
        let is_here = |at: usize| old[at].item.tier == Tier::Here;
        // The nearest first, so that it keeps its id.
        let mut order = (0..old.len()).collect::<Vec<_>>();
        order.sort_by_key(|at| old[*at].item.tier);
        // Who has a name, and into whom each entry goes.
        let mut owners = HashMap::<&str, Vec<usize>>::new();
        let mut into = vec![Vec::new(); old.len()];
        for at in order {
            let names = &old[at].item.same_as;
            let known = names.iter().filter_map(|name| owners.get(name.as_str()));
            match known.min_by_key(|owners| !is_here(owners[0])) {
                Some(owners) if !is_here(at) => into[at].clone_from(owners),
                _ => names.iter().for_each(|name| owners.entry(name).or_default().push(at)),
            }
        }
        // Where each old entry went.
        let mut moved = vec![0; old.len()];
        for (at, entry) in old.iter().enumerate().filter(|(at, _)| into[*at].is_empty()) {
            moved[at] = self.entries.len();
            self.entries.push(entry.clone());
        }
        for (at, entry) in old.iter().enumerate() {
            for &target in &into[at] {
                self.entries[moved[target]].item.absorb(&entry.item);
            }
            if let Some(&first) = into[at].first() {
                moved[at] = moved[first];
            }
        }
        for at in self.index.values_mut() {
            *at = moved[*at];
        }
    }

    fn link(&mut self) {
        for at in 0..self.entries.len() {
            let parent = self.entries[at].item.parent.as_ref().and_then(|id| self.at(id));
            // A circle of parents ends here.
            let circle =
                |parent: &usize| *parent == at || self.above(*parent).any(|above| above == at);
            let parent = parent.filter(|parent| !circle(parent));
            self.entries[at].parent = parent;
            match parent {
                Some(parent) => self.entries[parent].children.push(at),
                None => self.roots.push(at),
            }
        }
        let mut open = self.roots.clone();
        while let Some(at) = open.pop() {
            let Entry { item, children, .. } = &self.entries[at];
            let above = [item.above.as_slice(), std::slice::from_ref(&item.name)].concat();
            for child in children.clone() {
                self.entries[child].item.above.clone_from(&above);
                open.push(child);
            }
        }
    }

    /// What the user said about each entry, under any of its names. As
    /// `Mark::of` with `names`, but it looks through the index only once.
    fn said(&self, marks: &Marks) -> BTreeMap<usize, Mark> {
        let mut names = BTreeMap::<usize, Vec<ItemId>>::new();
        for id in marks.keys() {
            if let Some(at) = self.at(id) {
                names.entry(at).or_default().push(id.clone());
            }
        }
        let said = names.into_iter().map(|(at, mut names)| {
            names.sort_by_key(|id| *id != self.entries[at].item.id);
            (at, Mark::of(&names, marks))
        });
        said.collect()
    }

    fn mark(&mut self, said: &BTreeMap<usize, Mark>) {
        for (&at, mark) in said {
            let entry = &mut self.entries[at];
            if let Some(tags) = &mark.tags {
                entry.item.tags.clone_from(tags);
            }
            if let Some(name) = &mark.name {
                entry.item.name.clone_from(name);
            }
            if mark.note.is_some() {
                entry.note.clone_from(&mark.note);
            }
            entry.item.opened = entry.item.opened.max(mark.opened);
        }
    }

    fn rule(&mut self, rules: &[Rule], now: i64) {
        let rules = rules.iter().map(|rule| (Query::parse(&rule.when), rule)).collect::<Vec<_>>();
        for entry in &mut self.entries {
            for (when, rule) in &rules {
                if !when.matches(&entry.item, now) {
                    continue;
                }
                if let Some(hide) = rule.hide {
                    entry.hidden = hide;
                }
                if let Some(boost) = rule.boost {
                    entry.boost = boost;
                }
                if let Some(icon) = &rule.icon {
                    entry.item.icon = Some(config::icon(icon));
                }
                if let (Some(trusted), Some(site)) = (rule.trust_site, &mut entry.item.site) {
                    site.trusted = trusted;
                }
                add_new(&mut entry.item.tags, &rule.tags);
            }
        }
    }

    /// The choice of the user is stronger than a rule.
    fn hide(&mut self, said: &BTreeMap<usize, Mark>) {
        // What is below something hidden goes with it, unless the user wants
        // to see it.
        let mut open = self.roots.iter().map(|&at| (at, false)).collect::<Vec<_>>();
        while let Some((at, above)) = open.pop() {
            let entry = &mut self.entries[at];
            let chosen = said.get(&at).and_then(|mark| mark.hidden);
            entry.hidden = chosen.unwrap_or(entry.hidden || above);
            open.extend(entry.children.iter().map(|&child| (child, entry.hidden)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, parent: Option<&str>, tier: Tier, same: &str) -> Item {
        let mut item = Item::new(ItemId::new(id), "repo", id.rsplit('/').next().expect("a name"));
        item.parent = parent.map(ItemId::new);
        item.tier = tier;
        if !same.is_empty() {
            item.same_as.push(same.to_string());
        }
        item
    }

    #[test]
    fn a_clone_and_its_page_become_one() {
        let clone = item("path:/c/tide", None, Tier::Here, "git:x/tide");
        let second = item("path:/d/tide", None, Tier::Here, "git:x/tide");
        let tree = item("path:/c/tide.fix", Some("path:/c/tide"), Tier::Here, "");
        let mut page = item("github:x/tide", None, Tier::Mine, "git:x/tide");
        page.about = Some("Tides".to_string());
        page.flags.insert("remote".to_string());
        let issue = item("github:x/tide#1", Some("github:x/tide"), Tier::Mine, "");
        let found = [
            ("github", &page),
            ("github", &issue),
            ("code", &clone),
            ("code", &second),
            ("code", &tree),
        ];
        let catalog = build(found, &Marks::new(), &[], 0);

        assert_eq!(catalog.entries.len(), 4);
        let entry = catalog.get(&page.id).expect("the page leads to the clone");
        assert_eq!(entry.item.id, clone.id);
        assert_eq!(entry.item.about.as_deref(), Some("Tides"));
        assert!(!entry.item.is("remote"));
        assert_eq!(entry.item.sources, ["code", "github"]);
        assert_eq!(entry.children.len(), 2, "the worktree and the issue");
        assert_eq!(catalog.roots.len(), 2, "two clones stay two");
        assert!(catalog.get(&second.id).is_some_and(|entry| entry.item.about.is_some()));
        assert_eq!(catalog.get(&tree.id).expect("it is there").item.above, ["tide"]);
    }

    #[test]
    fn a_circle_of_parents_ends() {
        let one = item("a:1", Some("a:2"), Tier::Here, "");
        let two = item("a:2", Some("a:1"), Tier::Here, "");
        let selfish = item("a:3", Some("a:3"), Tier::Here, "");
        let found = [("a", &one), ("a", &two), ("a", &selfish)];
        let catalog = build(found, &Marks::new(), &[], 0);
        assert_eq!(catalog.roots.len(), 2);
    }

    #[test]
    fn rules_and_marks_change_what_shows() {
        let tide = item("path:/c/tide", None, Tier::Here, "");
        let reef = item("path:/c/reef", None, Tier::Here, "");
        let rule = |when: &str, hide, boost| Rule {
            when: when.to_string(),
            hide,
            boost,
            tags: vec!["seen".to_string()],
            ..Rule::default()
        };
        let rules = [rule("tide", Some(true), None), rule("in:code", None, Some(3))];
        let mark = Mark {
            hidden: Some(false),
            name: Some("Tides".to_string()),
            opened: Some(9),
            ..Mark::default()
        };
        let marks = Marks::from([(tide.id.clone(), mark)]);
        let found = [("code", &tide), ("code", &reef)];
        let ruled = build(found, &Marks::new(), &rules, 0);
        assert!(ruled.get(&tide.id).is_some_and(|entry| entry.hidden));
        let catalog = build(found, &marks, &rules, 0);
        let entry = catalog.get(&tide.id).expect("it is there");
        assert!(!entry.hidden, "the user wins");
        assert_eq!((entry.item.name.as_str(), entry.boost), ("Tides", 3));
        assert_eq!(entry.item.recent(), Some(9));
        assert_eq!(entry.item.tags, ["seen"], "a tag comes once");
    }

    #[test]
    fn the_first_name_of_a_thing_counts_most() {
        let clone = item("path:/c/tide", None, Tier::Here, "git:x/tide");
        let page = item("web:x/tide", None, Tier::Mine, "git:x/tide");
        let mark = |text: &str, hidden| Mark {
            note: Some(text.to_string()),
            hidden: Some(hidden),
            ..Mark::default()
        };
        let mut far = mark("far", true);
        far.tags = Some(vec!["sea".to_string()]);
        let marks = Marks::from([(clone.id.clone(), mark("near", false)), (page.id.clone(), far)]);
        let catalog = build([("code", &clone), ("web", &page)], &marks, &[], 0);
        let entry = catalog.get(&clone.id).expect("it is there");
        let said = Mark::of(&catalog.names(&clone.id), &marks);
        assert_eq!((&entry.note, Some(entry.hidden)), (&said.note, said.hidden));
        assert_eq!(entry.note.as_deref(), Some("near"));
        assert_eq!(entry.item.tags, ["sea"], "the other name fills the gaps");
    }

    #[test]
    fn the_nearest_of_two_pages_keeps_its_id() {
        let theirs = item("a:tide", None, Tier::Others, "git:x/tide");
        let mine = item("b:tide", None, Tier::Mine, "git:x/tide");
        let same = item("c:tide", None, Tier::Mine, "git:x/tide");
        let found = [("a", &theirs), ("b", &mine), ("c", &same)];
        let catalog = build(found, &Marks::new(), &[], 0);
        assert_eq!(catalog.entries.len(), 1);
        let entry = catalog.get(&theirs.id).expect("it is there");
        assert_eq!((&entry.item.id, entry.item.tier), (&mine.id, Tier::Mine));
    }
}
