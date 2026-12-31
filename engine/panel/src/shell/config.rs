//! Changes to the config file and what they were before. The rest of the file
//! stays as the user wrote it.

// spec: docs/specs/settings.md

use super::Shell;
use gpui::Context;
use navgator_core::{
    command::{Chord, Command},
    config::{Config, FILE},
    edit::{self, apply_values, toml_to_json},
    host::Host,
    item::ItemId,
    plugin::Action,
    problem::Problem,
    product::Product,
    rebind::{self, Keys, Owner},
    world::Place,
};
use serde_json::{json, Map, Value};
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

/// The config as the file has it at this moment. The app may not have heard of
/// all of it yet, so a change starts here and never from [`Host::config`].
pub struct Now {
    values: Map<String, Value>,
    pub config: Config,
}

impl Now {
    fn read(text: &str, product: &Product) -> Result<Self, Problem> {
        let config = Config::parse(text, product)?;
        let values = match toml_to_json(text)? {
            Value::Object(values) => values,
            _ => Map::new(),
        };
        Ok(Self { values, config })
    }

    /// A part such as `plugins`.
    pub fn part(&mut self, name: &str) -> Result<&mut Map<String, Value>, Problem> {
        let part = self.values.entry(name).or_insert_with(|| json!({}));
        let bad = || Problem::new(format!("{name} is no table in the config"));
        part.as_object_mut().ok_or_else(bad)
    }

    /// A list such as `rules`. A file without it uses the default one, so that
    /// comes along.
    pub fn list(&mut self, name: &str) -> Result<&mut Vec<Value>, Problem> {
        if !self.values.contains_key(name) {
            let known = entries(&self.config, name);
            self.values.insert(name.to_string(), Value::Array(known));
        }
        let list = self.values.get_mut(name).and_then(Value::as_array_mut);
        list.ok_or_else(|| Problem::new(format!("{name} is no list in the config")))
    }

    /// The place of the entry that the user saw, wherever it is by now.
    pub fn find(&self, list: &str, was: &Value) -> Result<usize, Problem> {
        let all = entries(&self.config, list);
        let places = |fits: &dyn Fn(&Value) -> bool| {
            let fit = all.iter().enumerate().filter(|(_, one)| fits(one));
            fit.map(|(at, _)| at).collect::<Vec<_>>()
        };
        let mut found = places(&|one| is_same(list, was, one));
        if found.len() > 1 {
            found = places(&|one| one == was);
        }
        match found[..] {
            [only] => Ok(only),
            [] => Err(lost()),
            _ => Err(Problem::new("The config has this entry more than once")
                .because("It is not clear which one you mean, so nothing was saved.")
                .fix(Action::command(Command::OpenConfig))),
        }
    }

    pub fn keys(&mut self, edit: impl FnOnce(&mut Keys)) {
        let before = self.config.keys.clone();
        edit(&mut self.config.keys);
        if self.config.keys != before {
            let keys = json!(self.config.keys);
            self.values.insert("keys".to_string(), keys);
        }
    }

    /// Give a key to something. `seen` is who had it when the user said so.
    pub fn bind(
        &mut self,
        chord: &Chord,
        wanted: &rebind::Bound,
        seen: &[Owner],
        name: impl Fn(&rebind::Bound) -> String,
    ) -> Result<(), Problem> {
        let owners = rebind::taken(&self.config.keys, chord, wanted);
        if let Some(new) = owners.iter().find(|owner| !seen.contains(owner)) {
            let (key, name) = (chord.signs(), name(&new.bound));
            return Err(Problem::new(format!("{key} belongs to “{name}” by now"))
                .because("Another program changed the config, so nothing was saved. Press the key again to choose."));
        }
        self.keys(|keys| rebind::bind(keys, chord, wanted));
        Ok(())
    }
}

/// What the user saw is not in the file as it is now.
pub fn lost() -> Problem {
    Problem::new("This entry is not in the config any more")
        .because("Another program changed it or took it out, so nothing was saved.")
        .fix(Action::command(Command::OpenConfig))
}

/// The entries of a list, all written the same way.
pub fn entries(config: &Config, list: &str) -> Vec<Value> {
    let config = serde_json::to_value(config).unwrap_or_default();
    config[list].as_array().cloned().unwrap_or_default()
}

/// Whether it is the entry that the user saw. Actions and previews have an id
/// for that; the others are what they say.
pub fn is_same(list: &str, was: &Value, now: &Value) -> bool {
    let id = |entry: &Value| {
        let id = entry["id"].as_str().filter(|id| !id.is_empty());
        id.map(str::to_string)
    };
    match id(was).filter(|_| matches!(list, "actions" | "previews")) {
        Some(was) => id(now).is_some_and(|now| now == was),
        None => was == now,
    }
}

