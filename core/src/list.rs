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
                }
            } else {
                fits[at] = true;
                scores[at] = rank::base_signals(entry, ask.now);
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

        let mut roots = Vec::new();
        for &root in &catalog.roots {
            if ask.group || catalog.entries[root].item.kind != kind::GROUP {
                roots.push(root);
            } else {
                roots.extend(&catalog.entries[root].children);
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
        let has_children = total_children > 0;
        let default_open = self.searching && (fit > 0 || self.fits[at]);
        let open = has_children.then(|| {
            let id = &self.catalog.entries[at].item.id;
            self.ask.open.get(id).copied().unwrap_or(default_open)
        });
        let because = self.time(at).1.filter(|_| open == Some(false));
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
            for child in rest {
                self.emit_unmatched(rows, child, depth + 1);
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
mod tests {
    use super::*;
    use crate::{
        catalog::{build, Marks},
        config::Rule,
        item::{Item, Tier},
    };

    const NOW: i64 = 1_798_300_000;

    fn sample_catalog() -> Catalog {
        let mut group = Item::new(ItemId::path("/code/acorn"), kind::GROUP, "acorn");
        group.path = Some("/code/acorn".to_string());

        let mut tidepool = Item::new(ItemId::path("/code/acorn/tidepool"), kind::REPO, "tidepool");
        tidepool.parent = Some(group.id.clone());
        tidepool.prefix = Some("acorn/".to_string());
        tidepool.path = Some("/code/acorn/tidepool".to_string());
        tidepool.about = Some("Realtime tide charts".to_string());
        tidepool.tags = vec!["maps".to_string(), "lang/rust".to_string()];
        tidepool
            .facts
            .insert("lang".to_string(), "Rust".to_string());
        tidepool.changed = Some(NOW - 10_000);

        let mut wt_main = Item::new(
            ItemId::path("/code/acorn/tidepool/main"),
            kind::WORKTREE,
            "main",
        );
        wt_main.parent = Some(tidepool.id.clone());
        wt_main.path = Some("/code/acorn/tidepool/main".to_string());
        wt_main.changed = Some(NOW - 5_000);

        let mut wt_moon = Item::new(
            ItemId::path("/code/acorn/tidepool/moon-phase"),
            kind::WORKTREE,
            "moon-phase",
        );
        wt_moon.parent = Some(tidepool.id.clone());
        wt_moon.path = Some("/code/acorn/tidepool/moon-phase".to_string());
        wt_moon.flags.insert("dirty".to_string());
        wt_moon
            .facts
            .insert("branch".to_string(), "feat/moon-phase".to_string());
        wt_moon.changed = Some(NOW - 1_000);

        let mut wt_dst = Item::new(
            ItemId::path("/code/acorn/tidepool/dst-offset"),
            kind::WORKTREE,
            "dst-offset",
        );
        wt_dst.parent = Some(tidepool.id.clone());
        wt_dst.path = Some("/code/acorn/tidepool/dst-offset".to_string());
        wt_dst.changed = Some(NOW - 20_000);

        let mut tide_docs = Item::new(
            ItemId::path("/code/acorn/tidepool-docs"),
            kind::REPO,
            "tidepool-docs",
        );
        tide_docs.parent = Some(group.id.clone());
        tide_docs.prefix = Some("acorn/".to_string());
        tide_docs.path = Some("/code/acorn/tidepool-docs".to_string());
        tide_docs.about = Some("Documentation for tidepool".to_string());
        tide_docs.tags = vec!["docs".to_string()];
        tide_docs.changed = Some(NOW - 8_000);

        let mut lantern = Item::new(ItemId::path("/code/acorn/lantern"), kind::REPO, "lantern");
        lantern.parent = Some(group.id.clone());
        lantern.prefix = Some("acorn/".to_string());
        lantern.path = Some("/code/acorn/lantern".to_string());
        lantern.tags = vec!["web".to_string()];
        lantern
            .facts
            .insert("lang".to_string(), "TypeScript".to_string());
        lantern.changed = Some(NOW - 3_000);

        let mut remote = Item::new(ItemId::new("github:acorn/barnacle"), kind::REPO, "barnacle");
        remote.prefix = Some("acorn/".to_string());
        remote.tier = Tier::Mine;
        remote.flags.insert("remote".to_string());
        remote.changed = Some(NOW - 500);

        let items = [
            ("code", &group),
            ("code", &tidepool),
            ("code", &wt_main),
            ("code", &wt_moon),
            ("code", &wt_dst),
            ("code", &tide_docs),
            ("code", &lantern),
            ("github", &remote),
        ];
        build(items, &Marks::new(), &[], NOW)
    }

    fn row_ids<'a>(catalog: &'a Catalog, view: &View) -> Vec<(&'a str, usize)> {
        view.rows
            .iter()
            .filter_map(|row| match row {
                Row::Item(item) => {
                    Some((catalog.entries[item.entry].item.name.as_str(), item.depth))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn walkthrough_search_a_repo_fold_it_and_go_to_the_next_one() {
        let catalog = sample_catalog();
        let mut ask = Ask {
            now: NOW,
            ..Ask::default()
        };

        // 1. Empty query: repos collapsed, owner group hidden, `because` points to moon-phase.
        let empty = View::of(&catalog, &ask);
        assert!(empty
            .rows
            .iter()
            .all(|row| matches!(row, Row::Item(item) if item.depth == 0)));
        let tide_row = empty
            .rows
            .iter()
            .find_map(|row| match row {
                Row::Item(item) if catalog.entries[item.entry].item.name == "tidepool" => {
                    Some(item)
                }
                _ => None,
            })
            .expect("tidepool present");
        assert_eq!(tide_row.open, Some(false));
        let because = tide_row.because.expect("moon-phase drove recency");
        assert_eq!(catalog.entries[because].item.name, "moon-phase");

        // 2. Search "tidepool": tidepool ranks #1 with hits, auto-expands its 3 worktrees,
        //    and tidepool-docs sits right below the expanded subtree.
        ask.text = "tidepool".to_string();
        let searched = View::of(&catalog, &ask);
        assert_eq!(
            row_ids(&catalog, &searched),
            vec![
                ("tidepool", 0),
                ("moon-phase", 1),
                ("main", 1),
                ("dst-offset", 1),
                ("tidepool-docs", 0),
            ]
        );
        let Row::Item(first) = &searched.rows[0] else {
            panic!("expected item row");
        };
        assert_eq!(first.open, Some(true));
        assert_eq!(first.hits, vec![0..8]);
        // Opt+Down from tidepool skips worktrees straight to tidepool-docs.
        assert_eq!(searched.next_sibling(0), Some(4));
        assert_eq!(searched.prev_sibling(4), Some(0));
        // Left from a worktree jumps to its parent row.
        assert_eq!(searched.parent_row(2), Some(0));

        // 3. Press Left on tidepool to fold it.
        ask.open.insert(ItemId::path("/code/acorn/tidepool"), false);
        let folded = View::of(&catalog, &ask);
        assert_eq!(
            row_ids(&catalog, &folded),
            vec![("tidepool", 0), ("tidepool-docs", 0)]
        );
        // 4. Press Down: row 1 is now directly the next repo (`tidepool-docs`).
        let Row::Item(next) = &folded.rows[1] else {
            panic!("expected next repo");
        };
        assert_eq!(catalog.entries[next.entry].item.name, "tidepool-docs");
    }

    #[test]
    fn partial_child_match_shows_more_row_and_all_expands_it() {
        let catalog = sample_catalog();
        let mut ask = Ask {
            text: "moon".to_string(),
            now: NOW,
            ..Ask::default()
        };
        let view = View::of(&catalog, &ask);
        assert_eq!(view.rows.len(), 3);
        let Row::Item(parent) = &view.rows[0] else {
            panic!("parent row");
        };
        assert_eq!(catalog.entries[parent.entry].item.name, "tidepool");
        assert_eq!(parent.children, (1, 3));
        assert!(matches!(
            view.rows[2],
            Row::More {
                hidden: 2,
                depth: 1,
                ..
            }
        ));

        // Activating "Show 2 more" reveals the remaining worktrees.
        ask.all.insert(ItemId::path("/code/acorn/tidepool"));
        let expanded = View::of(&catalog, &ask);
        assert_eq!(
            row_ids(&catalog, &expanded),
            vec![
                ("tidepool", 0),
                ("moon-phase", 1),
                ("main", 1),
                ("dst-offset", 1),
            ]
        );
    }

    #[test]
    fn typo_fallback_shows_did_you_mean_and_respects_filters() {
        let catalog = sample_catalog();
        let ask = Ask {
            text: "tdie".to_string(),
            now: NOW,
            ..Ask::default()
        };
        let view = View::of(&catalog, &ask);
        assert_eq!(
            view.rows.first(),
            Some(&Row::Title("Did you mean".to_string()))
        );
        assert!(row_ids(&catalog, &view)
            .iter()
            .any(|(name, _)| *name == "tidepool"));

        // Filters still hold in typo fallback: `#web` excludes `tidepool`.
        let filtered = View::of(
            &catalog,
            &Ask {
                text: "tdie #web".to_string(),
                now: NOW,
                ..Ask::default()
            },
        );
        assert!(filtered.rows.is_empty());
    }

    #[test]
    fn boost_tier_and_group_ordering_work() {
        let mut catalog = sample_catalog();
        let rules = [Rule {
            when: "lantern".to_string(),
            boost: Some(5),
            ..Rule::default()
        }];
        let items: Vec<(String, Item)> = catalog
            .entries
            .iter()
            .map(|e| (e.sources[0].clone(), e.item.clone()))
            .collect();
        catalog = build(
            items.iter().map(|(s, i)| (s.as_str(), i)),
            &Marks::new(),
            &rules,
            NOW,
        );

        let view = View::of(
            &catalog,
            &Ask {
                now: NOW,
                ..Ask::default()
            },
        );
        let names = row_ids(&catalog, &view);
        assert_eq!(names[0].0, "lantern", "boosted repo comes first");
        assert_eq!(
            names.last().expect("last").0,
            "barnacle",
            "remote tier comes after local"
        );

        let grouped = View::of(
            &catalog,
            &Ask {
                group: true,
                now: NOW,
                ..Ask::default()
            },
        );
        assert!(row_ids(&catalog, &grouped)
            .iter()
            .any(|(name, depth)| *name == "acorn" && *depth == 0));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn benchmark_5000_items_under_3ms_in_release() {
        let mut items = Vec::with_capacity(5_000);
        let langs = ["Rust", "TypeScript", "Go", "Python", "Swift"];
        let tags = ["web", "cli", "maps", "infra", "docs"];

        for org in 0..20 {
            let gid = ItemId::path(&format!("/code/org-{org}"));
            let mut g = Item::new(gid.clone(), kind::GROUP, format!("org-{org}"));
            g.path = Some(format!("/code/org-{org}"));
            items.push(("code".to_string(), g));
        }

        // 1,245 repos * 4 items (1 repo + 3 worktrees) = 4,980 + 20 groups = 5,000 items.
        for r in 0..1_245 {
            let org = r % 20;
            let local = r < 400;
            let repo_name = format!("project-{r:04}-{}", tags[r % tags.len()]);
            let rid = if local {
                ItemId::path(&format!("/code/org-{org}/{repo_name}"))
            } else {
                ItemId::new(format!("github:org-{org}/{repo_name}"))
            };
            let mut repo = Item::new(rid.clone(), kind::REPO, repo_name.clone());
            repo.parent = Some(ItemId::path(&format!("/code/org-{org}")));
            repo.prefix = Some(format!("org-{org}/"));
            if local {
                repo.path = Some(format!("/code/org-{org}/{repo_name}"));
                repo.flags.insert("local".to_string());
                repo.tier = Tier::Here;
            } else {
                repo.flags.insert("remote".to_string());
                repo.tier = if r < 700 { Tier::Mine } else { Tier::Ours };
            }
            repo.tags.push(tags[r % tags.len()].to_string());
            repo.facts
                .insert("lang".to_string(), langs[r % langs.len()].to_string());
            repo.about = Some(format!("Service {r} for {}", langs[r % langs.len()]));
            repo.changed = Some(NOW - (r as i64) * 1_000);
            items.push((if local { "code" } else { "github" }.to_string(), repo));

            for w in 0..3 {
                let wname = if w == 0 {
                    "main".to_string()
                } else {
                    format!("feat-branch-{w}-{r}")
                };
                let wid = ItemId::path(&format!("/code/org-{org}/{repo_name}/{wname}"));
                let mut wt = Item::new(wid, kind::WORKTREE, wname.clone());
                wt.parent = Some(rid.clone());
                wt.path = Some(format!("/code/org-{org}/{repo_name}/{wname}"));
                wt.changed = Some(NOW - ((r * 3 + w) as i64) * 500);
                items.push(("code".to_string(), wt));
            }
        }

        let catalog = build(
            items.iter().map(|(s, i)| (s.as_str(), i)),
            &Marks::new(),
            &[],
            NOW,
        );
        assert_eq!(catalog.entries.len(), 5_000);

        let queries = [
            "",
            "p",
            "proj",
            "proj-0123",
            "org-5 maps",
            "@org-3 lang:rust",
            "feat-branch-1",
            "prjoect", // typo fallback
        ];
        // Warm up once, then measure 5 iterations per query.
        for q in &queries {
            let _ = View::of(
                &catalog,
                &Ask {
                    text: (*q).to_string(),
                    now: NOW,
                    ..Ask::default()
                },
            );
        }

        let runs = 5;
        let mut total_rows = 0usize;
        let mut sum_ms = 0.0_f64;
        for q in &queries {
            let start = std::time::Instant::now();
            let mut last_rows = 0usize;
            for _ in 0..runs {
                let view = View::of(
                    &catalog,
                    &Ask {
                        text: (*q).to_string(),
                        now: NOW,
                        ..Ask::default()
                    },
                );
                last_rows = view.rows.len();
                total_rows += last_rows;
            }
            let per_ms = start.elapsed().as_secs_f64() * 1_000.0 / runs as f64;
            sum_ms += per_ms;
            println!("bench 5000 items query={q:?} -> {last_rows} rows in {per_ms:.3} ms");
        }
        let avg_ms = sum_ms / queries.len() as f64;
        println!("bench 5000 items average: {avg_ms:.3} ms");
        assert!(total_rows > 0);
        // Enforce the < 3 ms budget in release builds; debug builds just verify it runs.
        if !cfg!(debug_assertions) {
            assert!(
                avg_ms < 3.0,
                "5,000-item View::of average was {avg_ms:.2} ms (budget: < 3.0 ms)"
            );
        }
    }
}
