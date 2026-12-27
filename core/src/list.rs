//! The rows of the list: which items show, in which order, how deep, and what
//! is folded. The front end keeps an [`Ask`] and draws a [`View`].

use crate::{
    catalog::Catalog,
    config::Sort,
    item::{kind, ItemId},
    query::{Query, Test},
    rank::{self, Word},
};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

pub use crate::list_complete::{chips, complete, Chip, ChipKind, Completion};
pub use crate::list_rules::{
    rule_count, rule_counts, rule_matches, suggest_rules, why_hidden, HiddenReason, Matches,
    Suggested,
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
        let words: Vec<Word<'_>> = query
            .terms
            .iter()
            .filter_map(|term| match &term.test {
                Test::Text { text, exact } if !term.not => Some(Word {
                    text: text.as_str(),
                    exact: *exact,
                }),
                _ => None,
            })
            .collect();
        let searching = !query.is_empty();
        let has_words = !words.is_empty();
        let count = catalog.entries.len();

        let mut fits = vec![false; count];
        let mut scores = vec![i32::MIN / 4; count];
        let mut hits: Vec<Vec<Range<usize>>> = vec![Vec::new(); count];
        let mut own = vec![!has_words; count];

        for (at, entry) in catalog.entries.iter().enumerate() {
            if !searching && entry.hidden {
                continue;
            }
            if !query.filters(&entry.item, entry.around(ask.now)) {
                continue;
            }
            if has_words {
                if let Some(found) = rank::score_entry(entry, &words, ask.now) {
                    fits[at] = true;
                    scores[at] = found.score;
                    hits[at] = found.hits;
                    own[at] = found.own;
                }
            } else {
                fits[at] = true;
                scores[at] = rank::base_signals(entry, ask.now);
            }
        }

        // A worktree does not fit because its repo has the word: it only comes
        // along. Without that, a repo would bury the list below its worktrees.
        for at in 0..count {
            if fits[at] && !own[at] {
                let mut above = catalog.entries[at].parent;
                while let Some(parent) = above.filter(|parent| !(fits[*parent] && own[*parent])) {
                    above = catalog.entries[parent].parent;
                }
                fits[at] = above.is_none();
            }
        }

        let mut found = fits.iter().filter(|&&f| f).count();
        let mut did_you_mean = false;

        if found == 0 && has_words {
            for (at, entry) in catalog.entries.iter().enumerate() {
                if !query.filters(&entry.item, entry.around(ask.now)) {
                    continue;
                }
                if let Some(score) = rank::score_entry_typo(entry, &words, ask.now) {
                    fits[at] = true;
                    scores[at] = score;
                }
            }
            found = fits.iter().filter(|&&f| f).count();
            did_you_mean = found > 0;
        }

        let mut view = Self {
            rows: Vec::new(),
            found,
            total: count,
        };
        if found == 0 {
            return view;
        }

        let mut roots = catalog.roots.clone();
        if !ask.group {
            // A group can hold groups, such as company/team/repo.
            let mut open = std::mem::take(&mut roots);
            while let Some(at) = open.pop() {
                let entry = &catalog.entries[at];
                match entry.item.kind == kind::GROUP {
                    true => open.extend(&entry.children),
                    false => roots.push(at),
                }
            }
        }

        let mut build = Build {
            catalog,
            ask,
            fits: &fits,
            scores: &scores,
            hits: &mut hits,
            searching,
            has_words,
            leads_cache: vec![None; count],
            best_score_cache: vec![None; count],
            time_cache: vec![None; count],
        };

        if did_you_mean {
            view.rows.push(Row::Title("Did you mean".to_string()));
        }
        build.level(&mut view.rows, &roots, 0);
        view
    }

    /// The row index of the parent of `index`, for pressing `Left` on a leaf
    /// or collapsed child.
    pub fn parent_row(&self, index: usize) -> Option<usize> {
        let depth = self.row_depth(index)?;
        if depth == 0 {
            return None;
        }
        (0..index)
            .rev()
            .find(|&i| matches!(&self.rows[i], Row::Item(item) if item.depth < depth))
    }

    /// The next sibling row at the same depth (skipping subtrees), for `Opt+Down`.
    pub fn next_sibling(&self, index: usize) -> Option<usize> {
        let depth = self.row_depth(index)?;
        for (i, row) in self.rows.iter().enumerate().skip(index + 1) {
            if let Row::Item(item) = row {
                if item.depth < depth {
                    return None;
                }
                if item.depth == depth {
                    return Some(i);
                }
            }
        }
        None
    }

    /// The previous sibling row at the same depth (skipping subtrees), for `Opt+Up`.
    pub fn prev_sibling(&self, index: usize) -> Option<usize> {
        let depth = self.row_depth(index)?;
        for i in (0..index).rev() {
            if let Row::Item(item) = &self.rows[i] {
                if item.depth < depth {
                    return None;
                }
                if item.depth == depth {
                    return Some(i);
                }
            }
        }
        None
    }

    fn row_depth(&self, index: usize) -> Option<usize> {
        match self.rows.get(index)? {
            Row::Item(item) => Some(item.depth),
            Row::More { depth, .. } => Some(*depth),
            Row::Title(_) => None,
        }
    }
}