/// Change the file as it is at this moment, while no other program does. Gives
/// the text before and after, or `None` when it stays as it is. The host does
/// not know it yet.
fn rewrite(
    host: &Host,
    change: impl FnOnce(Option<&str>) -> Result<String, Problem>,
) -> Result<Option<(String, String)>, Problem> {
    let (mut change, mut texts, mut same) = (Some(change), None, false);
    let result = host.world().change(Place::Config, FILE, &mut |text| {
        let stop = || Problem::new("The config stays as it is");
        let after = change.take().ok_or_else(stop)?(text.as_deref())?;
        let before = text.unwrap_or_default();
        if after == before {
            // Only a failure leaves the file alone.
            same = true;
            return Err(stop());
        }
        Config::parse(&after, host.world().product())?;
        texts = Some((before, after.clone()));
        Ok(after)
    });
    if same {
        return Ok(None);
    }
    result.map(|()| texts)
}

/// Make the config file when there is none yet, with a word on what it is for.
pub fn ensure(host: &Arc<Host>) -> Result<(), Problem> {
    let product = host.world().product();
    let new = format!(
        "# The config of {0}. What you leave out has its default, and what you\n\
         # save here shows at once. `{0} config schema` lists every setting.\n",
        product.id
    );
    rewrite(host, |text| Ok(text.unwrap_or(&new).to_string()))?;
    host.reload_config()
}

/// The text with this value in it. A default needs no words, but one with a
/// comment keeps its place.
fn with_value(text: &str, path: &str, value: &Value, product: &Product) -> Result<String, Problem> {
    let with = edit::set_path(text, path, value)?;
    let parts = path.split('.').collect::<Vec<_>>();
    if value.is_null() || edit::has_comment(text, &parts)? {
        return Ok(with);
    }
    let without = edit::set_path(text, path, &Value::Null)?;
    match (Config::parse(&with, product), Config::parse(&without, product)) {
        (Ok(some), Ok(none)) if some == none => Ok(without),
        _ => Ok(with),
    }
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
        Self { host, past: Rc::default() }
    }

    fn done(&self, what: &str, change: Change) {
        let mut past = self.past.borrow_mut();
        past.undone.clear();
        past.done.push(Step { what: what.to_string(), change });
        if past.done.len() > MOST {
            past.done.remove(0);
        }
    }

    /// Change the text of the file, and remember what it was.
    fn save(
        &self,
        what: &str,
        change: impl FnOnce(&str) -> Result<String, Problem>,
    ) -> Result<(), Problem> {
        let texts = rewrite(&self.host, |text| change(text.unwrap_or_default()))?;
        if let Some((before, after)) = texts {
            self.done(what, Change::Config { before, after });
            self.host.reload_config()?;
        }
        Ok(())
    }

    /// Change the config as it is at this moment. When `edit` does not find what
    /// it is for, it says why and nothing is written.
    pub fn change<R>(
        &self,
        what: &str,
        edit: impl FnOnce(&mut Now) -> Result<R, Problem>,
    ) -> Result<R, Problem> {
        let mut result = None;
        self.save(what, |text| {
            let mut now = Now::read(text, self.host.world().product())?;
            result = Some(edit(&mut now)?);
            apply_values(text, &Value::Object(now.values))
        })?;
        result.ok_or_else(|| Problem::new("Cannot change the config"))
    }

    /// Set one value. `path` is a part and a name, such as `look.theme`. Null
    /// brings the default back.
    pub fn set(&self, what: &str, path: &str, value: &Value) -> Result<(), Problem> {
        self.save(what, |text| with_value(text, path, value, self.host.world().product()))
    }

    /// Change the whole text at once.
    pub fn rewrite(
        &self,
        what: &str,
        change: impl FnOnce(&str) -> Result<String, Problem>,
    ) -> Result<(), Problem> {
        self.save(what, change)
    }

    /// Set one value that follows from the one of this moment.
    pub fn adjust(
        &self,
        what: &str,
        path: &str,
        value: impl FnOnce(&Config) -> Result<Value, Problem>,
    ) -> Result<(), Problem> {
        let product = self.host.world().product();
        let now = |text: &str| Config::parse(text, product);
        self.save(what, |text| with_value(text, path, &value(&now(text)?)?, product))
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
            let from = if again { &mut past.undone } else { &mut past.done };
            from.pop()
        };
        let Some(step) = step else { return Ok(None) };
        let result = self.apply(&step.change, again);
        let what = step.what.clone();
        let mut past = self.past.borrow_mut();
        // After a failure it stays where it was, to try it again.
        let to = if again == result.is_ok() { &mut past.done } else { &mut past.undone };
        to.push(step);
        drop(past);
        result?;
        self.host.reload_config()?;
        Ok(Some(what))
    }

    fn apply(&self, change: &Change, again: bool) -> Result<(), Problem> {
        match change {
            Change::Config { before, after } => {
                let (from, to) = if again { (before, after) } else { (after, before) };
                let undo = |now: Option<&str>| edit::undo(to, from, now.unwrap_or_default());
                rewrite(&self.host, undo).map(|_| ())
            }
            Change::Hidden { id, before, after } => {
                let hidden = if again { *after } else { *before };
                self.host.mark(id, |mark| mark.hidden = hidden)
            }
        }
    }
}

impl Shell {
    pub(super) fn set(&mut self, what: &str, path: &str, value: &Value, cx: &mut Context<Self>) {
        self.check(self.edits.set(what, path, value), cx);
    }
}
