//! What a source would bring, before the user saves it.

use super::{editor::Edit, words::count, News, Page};
use gpui::{Context, Window};
use navgator_core::{
    config::Source,
    item::{Item, ItemId},
    plugin::{Cancel, Event},
    problem::Problem,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

/// The user types on for a while before anybody has to look.
const REST: Duration = Duration::from_millis(350);
const NAMES: usize = 4;

pub enum Answer {
    Items(Vec<Item>),
    Done(Result<(), Problem>),
}

/// Dropping it stops the look.
pub struct Trial {
    pub turn: u64,
    pub loading: bool,
    pub problem: Option<Problem>,
    kinds: BTreeMap<String, BTreeSet<ItemId>>,
    names: Vec<String>,
    /// Those that no other source has.
    new: BTreeSet<ItemId>,
    known: BTreeSet<ItemId>,
    cancel: Cancel,
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Trial {
    fn new(turn: u64, known: BTreeSet<ItemId>, cancel: Cancel) -> Self {
        Self {
            turn,
            loading: true,
            problem: None,
            kinds: BTreeMap::new(),
            names: Vec::new(),
            new: BTreeSet::new(),
            known,
            cancel,
        }
    }

    pub fn hear(&mut self, answer: Answer) {
        match answer {
            Answer::Items(items) => {
                for item in items {
                    if !self.known.contains(&item.id) && self.new.insert(item.id.clone()) {
                        let name = item.prefix.unwrap_or_default() + &item.name;
                        // The names of worktrees say little without their repo.
                        if self.names.len() < NAMES && item.parent.is_none() {
                            self.names.push(name);
                        }
                    }
                    self.kinds.entry(item.kind).or_default().insert(item.id);
                }
            }
            Answer::Done(result) => {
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
        match (kinds.is_empty(), self.loading) {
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
            0 if all == 0 || self.loading => String::new(),
            0 => "Other sources have all of it already".to_string(),
            new if names.is_empty() => format!("{new} new"),
            new if new == all => format!("Such as {names}"),
            new => format!("{new} new, such as {names}"),
        }
    }
}

impl Page {
    pub(super) fn trial_mut(&mut self) -> Option<&mut Trial> {
        self.editor.as_mut()?.trial.as_mut()
    }

    /// Look at the source of the form as soon as the user rests.
    pub(super) fn try_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let Edit::Source { plugin, .. } = &editor.edit else {
            return;
        };
        let plugin = plugin.clone();
        // What the old values found is no answer to the new ones.
        editor.trial = None;
        self._wait = None;
        if editor
            .fields
            .all
            .iter()
            .any(|one| one.wrong(true, cx).is_some())
        {
            return;
        }
        let options = editor.fields.values(&editor.old, cx);
        let source = Source {
            plugin,
            name: None,
            off: false,
            options: options
                .into_iter()
                .filter(|(key, _)| !matches!(key.as_str(), "plugin" | "name" | "off"))
                .collect(),
        };
        self._wait = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| {
                let turn = this.next_turn();
                let send = this.news.clone();
                let known = this.host.catalog();
                let known = known.entries.iter().map(|entry| entry.item.id.clone());
                let known = known.collect();
                let cancel = this.host.try_source(&source, move |event| {
                    let answer = match event {
                        Event::Item(items) => Answer::Items(items),
                        Event::Done(result) => Answer::Done(result),
                    };
                    // The page may be closed by now.
                    let _ = send.send(News::Trial(turn, answer));
                });
                if let Some(editor) = &mut this.editor {
                    editor.trial = Some(Trial::new(turn, known, cancel));
                }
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
        let mut trial = Trial::new(1, known, Cancel::default());
        assert_eq!((trial.found(), trial.news()), ("Looking".into(), "".into()));
        let mut tree = item("main", "worktree");
        tree.parent = Some(ItemId::new("tide"));
        trial.hear(Answer::Items(vec![
            item("reef", "repo"),
            item("tide", "repo"),
            tree,
        ]));
        assert_eq!(trial.found(), "2 repos, 1 worktree so far");
        trial.hear(Answer::Items(vec![item("tide", "repo")]));
        trial.hear(Answer::Done(Ok(())));
        assert_eq!(trial.found(), "2 repos, 1 worktree");
        assert_eq!(trial.news(), "2 new, such as tide");
    }
}