struct Build<'a> {
    catalog: &'a Catalog,
    ask: &'a Ask,
    fits: &'a [bool],
    scores: &'a [i32],
    hits: &'a mut [Vec<Range<usize>>],
    searching: bool,
    has_words: bool,
    leads_cache: Vec<Option<bool>>,
    best_score_cache: Vec<Option<i32>>,
    time_cache: Vec<Option<(i64, Option<usize>)>>,
}

impl Build<'_> {
    /// The item or something below it fits.
    fn leads(&mut self, at: usize) -> bool {
        if let Some(cached) = self.leads_cache[at] {
            return cached;
        }
        let result = if self.fits[at] {
            true
        } else {
            let children = &self.catalog.entries[at].children;
            let mut any = false;
            for i in 0..children.len() {
                let child = self.catalog.entries[at].children[i];
                if self.leads(child) {
                    any = true;
                    break;
                }
            }
            any
        };
        self.leads_cache[at] = Some(result);
        result
    }

    /// Best search score in this subtree (so a repo with a strong child match
    /// ranks alongside direct matches).
    fn best_score(&mut self, at: usize) -> i32 {
        if let Some(cached) = self.best_score_cache[at] {
            return cached;
        }
        let mut best = if self.fits[at] {
            self.scores[at]
        } else {
            i32::MIN / 4
        };
        let len = self.catalog.entries[at].children.len();
        for i in 0..len {
            let child = self.catalog.entries[at].children[i];
            if self.leads(child) {
                best = best.max(self.best_score(child));
            }
        }
        self.best_score_cache[at] = Some(best);
        best
    }

    /// The latest time in the whole branch, and the direct child that has it.
    fn time(&mut self, at: usize) -> (i64, Option<usize>) {
        if let Some(cached) = self.time_cache[at] {
            return cached;
        }
        let item = &self.catalog.entries[at].item;
        let own = match self.ask.sort {
            Sort::Recent | Sort::Name => item.recent(),
            Sort::Opened => item.opened,
            Sort::Changed => item.changed,
            Sort::Created => item.created,
        };
        let len = self.catalog.entries[at].children.len();
        let mut best: Option<(i64, usize)> = None;
        for i in 0..len {
            let child = self.catalog.entries[at].children[i];
            // Nobody expects Enter to open what they hid.
            if self.catalog.entries[child].hidden && !self.catalog.entries[at].hidden {
                continue;
            }
            let child_time = self.time(child).0;
            if best.is_none_or(|(prev, _)| child_time > prev) {
                best = Some((child_time, child));
            }
        }
        let result = match best {
            Some((time, child)) if time > own.unwrap_or(0) => (time, Some(child)),
            _ => (own.unwrap_or(0), None),
        };
        self.time_cache[at] = Some(result);
        result
    }

    fn sort_indices(&mut self, indices: &mut [usize], use_search_score: bool) {
        // Precompute sort keys so the comparator does zero allocations.
        let mut keyed: Vec<(usize, i32, i32, u8, i64)> = indices
            .iter()
            .map(|&at| {
                let entry = &self.catalog.entries[at];
                let score = if use_search_score {
                    self.best_score(at)
                } else {
                    0
                };
                let time = match self.ask.sort {
                    Sort::Name => 0,
                    _ => self.time(at).0,
                };
                (at, score, entry.boost, entry.item.tier as u8, time)
            })
            .collect();

        let catalog = self.catalog;
        if use_search_score {
            keyed.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| a.3.cmp(&b.3))
                    .then_with(|| b.4.cmp(&a.4))
                    .then_with(|| {
                        cmp_ascii_ci(
                            &catalog.entries[a.0].item.name,
                            &catalog.entries[b.0].item.name,
                        )
                    })
            });
        } else {
            keyed.sort_by(|a, b| {
                b.2.cmp(&a.2)
                    .then_with(|| a.3.cmp(&b.3))
                    .then_with(|| b.4.cmp(&a.4))
                    .then_with(|| {
                        cmp_ascii_ci(
                            &catalog.entries[a.0].item.name,
                            &catalog.entries[b.0].item.name,
                        )
                    })
            });
        }

        for (slot, (at, ..)) in indices.iter_mut().zip(keyed) {
            *slot = at;
        }
    }

    fn level(&mut self, rows: &mut Vec<Row>, items: &[usize], depth: usize) {
        let mut visible: Vec<usize> = Vec::with_capacity(items.len());
        for &at in items {
            if self.leads(at) {
                visible.push(at);
            }
        }
        self.sort_indices(&mut visible, self.has_words);

        for at in visible {
            self.emit_node(rows, at, depth);
        }
    }

    fn emit_node(&mut self, rows: &mut Vec<Row>, at: usize, depth: usize) {
        let total_children = self.catalog.entries[at].children.len();
        let mut matching_children = Vec::new();
        for i in 0..total_children {
            let child = self.catalog.entries[at].children[i];
            if self.leads(child) {
                matching_children.push(child);
            }
        }
        let fit = matching_children.len();
        // Without a search, the hidden ones do not come when it unfolds.
        let has_children = fit > 0 || self.searching && total_children > 0;
        let default_open = self.searching && (fit > 0 || self.fits[at]);
        let open = has_children.then(|| {
            let id = &self.catalog.entries[at].item.id;
            self.ask.open.get(id).copied().unwrap_or(default_open)
        });
        // Also when only the search opened it: that must not change what the row
        // stands for.
        let by_hand = self.ask.open.get(&self.catalog.entries[at].item.id) == Some(&true);
        let because = self.time(at).1.filter(|_| has_children && !by_hand);
        let item_hits = std::mem::take(&mut self.hits[at]);

        rows.push(Row::Item(ItemRow {
            entry: at,
            depth,
            open,
            children: (fit, total_children),
            hits: item_hits,
            because,
        }));

        if open != Some(true) {
            return;
        }

        let show_all = self.ask.all.contains(&self.catalog.entries[at].item.id);
        if !self.searching {
            self.sort_indices(&mut matching_children, false);
            for child in matching_children {
                self.emit_node(rows, child, depth + 1);
            }
        } else if fit > 0 {
            self.sort_indices(&mut matching_children, self.has_words);
            for child in matching_children {
                self.emit_node(rows, child, depth + 1);
            }
            if fit < total_children {
                if show_all {
                    let mut rest: Vec<usize> = self.catalog.entries[at]
                        .children
                        .iter()
                        .copied()
                        .filter(|&child| !self.leads(child))
                        .collect();
                    self.sort_indices(&mut rest, false);
                    for child in rest {
                        self.emit_unmatched(rows, child, depth + 1);
                    }
                } else {
                    rows.push(Row::More {
                        parent: at,
                        hidden: total_children - fit,
                        depth: depth + 1,
                    });
                }
            }
        } else if self.fits[at] {
            // The parent itself matched while none of its children did: show its
            // non-hidden children sorted by the active sort mode.
            let mut rest: Vec<usize> = self.catalog.entries[at]
                .children
                .iter()
                .copied()
                .filter(|&child| show_all || !self.catalog.entries[child].hidden)
                .collect();
            self.sort_indices(&mut rest, false);
            let some = if show_all { rest.len() } else { ALONG };
            let hidden = rest.len().saturating_sub(some);
            for child in rest.into_iter().take(some) {
                self.emit_unmatched(rows, child, depth + 1);
            }
            if hidden > 0 {
                rows.push(Row::More {
                    parent: at,
                    hidden,
                    depth: depth + 1,
                });
            }
        }
    }

    fn emit_unmatched(&mut self, rows: &mut Vec<Row>, at: usize, depth: usize) {
        let total_children = self.catalog.entries[at].children.len();
        let has_children = total_children > 0;
        let open = has_children.then(|| {
            let id = &self.catalog.entries[at].item.id;
            self.ask.open.get(id).copied().unwrap_or(false)
        });
        let because = self.time(at).1.filter(|_| open == Some(false));
        rows.push(Row::Item(ItemRow {
            entry: at,
            depth,
            open,
            children: (0, total_children),
            hits: Vec::new(),
            because,
        }));
        if open == Some(true) {
            let mut children = self.catalog.entries[at].children.clone();
            self.sort_indices(&mut children, false);
            for child in children {
                self.emit_unmatched(rows, child, depth + 1);
            }
        }
    }
}

/// Fast case-insensitive comparison without allocating lowercased Strings.
fn cmp_ascii_ci(a: &str, b: &str) -> std::cmp::Ordering {
    for (left, right) in a.bytes().zip(b.bytes()) {
        let ord = left.to_ascii_lowercase().cmp(&right.to_ascii_lowercase());
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

#[cfg(test)]
mod tests;
