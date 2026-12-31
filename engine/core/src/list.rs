//! The rows of the list: which items show, in which order, how deep, and what
//! is folded. The front end keeps an [`Ask`] and draws a [`View`].

// spec: docs/specs/list.md

use crate::{
    catalog::Catalog,
    config::Sort,
    item::{flag, kind, Item, ItemId},
    query::{Query, Test},
    rank::{self, Match, Word},
};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    ops::Range,
};

pub use crate::list_complete::{chips, complete, Completion};
pub use crate::list_rules::{
    rule_matches, suggest_rules, why_hidden, HiddenReason, Matches, Suggested,
};

/// Of the children that show only because their parent fits, this many show.
const ALONG: usize = 5;

/// What the user asked for.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub text: String,
    pub sort: Sort,
    /// Show groups, such as owner folders, as the first level.
    pub group: bool,
    /// What the user folded or unfolded by hand: `true` is open.
    pub open: HashMap<ItemId, bool>,
    /// The searches behind each `view:`, by its word.
    pub views: HashMap<String, Vec<Query>>,
    /// The list is only about what belongs to this item.
    pub inside: Option<ItemId>,
    /// Every part has a line of its own.
    pub split: bool,
    /// Parents that show every child, also those that the search leaves out.
    pub all: HashSet<ItemId>,
    pub now: i64,
}

