//! Every change of the settings, and the way back. Whoever changes the config in
//! a running app does it here, so that the user can undo it.

// spec: docs/specs/settings.md

use super::Host;
use crate::{
    config::{
        change::{self, with_value, Now, Texts},
        Arrangement, Config,
    },
    edit,
    item::ItemId,
    problem::Problem,
    sync::Held,
    theme::Theme,
};
use serde_json::{json, Value};
use std::sync::Arc;

/// Enough for a long evening of trying themes.
const MOST: usize = 100;

pub(super) enum Change {
    Config(Texts),
    /// The user hides an item or shows it again.
    Hidden(ItemId, Turn<Option<bool>>),
    /// The rows of previews of one item.
    Rows(ItemId, Turn<Option<Arrangement>>),
}

pub(super) struct Turn<T> {
    pub before: T,
    pub after: T,
}

struct Step {
    /// Such as "Row height: Compact".
    what: String,
    changes: Vec<Change>,
}

#[derive(Default)]
pub(super) struct Past {
    done: Vec<Step>,
    undone: Vec<Step>,
}

impl Host {
    /// Remember what was done and use it. Nothing changed without `changes`.
    pub(super) fn did(self: &Arc<Self>, what: &str, changes: Vec<Change>) -> Result<(), Problem> {
        if changes.is_empty() {
            return Ok(());
        }
        let mut past = self.past.held();
        past.undone.clear();
        past.done.push(Step { what: what.to_string(), changes });
        if past.done.len() > MOST {
            past.done.remove(0);
        }
        drop(past);
        // From the file: another program can have been there since.
        self.reload_config()
    }

    /// Change the whole text of the config at once. `what` is for the undo.
    pub fn rewrite(
        self: &Arc<Self>,
        what: &str,
        change: impl FnOnce(&str) -> Result<String, Problem>,
    ) -> Result<(), Problem> {
        let texts = change::rewrite(&*self.world, change)?;
        self.did(what, texts.map(Change::Config).into_iter().collect())
    }

    /// Change the entries of the config as they are at this moment. When `change`
    /// does not find what it is for, it says why and nothing is written.
    pub fn change<R>(
        self: &Arc<Self>,
        what: &str,
        change: impl FnOnce(&mut Now) -> Result<R, Problem>,
    ) -> Result<R, Problem> {
        let (result, texts) = change::edit(&*self.world, change)?;
        self.did(what, texts.map(Change::Config).into_iter().collect())?;
        Ok(result)
    }

    /// Set one value. `path` is a part and a name, such as `look.theme`. Null
    /// brings the default back.
    pub fn set(self: &Arc<Self>, what: &str, path: &str, value: &Value) -> Result<(), Problem> {
        self.rewrite(what, |text| with_value(text, path, value, self.world.product()))
    }

    pub fn use_theme(self: &Arc<Self>, theme: &Theme) -> Result<(), Problem> {
        if theme.id == self.config().look.theme {
            return Ok(());
        }
        self.set(&format!("Theme: {}", theme.name), "look.theme", &json!(theme.id))
    }

    /// Set one value that follows from the config of this moment.
    pub fn adjust(
        self: &Arc<Self>,
        what: &str,
        path: &str,
        value: impl FnOnce(&Config) -> Result<Value, Problem>,
    ) -> Result<(), Problem> {
        let product = self.world.product();
        self.rewrite(what, |text| {
            with_value(text, path, &value(&Config::parse(text, product)?)?, product)
        })
    }

    /// `Some(false)` shows an item whatever the rules say, `None` leaves it to
    /// them.
    pub fn hide(
        self: &Arc<Self>,
        what: &str,
        id: &ItemId,
        after: Option<bool>,
    ) -> Result<(), Problem> {
        let before = self.marked(id).hidden;
        self.mark(id, |mark| mark.hidden = after)?;
        self.did(what, vec![Change::Hidden(id.clone(), Turn { before, after })])
    }

    /// What the last change was.
    pub fn last_change(&self) -> Option<String> {
        self.past.held().done.last().map(|step| step.what.clone())
    }

    /// Take the last change back, or with `again` do it once more. Gives what it
    /// was, `None` when there is nothing left.
    pub fn undo(self: &Arc<Self>, again: bool) -> Result<Option<String>, Problem> {
        let step = {
            let mut past = self.past.held();
            let from = if again { &mut past.undone } else { &mut past.done };
            from.pop()
        };
        let Some(step) = step else { return Ok(None) };
        let result = step.changes.iter().try_for_each(|change| self.turn(change, again));
        let what = step.what.clone();
        let mut past = self.past.held();
        // After a failure it stays where it was, to try it again.
        let to = if again == result.is_ok() { &mut past.done } else { &mut past.undone };
        to.push(step);
        drop(past);
        result?;
        self.reload_config()?;
        Ok(Some(what))
    }

    fn turn(self: &Arc<Self>, change: &Change, again: bool) -> Result<(), Problem> {
        match change {
            Change::Config(Texts { before, after }) => {
                let (from, to) = if again { (before, after) } else { (after, before) };
                change::rewrite(&*self.world, |now| edit::undo(to, from, now)).map(|_| ())
            }
            Change::Hidden(id, turn) => {
                let to = turn.to(again, &self.marked(id).hidden)?;
                self.mark(id, |mark| mark.hidden = to)
            }
            Change::Rows(id, turn) => {
                let to = turn.to(again, &self.marked(id).previews)?;
                self.mark(id, |mark| mark.previews = to)
            }
        }
    }
}

impl<T: Clone + PartialEq> Turn<T> {
    /// What it is after the step. Something else than both came from somebody
    /// else, and that stays.
    fn to(&self, again: bool, now: &T) -> Result<T, Problem> {
        if *now != self.before && *now != self.after {
            return Err(Problem::new("This item changed since then")
                .because("What was said about it last stays."));
        }
        Ok(if again { &self.after } else { &self.before }.clone())
    }
}
