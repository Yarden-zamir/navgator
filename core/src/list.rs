//! The rows of the list: which items show, in which order, how deep, and what
//! is folded. The front end keeps an [`Ask`] and draws a [`View`].

use crate::{
    catalog::{Catalog, Entry},
    config::Sort,
    item::{kind, ItemId},
    query::Query,
};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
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

/// A way to go on with the text at the cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    /// Replace these bytes of the text.
    pub range: Range<usize>,
    pub text: String,
    /// Such as "12 items".
    pub about: String,
}

impl View {
    pub fn of(catalog: &Catalog, ask: &Ask) -> Self {
        let query = Query::parse(&ask.text);
        let shows = |entry: &Entry| {
            (!entry.hidden
                || !query.is_empty() && query.matches(&entry.item, entry.around(ask.now)))
                && query.matches(&entry.item, entry.around(ask.now))
        };
        let fits = catalog.entries.iter().map(shows).collect::<Vec<_>>();
        let mut view = Self {
            rows: Vec::new(),
            found: fits.iter().filter(|fits| **fits).count(),
            total: catalog.entries.len(),
        };
        let mut roots = Vec::new();
        for &root in &catalog.roots {
            if ask.group || catalog.entries[root].item.kind != kind::GROUP {
                roots.push(root);
            } else {
                roots.extend(&catalog.entries[root].children);
            }
        }
        let build = Build {
            catalog,
            ask,
            fits: &fits,
            searching: !query.is_empty(),
        };
        build.level(&mut view.rows, &roots, 0);
        view
    }
}

struct Build<'a> {
    catalog: &'a Catalog,
    ask: &'a Ask,
    fits: &'a [bool],
    searching: bool,
}

impl Build<'_> {
    /// The item or something below it fits.
    fn leads(&self, at: usize) -> bool {
        self.fits[at]
            || self.catalog.entries[at]
                .children
                .iter()
                .any(|&child| self.leads(child))
    }

    /// The latest time in the whole branch, and the child that has it.
    fn time(&self, at: usize) -> (i64, Option<usize>) {
        let item = &self.catalog.entries[at].item;
        let own = match self.ask.sort {
            Sort::Recent | Sort::Name => item.recent(),
            Sort::Opened => item.opened,
            Sort::Changed => item.changed,
            Sort::Created => item.created,
        };
        let children = self.catalog.entries[at].children.iter();
        let best = children
            .map(|&child| (self.time(child).0, child))
            .max_by_key(|(time, _)| *time);
        match best {
            Some((time, child)) if time > own.unwrap_or(0) => (time, Some(child)),
            _ => (own.unwrap_or(0), None),
        }
    }

    fn level(&self, rows: &mut Vec<Row>, items: &[usize], depth: usize) {
        let mut items = items
            .iter()
            .copied()
            .filter(|&at| self.leads(at))
            .collect::<Vec<_>>();
        items.sort_by_cached_key(|&at| {
            let entry = &self.catalog.entries[at];
            let name = entry.item.name.to_lowercase();
            let time = match self.ask.sort {
                Sort::Name => 0,
                _ => self.time(at).0,
            };
            (-entry.boost, entry.item.tier, -time, name)
        });
        for at in items {
            let entry = &self.catalog.entries[at];
            let fit = entry
                .children
                .iter()
                .filter(|&&child| self.leads(child))
                .count();
            let open = (!entry.children.is_empty()).then(|| {
                let by_hand = self.ask.open.get(&entry.item.id).copied();
                by_hand.unwrap_or(self.searching && fit > 0)
            });
            rows.push(Row::Item(ItemRow {
                entry: at,
                depth,
                open,
                children: (fit, entry.children.len()),
                hits: Vec::new(),
                because: self.time(at).1.filter(|_| open == Some(false)),
            }));
            if open == Some(true) {
                self.level(rows, &entry.children, depth + 1);
            }
        }
    }
}

/// What can follow at `cursor`: tags after `#`, places after `@`, values after
/// `is:` and so on.
pub fn complete(_catalog: &Catalog, _text: &str, _cursor: usize) -> Vec<Completion> {
    Vec::new()
}