impl Ask {
    /// Whether an item is what was asked for, whatever its name. Parents that
    /// only lead to one are not.
    pub fn filters(&self, item: &Item) -> bool {
        let (views, query) = in_views(Query::parse(&self.text), &self.views);
        query.filters(item, self.now) && views.iter().all(|view| is_in(view, item, self.now))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Item(ItemRow),
    /// "Show 7 more" below a parent.
    More {
        parent: usize,
        hidden: usize,
        depth: usize,
    },
    /// A quiet line between parts of the list, such as "Did you mean".
    Title(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ItemRow {
    /// In `Catalog::entries`.
    pub entry: usize,
    pub depth: usize,
    /// `None` for an item without children.
    pub open: Option<bool>,
    /// Children that fit the search, and all of them.
    pub children: (usize, usize),
    /// The bytes of the name that the search found.
    pub hits: Vec<Range<usize>>,
    /// The search found it only by what is inside of it.
    pub inside: bool,
    /// The child that makes this row recent, while it is folded.
    pub because: Option<usize>,
    /// Its other sides, which stand on this line.
    pub parts: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub rows: Vec<Row>,
    /// Items that fit, without the parents that only lead to them.
    pub found: usize,
    pub total: usize,
}

impl View {
    pub fn of(catalog: &Catalog, ask: &Ask) -> Self {
        let query = Query::parse(&ask.text);
        let (views, query) = in_views(query, &ask.views);
        let words = query.terms.iter().filter_map(|term| match &term.test {
            Test::Text { text, exact } if !term.not => Some(Word { text, exact: *exact }),
            _ => None,
        });
        let words = words.collect::<Vec<_>>();
        let inside = ask.inside.as_ref().and_then(|id| catalog.at(id));
        let inside = inside.map(|at| Inside::of(catalog, at));
        let searching = !query.is_empty() || !views.is_empty();
        let fitting = |typos| {
            let mut fits =
                fitting(catalog, &query, &words, inside.as_ref(), searching, typos, ask.now);
            for (fit, entry) in fits.iter_mut().zip(&catalog.entries) {
                if !views.iter().all(|view| is_in(view, &entry.item, ask.now)) {
                    *fit = None;
                }
            }
            fits
        };
        let mut fits = fitting(false);
        let typos = !words.is_empty() && fits.iter().all(Option::is_none);
        if typos {
            fits = fitting(true);
        }
        let found = fits.iter().flatten().count();
        let mut rows = Vec::new();
        if found > 0 {
            if typos {
                rows.push(Row::Title("Did you mean".to_string()));
            }
            let branches = vec![Branch::default(); fits.len()];
            let by_score = !words.is_empty();
            let first = inside.map(|inside| inside.first);
            List { catalog, ask, searching, by_score, fits, branches }.rows(first, &mut rows);
        }
        Self { rows, found, total: catalog.entries.len() }
    }

    fn depth(&self, at: usize) -> Option<usize> {
        match self.rows.get(at)? {
            Row::Item(ItemRow { depth, .. }) | Row::More { depth, .. } => Some(*depth),
            Row::Title(_) => None,
        }
    }

    fn is_item(&self, at: usize) -> bool {
        matches!(self.rows[at], Row::Item(_))
    }

    /// The row of the parent, for pressing `Left` on a leaf or a folded child.
    pub fn parent_row(&self, at: usize) -> Option<usize> {
        let depth = self.depth(at)?;
        (0..at).rev().find(|&at| self.is_item(at) && self.depth(at) < Some(depth))
    }

    /// The next row on this level with the same parent.
    pub fn next_sibling(&self, at: usize) -> Option<usize> {
        self.sibling(at, at + 1..self.rows.len())
    }

    /// The one before on this level with the same parent.
    pub fn prev_sibling(&self, at: usize) -> Option<usize> {
        self.sibling(at, (0..at).rev())
    }

    fn sibling(&self, at: usize, mut rows: impl Iterator<Item = usize>) -> Option<usize> {
        let depth = self.depth(at)?;
        // One that is less deep belongs to another parent.
        let next = rows.find(|&at| self.is_item(at) && self.depth(at) <= Some(depth))?;
        (self.depth(next) == Some(depth)).then_some(next)
    }
}

/// Take the `view:` terms out of a query, each with whether it is turned around
/// and its searches. A name that nobody knows finds nothing.
fn in_views(query: Query, views: &HashMap<String, Vec<Query>>) -> (Vec<(bool, &[Query])>, Query) {
    let mut asked = Vec::new();
    let mut rest = Query::default();
    for term in query.terms {
        match &term.test {
            Test::Says { key, values, .. } if key == "view:" => {
                let known = values.first().and_then(|name| views.get(&name.to_lowercase()));
                asked.push((term.not, known.map_or(&[][..], Vec::as_slice)));
            }
            _ => rest.terms.push(term),
        }
    }
    (asked, rest)
}

fn is_in((not, searches): &(bool, &[Query]), item: &Item, now: i64) -> bool {
    searches.iter().any(|query| query.matches(item, now)) != *not
}

/// The list from inside of one item.
struct Inside {
    /// What hangs on it or is linked to it.
    first: Vec<usize>,
    /// These and all that is below them.
    all: HashSet<usize>,
}

impl Inside {
    fn of(catalog: &Catalog, at: usize) -> Self {
        let entry = &catalog.entries[at];
        let mut first = entry.children.clone();
        first.extend(entry.links.iter().filter(|link| !entry.children.contains(link)));
        let (mut all, mut open) = (HashSet::new(), first.clone());
        while let Some(at) = open.pop() {
            if all.insert(at) {
                open.extend(&catalog.entries[at].children);
            }
        }
        Self { first, all }
    }
}

/// How each entry fits the search.
fn fitting(
    catalog: &Catalog,
    query: &Query,
    words: &[Word<'_>],
    inside: Option<&Inside>,
    searching: bool,
    typos: bool,
    now: i64,
) -> Vec<Option<Match>> {
    let index = catalog.index();
    let entries = catalog.entries.iter().enumerate().map(|(at, entry)| {
        if inside.is_some_and(|inside| !inside.all.contains(&at)) {
            return None;
        }
        let near = inside.is_some_and(|inside| inside.first.contains(&at));
        // A part has its place on a line. Without one, such as a pull request
        // of a repo that is not here, it would only stand in the way.
        let holder = entry.parent.map(|at| catalog.entries[at].item.kind.as_str());
        let lost = entry.item.part && holder.is_none_or(kind::only_holds);
        let aside = entry.item.aside || lost;
        let shows = searching || !entry.hidden && (near || !aside);
        let fits = shows && query.filters(&entry.item, now);
        fits.then(|| rank::score(entry, index.places(at), words, typos, now))?
    });
    let mut fits = entries.collect::<Vec<_>>();
    // A worktree does not fit because its repo has the word: it only comes
    // along. Without that, a repo would bury the list below its worktrees.
    let own = |fit: &Option<Match>| fit.as_ref().is_some_and(|fit| fit.own);
    let owns = fits.iter().map(own).collect::<Vec<_>>();
    for (at, fit) in fits.iter_mut().enumerate() {
        if !owns[at] && catalog.above(at).any(|above| owns[above]) {
            *fit = None;
        }
        // A shelf is in the way of a search, unless the search is for it.
        let shelf = catalog.entries[at].item.kind == kind::SHELF;
        if shelf && searching && (words.is_empty() || !owns[at]) {
            *fit = None;
        }
    }
    fits
}

/// What counts of an entry and everything below it.
#[derive(Clone, Default)]
struct Branch {
    /// `None` when nothing in here fits. A repo with a good child is as good as
    /// the child.
    score: Option<i32>,
    /// The latest time.
    time: i64,
    /// The child with that time, when it is not the entry itself.
    because: Option<usize>,
}

struct List<'a> {
    catalog: &'a Catalog,
    ask: &'a Ask,
    searching: bool,
    /// The query has words, so the best match comes first.
    by_score: bool,
    fits: Vec<Option<Match>>,
    branches: Vec<Branch>,
}

impl List<'_> {
    /// `inside` holds the first level when it is not that of the whole list.
    fn rows(mut self, inside: Option<Vec<usize>>, rows: &mut Vec<Row>) {
        // Parents before their children.
        let mut order = self.catalog.roots.clone();
        let mut next = 0;
        while let Some(&at) = order.get(next) {
            order.extend(&self.catalog.entries[at].children);
            next += 1;
        }
        for &at in order.iter().rev() {
            self.branches[at] = self.branch(at);
        }
        let mut first = Vec::new();
        // A group can hold groups, such as company/team/repo.
        let mut open = inside.unwrap_or_else(|| self.catalog.roots.clone());
        while let Some(at) = open.pop() {
            let entry = &self.catalog.entries[at];
            let through = match entry.item.kind.as_str() {
                kind::GROUP => !self.ask.group,
                kind::SHELF => self.searching && self.fits[at].is_none(),
                _ => false,
            };
            match through {
                true => open.extend(&entry.children),
                false => first.push(at),
            }
        }
        first.retain(|at| self.branches[*at].score.is_some());
        let mut first = self.sorted(first, self.by_score);
        if !self.searching {
            // Always in the same place, in the order of the sources.
            let is_shelf = |at: usize| self.catalog.entries[at].item.kind == kind::SHELF;
            first.sort_by_key(|&at| if is_shelf(at) { at } else { usize::MAX });
        }
        for at in first {
            self.node(at, 0, rows);
        }
    }

    /// Those of its children are there already.
    fn branch(&self, at: usize) -> Branch {
        let entry = &self.catalog.entries[at];
        let item = &entry.item;
        let own = match self.ask.sort {
            Sort::Recent | Sort::Name => item.recent(),
            Sort::Opened => item.opened,
            Sort::Changed => item.changed,
            Sort::Created => item.created,
        };
        let own = own.unwrap_or(0);
        let below = entry.children.iter().filter_map(|&child| self.branches[child].score);
        let score = below.chain(self.fits[at].as_ref().map(|fit| fit.score)).max();
        // Nobody expects Enter to open what they hid.
        let hidden = |child: usize| self.catalog.entries[child].hidden && !entry.hidden;
        let children = entry.children.iter().filter(|child| !hidden(**child));
        let newest = children.min_by_key(|child| Reverse(self.branches[**child].time));
        match newest.filter(|child| self.branches[**child].time > own) {
            Some(&child) => Branch { score, time: self.branches[child].time, because: Some(child) },
            None => Branch { score, time: own, because: None },
        }
    }

    fn is_on_shelf(&self, at: usize) -> bool {
        let entries = &self.catalog.entries;
        entries[at].parent.is_some_and(|at| entries[at].item.kind == kind::SHELF)
    }

    fn sorted(&self, mut items: Vec<usize>, by_score: bool) -> Vec<usize> {
        // Nobody looks for what they copied last by its name.
        if !by_score && items.iter().all(|&at| self.is_on_shelf(at)) {
            items.sort_by_key(|&at| {
                let entry = &self.catalog.entries[at];
                Reverse((entry.boost, entry.item.is(flag::KEPT), entry.item.recent()))
            });
            return items;
        }
        let key = |at: usize| {
            let entry = &self.catalog.entries[at];
            let worth = if by_score { self.branches[at].score } else { Some(entry.boost) };
            let time = if self.ask.sort == Sort::Name { 0 } else { self.branches[at].time };
            (Reverse(worth), entry.item.tier, Reverse(time))
        };
        let name = |at: usize| {
            let name = self.catalog.entries[at].item.name.bytes();
            name.map(|byte| byte.to_ascii_lowercase())
        };
        items.sort_by(|&a, &b| key(a).cmp(&key(b)).then_with(|| name(a).cmp(name(b))));
        items
    }

    /// The children that stand on the line of their parent: one of each kind.
    /// What the search found has a line of its own.
    fn parts(&self, at: usize, along: bool) -> Vec<usize> {
        if self.ask.split {
            return Vec::new();
        }
        let entries = &self.catalog.entries;
        let children = entries[at].children.iter().copied();
        let children = children.filter(|&child| {
            let entry = &entries[child];
            entry.item.part && !entry.item.aside && !entry.hidden
        });
        let children = children.collect::<Vec<_>>();
        let kind = |child: usize| entries[child].item.kind.as_str();
        let alone =
            |child: usize| children.iter().filter(|one| kind(**one) == kind(child)).count() == 1;
        let found = |child: usize| self.searching && !along && self.fits[child].is_some();
        let mut parts = children.clone();
        parts.retain(|&child| alone(child) && !found(child));
        // The same kinds stand in the same order on every line.
        parts.sort_by_key(|&child| kind(child));
        parts
    }

    /// An entry and what shows below it.
    fn node(&self, at: usize, depth: usize, rows: &mut Vec<Row>) {
        let entry = &self.catalog.entries[at];
        // Nothing in here fits, so it only comes along with its parent.
        let along = self.branches[at].score.is_none();
        let children = entry.children.iter().copied();
        let (fit, mut rest) =
            children.partition::<Vec<_>, _>(|child| self.branches[*child].score.is_some());
        if !self.searching {
            // What does not fit is hidden, and does not come when this unfolds.
            rest.clear();
        }
        let parts = self.parts(at, along);
        let is_line = |child: &usize| !parts.contains(child);
        let fit = fit.into_iter().filter(is_line).collect::<Vec<_>>();
        rest.retain(is_line);
        let lines = entry.children.iter().filter(|child| {
            is_line(child) && (self.searching || !self.catalog.entries[**child].item.aside)
        });
        let lines = lines.count();
        let by_hand = self.ask.open.get(&entry.item.id).copied();
        let has_children = !(fit.is_empty() && rest.is_empty());
        let open = has_children.then(|| by_hand.unwrap_or(self.searching && !along));
        // Also when only the search opened it: that must not change what the row
        // stands for.
        let folded = has_children && by_hand != Some(true);
        rows.push(Row::Item(ItemRow {
            entry: at,
            depth,
            open,
            children: (fit.len(), lines),
            hits: self.fits[at].iter().flat_map(|fit| fit.hits.clone()).collect(),
            inside: self.fits[at].as_ref().is_some_and(|fit| fit.inside),
            because: self.branches[at].because.filter(|_| folded),
            parts,
        }));
        if open != Some(true) {
            return;
        }
        let some = if along || self.ask.all.contains(&entry.item.id) {
            rest.len()
        } else if !fit.is_empty() {
            0
        } else {
            rest.retain(|child| !self.catalog.entries[*child].hidden);
            ALONG
        };
        let hidden = rest.len().saturating_sub(some);
        let fit = self.sorted(fit, self.by_score);
        let rest = self.sorted(rest, false);
        for child in fit.into_iter().chain(rest.into_iter().take(some)) {
            self.node(child, depth + 1, rows);
        }
        if hidden > 0 {
            rows.push(Row::More { parent: at, hidden, depth: depth + 1 });
        }
    }
}

#[cfg(test)]
mod tests;
