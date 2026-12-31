//! One change of the config file, as the app and the command line make it. It
//! starts from what the file says at that moment, and the rest of the file stays
//! as the user wrote it.

// spec: docs/specs/settings.md

use crate::{
    command::{Chord, Command},
    config::{Config, FILE},
    edit::{self, apply_values, toml_to_json},
    plugin::Action,
    problem::Problem,
    product::Product,
    rebind::{self, Keys, Owner},
    world::{Place, World},
};
use serde_json::{json, Map, Value};

/// The text of the file before a change and after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texts {
    pub before: String,
    pub after: String,
}

/// Change the text of the file while no other program does. `None` when it stays
/// as it is. When `change` fails, or its result is no config, nothing is written.
pub fn rewrite(
    world: &dyn World,
    change: impl FnOnce(&str) -> Result<String, Problem>,
) -> Result<Option<Texts>, Problem> {
    let (mut change, mut texts) = (Some(change), None);
    world.change(Place::Config, FILE, &mut |text| {
        let before = text.unwrap_or_default();
        let change = change.take().ok_or_else(|| Problem::new("The config changes only once"))?;
        let after = change(&before)?;
        if after != before {
            Config::parse(&after, world.product())?;
            texts = Some(Texts { before, after: after.clone() });
        }
        Ok(after)
    })?;
    Ok(texts)
}

/// Change the entries of the file. When `change` does not find what it is for,
/// it says why and nothing is written.
pub fn edit<R>(
    world: &dyn World,
    change: impl FnOnce(&mut Now) -> Result<R, Problem>,
) -> Result<(R, Option<Texts>), Problem> {
    let mut result = None;
    let texts = rewrite(world, |text| {
        let mut now = Now::read(text, world.product())?;
        result = Some(change(&mut now)?);
        apply_values(text, &Value::Object(now.values))
    })?;
    let result = result.ok_or_else(|| Problem::new("Cannot change the config"))?;
    Ok((result, texts))
}

/// The text with this value in it. A default needs no words, but one with a
/// comment keeps its place.
pub fn with_value(
    text: &str,
    path: &str,
    value: &Value,
    product: &Product,
) -> Result<String, Problem> {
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

    /// Replace a whole part.
    pub fn put(&mut self, name: &str, value: Value) {
        self.values.insert(name.to_string(), value);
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
