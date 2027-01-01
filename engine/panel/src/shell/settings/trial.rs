//! What a source would bring, before the user saves it.

use super::editor::Editor;
use crate::shell::form::words::count;
use gpui::Context;
use navgator_core::{
    config::Source,
    item::{Item, ItemId},
    plugin::{Cancel, Event},
    problem::Problem,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

/// The user types on for a while before anybody has to look.
const REST: Duration = Duration::from_millis(350);
const NAMES: usize = 4;

/// Dropping it stops the look.
pub struct Trial {
    /// Tells the answers to an older one apart.
    turn: u64,
    pub loading: bool,
    pub problem: Option<Problem>,
    /// Counted as they come, since a large source brings many and each drawing
    /// tells about them.
    kinds: BTreeMap<String, BTreeSet<ItemId>>,
    /// What the list has already.
    known: BTreeSet<ItemId>,
    /// What it does not have, and the names of the first ones.
    new: BTreeSet<ItemId>,
    names: Vec<String>,
    cancel: Cancel,
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Trial {
    fn new(known: BTreeSet<ItemId>) -> Self {
        static TURN: AtomicU64 = AtomicU64::new(1);
        Self {
            turn: TURN.fetch_add(1, Ordering::Relaxed),
            loading: true,
            problem: None,
            kinds: BTreeMap::new(),
            known,
            new: BTreeSet::new(),
            names: Vec::new(),
            cancel: Cancel::default(),
        }
    }

    fn hear(&mut self, answer: Event<Vec<Item>>) {
        match answer {
            Event::Item(items) => {
                for item in items {
                    let is_new = !self.known.contains(&item.id) && self.new.insert(item.id.clone());
                    // The names of worktrees say little without their repo.
                    if is_new && item.parent.is_none() && self.names.len() < NAMES {
                        self.names.push(item.prefix.unwrap_or_default() + &item.name);
                    }
                    self.kinds.entry(item.kind).or_default().insert(item.id);
                }
            }
            Event::Done(result) => {
                self.loading = false;
                self.problem = result.err();
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    /// "168 repos, 12 groups".
    pub fn found(&self) -> String {
        let mut kinds = self.kinds.iter().collect::<Vec<_>>();
        kinds.sort_by_key(|(_, ids)| std::cmp::Reverse(ids.len()));
        let kinds = kinds.into_iter().map(|(kind, ids)| count(ids.len(), kind));
        let kinds = kinds.collect::<Vec<_>>().join(", ");
        match (self.is_empty(), self.loading) {
            (true, true) => "Looking".to_string(),
            (true, false) => "Nothing there".to_string(),
            (false, true) => format!("{kinds} so far"),
            (false, false) => kinds,
        }
    }

    /// "12 are new, such as acorn/reef".
    pub fn news(&self) -> String {
        let all = self.kinds.values().map(BTreeSet::len).sum::<usize>();
        let names = self.names.join(", ");
        match self.new.len() {
            0 if self.is_empty() || self.loading => String::new(),
            0 => "Other sources have all of it already".to_string(),
            new if names.is_empty() => format!("{new} new"),
            new if new == all => format!("Such as {names}"),
            new => format!("{new} new, such as {names}"),
        }
    }
}

impl Editor {
    /// Look at the source of the form as soon as the user rests.
    pub(super) fn try_soon(&mut self, cx: &mut Context<Self>) {
        let Some(plugin) = self.edit.plugin().map(str::to_string) else {
            return;
        };
        // What the old values found is no answer to the new ones.
        self.trial = None;
        self._wait = None;
        if self.fields.all.iter().any(|field| field.is_missing(cx)) {
            return;
        }
        let mut options = self.draft(cx);
        for key in ["plugin", "name", "off"] {
            options.remove(key);
        }
        let source = Source { plugin, name: None, off: false, options };
        self._wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| {
                let (later, catalog) = (this.later.clone(), this.host.catalog());
                let known = catalog.entries.iter().map(|entry| entry.item.id.clone());
                let mut trial = Trial::new(known.collect());
                let turn = trial.turn;
                trial.cancel = this.host.try_source(&source, move |event| {
                    later.run(move |this, cx| {
                        if let Some(trial) = this.trial.as_mut().filter(|one| one.turn == turn) {
                            trial.hear(event);
                            cx.notify();
                        }
                    });
                });
                this.trial = Some(trial);
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trial_tells_what_is_new() {
        let item = |name: &str, kind: &str| Item::new(ItemId::new(name), kind, name);
        let mut trial = Trial::new(BTreeSet::from([ItemId::new("reef")]));
        let mut tree = item("main", "worktree");
        tree.parent = Some(ItemId::new("tide"));
        let first = vec![item("reef", "repo"), item("tide", "repo"), tree];
        let more = vec![item("tide", "repo"), item("tide", "group")];
        for (event, found, news) in [
            (Event::Item(Vec::new()), "Looking", ""),
            (Event::Item(first), "2 repos, 1 worktree so far", "2 new, such as tide"),
            (Event::Item(more), "2 repos, 1 group, 1 worktree so far", "2 new, such as tide"),
            (Event::Done(Ok(())), "2 repos, 1 group, 1 worktree", "2 new, such as tide"),
        ] {
            trial.hear(event);
            assert_eq!((&*trial.found(), &*trial.news()), (found, news));
        }
    }
}
