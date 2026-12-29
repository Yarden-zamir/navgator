//! The rows of the list: which items show, in which order, how deep, and what
//! is folded. The front end keeps an [`Ask`] and draws a [`View`].

use crate::{
    catalog::Catalog,
    config::Sort,
    item::{flag, kind, ItemId},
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
    /// Parents that show every child, also those that the search leaves out.
    pub all: HashSet<ItemId>,
    pub now: i64,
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
    /// The child that makes this row recent, while it is folded.
    pub because: Option<usize>,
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
        let words = query.terms.iter().filter_map(|term| match &term.test {
            Test::Text { text, exact } if !term.not => Some(Word { text, exact: *exact }),
            _ => None,
        });
        let words = words.collect::<Vec<_>>();
        let mut fits = fitting(catalog, &query, &words, false, ask.now);
        let typos = !words.is_empty() && fits.iter().all(Option::is_none);
        if typos {
            fits = fitting(catalog, &query, &words, true, ask.now);
        }
        let found = fits.iter().flatten().count();
        let mut rows = Vec::new();
        if found > 0 {
            if typos {
                rows.push(Row::Title("Did you mean".to_string()));
            }
            let searching = !query.is_empty();
            let branches = vec![Branch::default(); fits.len()];
            let by_score = !words.is_empty();
            List { catalog, ask, searching, by_score, fits, branches }.rows(&mut rows);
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

/// How each entry fits the search.
fn fitting(
    catalog: &Catalog,
    query: &Query,
    words: &[Word<'_>],
    typos: bool,
    now: i64,
) -> Vec<Option<Match>> {
    let entries = catalog.entries.iter().map(|entry| {
        let shows = !(query.is_empty() && entry.hidden);
        let fits = shows && query.filters(&entry.item, now);
        fits.then(|| rank::score(entry, words, typos, now))?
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
        if shelf && !query.is_empty() && (words.is_empty() || !owns[at]) {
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
    fn rows(mut self, rows: &mut Vec<Row>) {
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
        let mut open = self.catalog.roots.clone();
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
            children: (fit.len(), entry.children.len()),
            hits: self.fits[at].iter().flat_map(|fit| fit.hits.clone()).collect(),
            because: self.branches[at].because.filter(|_| folded),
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
