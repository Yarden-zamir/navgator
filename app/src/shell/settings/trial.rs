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
    items: Vec<Item>,
    seen: BTreeSet<ItemId>,
    /// What the list has already.
    known: BTreeSet<ItemId>,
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
            items: Vec::new(),
            seen: BTreeSet::new(),
            known,
            cancel: Cancel::default(),
        }
    }

    fn hear(&mut self, answer: Event<Vec<Item>>) {
        match answer {
            Event::Item(items) => {
                let new = items.into_iter().filter(|item| self.seen.insert(item.id.clone()));
                self.items.extend(new);
            }
            Event::Done(result) => {
                self.loading = false;
                self.problem = result.err();
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// "168 repos, 12 groups".
    pub fn found(&self) -> String {
        let mut kinds = BTreeMap::<_, usize>::new();
        for item in &self.items {
            *kinds.entry(&item.kind).or_default() += 1;
        }
        let mut kinds = kinds.into_iter().collect::<Vec<_>>();
        kinds.sort_by_key(|(_, some)| std::cmp::Reverse(*some));
        let kinds = kinds.into_iter().map(|(kind, some)| count(some, kind));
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
        let new = self.items.iter().filter(|item| !self.known.contains(&item.id));
        // The names of worktrees say little without their repo.
        let names = new.clone().filter(|item| item.parent.is_none()).take(NAMES);
        let names = names.map(|item| item.prefix.clone().unwrap_or_default() + &item.name);
        let names = names.collect::<Vec<_>>().join(", ");
        match new.count() {
            0 if self.is_empty() || self.loading => String::new(),
            0 => "Other sources have all of it already".to_string(),
            new if names.is_empty() => format!("{new} new"),
            new if new == self.items.len() => format!("Such as {names}"),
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
        let known = BTreeSet::from([ItemId::new("reef")]);
        let mut trial = Trial::new(known);
        assert_eq!((trial.found(), trial.news()), ("Looking".into(), "".into()));
        let mut tree = item("main", "worktree");
        tree.parent = Some(ItemId::new("tide"));
        trial.hear(Event::Item(vec![item("reef", "repo"), item("tide", "repo"), tree]));
        assert_eq!(trial.found(), "2 repos, 1 worktree so far");
        trial.hear(Event::Item(vec![item("tide", "repo")]));
        trial.hear(Event::Done(Ok(())));
        assert_eq!(trial.found(), "2 repos, 1 worktree");
        assert_eq!(trial.news(), "2 new, such as tide");
    }
}
