//! Changes to the config file and what they were before. The rest of the file
//! stays as the user wrote it.

use super::Shell;
use gpui::{Context, Window};
use navgator_core::{
    config::FILE,
    edit::{self, apply_values, toml_to_json},
    host::Host,
    item::ItemId,
    problem::Problem,
    world::Place,
};
use serde_json::{Map, Value};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// Enough for a long evening of trying themes.
const MOST: usize = 100;

enum Change {
    Config {
        before: String,
        after: String,
    },
    /// The user hides an item or shows it again.
    Hidden {
        id: ItemId,
        before: Option<bool>,
        after: Option<bool>,
    },
}

struct Step {
    /// Such as "Row height: Compact".
    what: String,
    change: Change,
}

#[derive(Default)]
struct Past {
    done: Vec<Step>,
    undone: Vec<Step>,
}

/// Every change of a setting goes through here, so that it can be taken back.
/// The clones share one past.
#[derive(Clone)]
pub struct Edits {
    host: Arc<Host>,
    past: Rc<RefCell<Past>>,
}

impl Edits {
    pub fn new(host: Arc<Host>) -> Self {
        Self {
            host,
            past: Rc::default(),
        }
    }

    fn text(&self) -> Result<String, Problem> {
        let text = self.host.world().read(Place::Config, FILE)?;
        Ok(text.unwrap_or_default())
    }

    fn done(&self, what: &str, change: Change) {
        let mut past = self.past.borrow_mut();
        past.undone.clear();
        past.done.push(Step {
            what: what.to_string(),
            change,
        });
        if past.done.len() > MOST {
            past.done.remove(0);
        }
    }

    /// Change the values of the config.
    pub fn change(
        &self,
        what: &str,
        edit: impl FnOnce(&mut Map<String, Value>),
    ) -> Result<(), Problem> {
        let before = self.text()?;
        let mut values = toml_to_json(&before)?;
        if let Some(values) = values.as_object_mut() {
            edit(values);
        }
        let after = apply_values(&before, &values)?;
        if after != before {
            self.host.write_config(&after)?;
            self.done(what, Change::Config { before, after });
        }
        Ok(())
    }

    /// Set one value. `path` is a part and a name, such as `look.theme`. Null
    /// brings the default back.
    pub fn set(&self, what: &str, path: &str, value: &Value) -> Result<(), Problem> {
        let before = self.text()?;
        let after = edit::set_path(&before, path, value)?;
        if after != before {
            self.host.write_config(&after)?;
            self.done(what, Change::Config { before, after });
        }
        Ok(())
    }

    /// Change a list such as `rules`. A file without it uses the default one,
    /// so that comes along.
    pub fn list(
        &self,
        what: &str,
        key: &str,
        edit: impl FnOnce(&mut Vec<Value>),
    ) -> Result<(), Problem> {
        self.change(what, |values| {
            if let Some(list) = self.list_in(values, key) {
                edit(list);
            }
        })
    }

    /// A list in the values of the config, or the one that holds without it.
    pub fn list_in<'a>(
        &self,
        values: &'a mut Map<String, Value>,
        key: &str,
    ) -> Option<&'a mut Vec<Value>> {
        let known = || {
            let config = serde_json::to_value(&*self.host.config()).ok()?;
            config.get(key).cloned()
        };
        let list = values
            .entry(key)
            .or_insert_with(|| known().unwrap_or(Value::Array(Vec::new())));
        list.as_array_mut()
    }

    /// `Some(false)` shows an item whatever the rules say, `None` leaves it to
    /// them.
    pub fn hide(&self, what: &str, id: &ItemId, after: Option<bool>) -> Result<(), Problem> {
        let before = self.host.marked(id).hidden;
        self.host.mark(id, |mark| mark.hidden = after)?;
        let id = id.clone();
        self.done(what, Change::Hidden { id, before, after });
        Ok(())
    }

    /// What the last change was.
    pub fn last(&self) -> Option<String> {
        self.past.borrow().done.last().map(|step| step.what.clone())
    }

    /// Take the last change back, or with `again` do it once more. Gives what
    /// it was, `None` when there is nothing left.
    pub fn step(&self, again: bool) -> Result<Option<String>, Problem> {
        let step = {
            let mut past = self.past.borrow_mut();
            let from = if again {
                &mut past.undone
            } else {
                &mut past.done
            };
            from.pop()
        };
        let Some(step) = step else { return Ok(None) };
        let result = self.apply(&step.change, again);
        let what = step.what.clone();
        let mut past = self.past.borrow_mut();
        // After a failure it stays where it was, to try it again.
        let to = if again == result.is_ok() {
            &mut past.done
        } else {
            &mut past.undone
        };
        to.push(step);
        result.map(|()| Some(what))
    }

    fn apply(&self, change: &Change, again: bool) -> Result<(), Problem> {
        match change {
            Change::Config { before, after } => {
                let (from, to) = if again {
                    (before, after)
                } else {
                    (after, before)
                };
                let text = edit::undo(to, from, &self.text()?)?;
                self.host.write_config(&text)
            }
            Change::Hidden { id, before, after } => {
                let hidden = if again { *after } else { *before };
                self.host.mark(id, |mark| mark.hidden = hidden)
            }
        }
    }
}

impl Shell {
    pub(super) fn set(
        &mut self,
        what: &str,
        path: &str,
        value: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(problem) = self.edits.set(what, path, value) {
            self.trouble(problem, window, cx);
        }
    }
}
