//! Everything there is, merged and ruled: what the front end lists.

// spec: docs/specs/items.md

use crate::{
    config::{self, Arrangement, Rule},
    item::{add_new, Item, ItemId, Name, Tier},
    problem::Problem,
    rank::Index,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, OnceLock},
};

/// An item with its place in the list.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    /// It knows its sources and what is above it.
    pub item: Item,
    /// Why it is not in the list. A search can still ask for it.
    pub hidden: Option<Hidden>,
    pub boost: i32,
    pub note: Option<String>,
    /// A private plugin brought it, so nothing of it goes to the disk.
    pub private: bool,
    /// The user gave it its name.
    pub renamed: bool,
    pub parent: Option<usize>,
    /// In the order of the sources.
    pub children: Vec<usize>,
    /// What it is about, and what is about it.
    pub links: Vec<usize>,
}

/// What hides an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hidden {
    ByUser,
    /// The rule with this `when`.
    Rule(Arc<str>),
    /// Its parent, in [`Catalog::entries`], is hidden.
    Below(usize),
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
    /// Facts that are names too, as the plugins say.
    pub names_in: Vec<String>,
    /// Made by the first search, or before it.
    texts: OnceLock<Index>,
    index: HashMap<ItemId, usize>,
    /// By the names of `Item::same_as`.
    names: HashMap<Name, usize>,
}

impl Catalog {
    /// Everything that a word is looked for in. To make it takes as long as a
    /// few letters, so whoever builds a catalog for the user asks for it then.
    pub fn index(&self) -> &Index {
        self.texts.get_or_init(|| Index::of(&self.entries, &self.names_in))
    }

    /// Also finds an item by an id that merged into it.
    pub fn at(&self, id: &ItemId) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn get(&self, id: &ItemId) -> Option<&Entry> {
        Some(&self.entries[self.at(id)?])
    }

    /// What a name of [`Item::on`] means here.
    pub fn named(&self, name: &Name) -> Option<usize> {
        self.exactly(name).or_else(|| {
            let mut path = name.strip_prefix("path:")?;
            loop {
                path = path.rsplit_once('/')?.0;
                if let Some(at) = self.exactly(&Name::path(path)) {
                    return Some(at);
                }
            }
        })
    }

    /// The item with this id or name, and not one above that place.
    pub(crate) fn exactly(&self, name: &Name) -> Option<usize> {
        self.at(&ItemId::new(&**name)).or_else(|| self.names.get(name).copied())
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

/// How many levels the tree has. Whoever walks over it can trust that.
const LEVELS: usize = 32;

/// A tree of these parents. A circle ends at its last entry, and what would be
/// too deep hangs one level higher. However long a chain is, no entry is looked
/// at more than a few times.
fn tree(mut parents: Vec<Option<usize>>) -> Vec<Option<usize>> {
    // The walk that came by first.
    let mut seen = vec![None; parents.len()];
    for start in 0..parents.len() {
        let mut next = Some(start);
        while let Some(at) = next {
            match seen[at] {
                None => (seen[at], next) = (Some(start), parents[at]),
                Some(walk) if walk == start => {
                    let around = std::iter::successors(parents[at], |one| parents[*one]);
                    let last = around.take_while(|one| *one != at).fold(at, usize::max);
                    (parents[last], next) = (None, None);
                }
                Some(_) => next = None,
            }
        }
    }
    let mut levels = vec![None; parents.len()];
    for start in 0..parents.len() {
        let way = std::iter::successors(Some(start), |at| parents[*at]);
        let way = way.take_while(|at| levels[*at].is_none()).collect::<Vec<_>>();
        for at in way.into_iter().rev() {
            if let Some(up) = parents[at].filter(|up| levels[*up] == Some(LEVELS - 1)) {
                parents[at] = parents[up];
            }
            levels[at] = Some(parents[at].and_then(|up| levels[up]).map_or(0, |level| level + 1));
        }
    }
    parents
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

/// Merge what the sources brought. `found` is in the order of the config: of the
/// nearest ones, the first source that brings an item owns it.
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
    /// A private plugin brought these, also when another one has them too.
    pub(crate) fn keep_private<'a>(&mut self, ids: impl Iterator<Item = &'a ItemId>) {
        for id in ids {
            if let Some(at) = self.at(id) {
                self.entries[at].private = true;
            }
        }
    }

    fn add(&mut self, source: &str, item: &Item) {
        let sources = vec![source.to_string()];
        let item = Item { sources, above: Vec::new(), ..item.clone() };
        match self.at(&item.id) {
            Some(at) => {
                let own = &mut self.entries[at].item;
                let mut other = item;
                if other.tier < own.tier {
                    std::mem::swap(own, &mut other);
                }
                own.absorb(&other);
            }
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
        let mut owners = HashMap::<&Name, Vec<usize>>::new();
        let mut into = vec![Vec::new(); old.len()];
        for at in order {
            let names = &old[at].item.same_as;
            let known = names.iter().filter_map(|name| owners.get(name));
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
        for (at, entry) in self.entries.iter().enumerate() {
            for name in &entry.item.same_as {
                self.names.entry(name.clone()).or_insert(at);
            }
        }
    }

    /// What each entry wants to hang on.
    fn wanted(&self) -> Vec<Option<usize>> {
        let wanted = self.entries.iter().enumerate().map(|(at, Entry { item, .. })| {
            let parent = item.parent.as_ref().and_then(|id| self.at(id));
            parent
                .or_else(|| item.on.iter().find_map(|name| self.named(name).filter(|on| *on != at)))
        });
        wanted.collect()
    }

    fn link(&mut self) {
        for (at, parent) in tree(self.wanted()).into_iter().enumerate() {
            self.entries[at].parent = parent;
            match parent {
                Some(parent) => self.entries[parent].children.push(at),
                None => self.roots.push(at),
            }
        }
        for at in 0..self.entries.len() {
            let links = &self.entries[at].item.links;
            let links = links.iter().filter_map(|name| self.exactly(name));
            for to in links.filter(|to| *to != at).collect::<Vec<_>>() {
                for (from, to) in [(at, to), (to, at)] {
                    let links = &mut self.entries[from].links;
                    if !links.contains(&to) {
                        links.push(to);
                    }
                }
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
                entry.renamed = true;
            }
            if mark.note.is_some() {
                entry.note.clone_from(&mark.note);
            }
            entry.item.opened = entry.item.opened.max(mark.opened);
        }
    }

    fn rule(&mut self, rules: &[Rule], now: i64) {
        for entry in &mut self.entries {
            for rule in rules {
                if !rule.when.matches(&entry.item, now) {
                    continue;
                }
                if let Some(hide) = rule.hide {
                    entry.hidden = hide.then(|| Hidden::Rule(Arc::clone(rule.when.text())));
                }
                if let Some(nest) = rule.nest {
                    entry.item.aside = !nest;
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
        let mut open = self.roots.iter().map(|&at| (at, None)).collect::<Vec<_>>();
        while let Some((at, above)) = open.pop() {
            let entry = &mut self.entries[at];
            let chosen = said.get(&at).and_then(|mark| mark.hidden);
            entry.hidden = match chosen {
                Some(hides) => hides.then_some(Hidden::ByUser),
                None => entry.hidden.take().or(above),
            };
            let below = entry.hidden.is_some().then_some(Hidden::Below(at));
            open.extend(entry.children.iter().map(|&child| (child, below.clone())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `same` is the other name of the thing, or empty.
    fn item(id: &str, parent: &str, tier: Tier, same: &str) -> Item {
        let mut item = Item::new(ItemId::new(id), "repo", id.rsplit(':').next().expect("a name"));
        item.parent = Some(ItemId::new(parent));
        item.tier = tier;
        item.same_as.extend((!same.is_empty()).then(|| same.into()));
        item
    }

    fn list(items: &[Item], marks: &Marks, rules: &[Rule]) -> Catalog {
        let source =
            |item: &Item| item.id.as_str().split(':').next().expect("a source").to_string();
        let found = items.iter().map(|item| (source(item), item)).collect::<Vec<_>>();
        build(found.iter().map(|(source, item)| (source.as_str(), *item)), marks, rules, 0)
    }

    // spec: docs/specs/items.md#2
    #[test]
    fn a_clone_and_its_page_become_one() {
        let mut page = item("web:tide", "", Tier::Mine, "git:tide");
        page.about = Some("Tides".to_string());
        page.flags.insert("remote".to_string());
        let items = [
            page,
            item("web:issue", "web:tide", Tier::Mine, ""),
            item("disk:tide", "", Tier::Here, "git:tide"),
            item("disk:second", "", Tier::Here, "git:tide"),
            item("disk:tree", "disk:tide", Tier::Here, ""),
        ];
        let catalog = list(&items, &Marks::new(), &[]);
        let get = |at: usize| catalog.get(&items[at].id).expect("it is there");
        let clone = get(0);
        assert_eq!(clone.item.id, items[2].id, "the page leads to the clone");
        assert_eq!(clone.item.about.as_deref(), Some("Tides"));
        assert!(!clone.item.is("remote"));
        assert_eq!(clone.item.sources, ["disk", "web"]);
        assert_eq!(clone.children.len(), 2, "the worktree and the issue");
        assert_eq!((catalog.entries.len(), catalog.roots.len()), (4, 2), "two clones stay two");
        assert!(get(3).item.about.is_some());
        assert_eq!(get(4).item.above, ["tide"]);
    }

    // spec: docs/specs/items.md#2
    #[test]
    fn the_nearest_of_two_pages_keeps_its_id() {
        let page = |id, tier| item(id, "", tier, "git:tide");
        let items = [page("a:x", Tier::Others), page("b:x", Tier::Mine), page("c:x", Tier::Mine)];
        let catalog = list(&items, &Marks::new(), &[]);
        assert_eq!(catalog.entries.len(), 1);
        assert_eq!(catalog.entries[0].item.id, items[1].id);
        assert_eq!(catalog.names(&items[0].id).len(), 3);
        // A clone is nearer than any page, whichever name comes first.
        let other = item("d:x", "", Tier::Mine, "moon:tide");
        let mut both = item("e:x", "", Tier::Mine, "moon:tide");
        both.same_as.push("git:tide".into());
        let clone = item("f:x", "", Tier::Here, "git:tide");
        let items = [other, both, clone];
        let catalog = list(&items, &Marks::new(), &[]);
        assert_eq!(catalog.at(&items[1].id), catalog.at(&items[2].id));
    }

    // spec: docs/specs/items.md#2
    #[test]
    fn the_nearest_owns_what_two_sources_bring_under_one_id() {
        let mut far = item("disk:tide", "disk:files", Tier::Ours, "");
        far.about = Some("A file".to_string());
        let mut near = item("disk:tide", "disk:shots", Tier::Mine, "");
        near.kind = "shot".to_string();
        for order in [[("a", &far), ("b", &near)], [("b", &near), ("a", &far)]] {
            let catalog = build(order, &Marks::new(), &[], 0);
            let [entry] = &catalog.entries[..] else { panic!("one item") };
            assert_eq!((&entry.item.kind, &entry.item.parent), (&near.kind, &near.parent));
            assert_eq!(entry.item.about, far.about, "the other fills its gaps");
            assert_eq!(entry.item.sources, ["b", "a"]);
        }
    }

    // spec: docs/specs/items.md#3
    #[test]
    fn a_circle_of_parents_ends() {
        let item = |id, parent| item(id, parent, Tier::Here, "");
        let items = [item("a:1", "a:2"), item("a:2", "a:1"), item("a:3", "a:3")];
        assert_eq!(list(&items, &Marks::new(), &[]).roots.len(), 2);
    }

    // spec: docs/specs/items.md#3
    #[test]
    fn a_circle_is_cut_once_and_all_the_others_hang_on() {
        let item = |id, parent| item(id, parent, Tier::Here, "");
        let items =
            [item("a:0", "a:1"), item("a:1", "a:2"), item("a:2", "a:3"), item("a:3", "a:1")];
        let catalog = list(&items, &Marks::new(), &[]);
        assert_eq!(catalog.roots, [3]);
        let parents = catalog.entries.iter().map(|entry| entry.parent).collect::<Vec<_>>();
        assert_eq!(parents, [Some(1), Some(2), Some(3), None]);
    }

    // spec: docs/specs/items.md#3
    // spec: docs/specs/plugins.md#7
    /// Each one below the next, or below the one before.
    #[test]
    fn a_long_chain_hangs_on_its_last_level() {
        const COUNT: usize = 3_000;
        for down in [true, false] {
            let items = (0..COUNT).map(|at| {
                let parent = if down { at.wrapping_sub(1) } else { at + 1 };
                item(&format!("a:{at}"), &format!("a:{parent}"), Tier::Here, "")
            });
            let catalog = list(&items.collect::<Vec<_>>(), &Marks::new(), &[]);
            assert_eq!(catalog.roots.len(), 1);
            let deep = |at: usize| catalog.above(at).count();
            let names = catalog.entries.iter().map(|entry| entry.item.above.len());
            assert!((0..COUNT).map(deep).eq(names));
            assert_eq!((0..COUNT).map(deep).max(), Some(31));
            assert_eq!((0..COUNT).filter(|at| deep(*at) == 31).count(), COUNT - 31);
            let children = catalog.entries.iter().map(|entry| entry.children.len());
            assert_eq!(children.sum::<usize>(), COUNT - 1, "none is lost");
        }
    }

    // spec: docs/specs/items.md#11
    #[test]
    fn the_user_wins_over_the_rules() {
        let near = item("disk:tide", "", Tier::Here, "git:tide");
        let far = item("web:tide", "", Tier::Mine, "git:tide");
        let rule = |when: &str, hide, boost| Rule {
            when: when.into(),
            hide,
            boost,
            tags: vec!["seen".to_string()],
            ..Rule::default()
        };
        let rules = [rule("tide", Some(true), None), rule("in:disk", None, Some(3))];
        let items = [near.clone(), far.clone()];
        let ruled = &list(&items, &Marks::new(), &rules).entries[0];
        assert_eq!((&ruled.hidden, ruled.boost), (&Some(Hidden::Rule("tide".into())), 3));
        assert_eq!(ruled.item.tags, ["seen"], "a tag comes once");
        // The first name of a thing counts most, the other one fills the gaps.
        let marks = Marks::from([
            (near.id, Mark { hidden: Some(false), opened: Some(9), ..Mark::default() }),
            (
                far.id,
                Mark {
                    hidden: Some(true),
                    opened: Some(3),
                    name: Some("Tides".to_string()),
                    note: Some("far".to_string()),
                    ..Mark::default()
                },
            ),
        ]);
        let catalog = list(&items, &marks, &rules);
        let entry = &catalog.entries[0];
        assert_eq!((&entry.hidden, entry.item.recent()), (&None, Some(9)));
        assert_eq!((entry.item.name.as_str(), entry.note.as_deref()), ("Tides", Some("far")));
        let said = Mark::of(&catalog.names(&entry.item.id), &marks);
        assert_eq!((said.hidden, said.note), (Some(false), entry.note.clone()), "the edit agrees");
    }

    // spec: docs/specs/list.md#8
    #[test]
    fn the_strongest_reason_hides_an_item() {
        let clone = item("disk:tide", "", Tier::Here, "git:tide");
        let page = item("web:tide", "", Tier::Mine, "git:tide");
        let rule = |when: &str, hide| Rule { when: when.into(), hide, ..Rule::default() };
        let tags = |when: &str| Rule { tags: vec!["work".to_string()], ..rule(when, None) };
        let hide = rule("tide", Some(true));
        let by_rule = Some(Hidden::Rule("tide".into()));
        for (rules, mark, why) in [
            (vec![], None, None),
            (vec![hide.clone(), rule("in:disk", None)], None, by_rule),
            (vec![hide.clone(), rule("in:disk", Some(false))], None, None),
            (vec![hide], Some(false), None),
            // Under the other name of the thing.
            (vec![], Some(true), Some(Hidden::ByUser)),
            // A tag that comes later hides nothing.
            (vec![rule("#work", Some(true)), tags("tide")], None, None),
        ] {
            let mark = Mark { hidden: mark, ..Mark::default() };
            let marks = Marks::from([(page.id.clone(), mark)]);
            let catalog = list(&[clone.clone(), page.clone()], &marks, &rules);
            assert_eq!(catalog.entries[0].hidden, why, "{rules:?}");
        }
    }
}
