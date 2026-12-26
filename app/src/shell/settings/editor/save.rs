//! From the form to the config: the entry, its keys, and nothing else.

use super::{Edit, Editor, EditorEvent};
use crate::shell::{
    config::Edits,
    form::{plan::Shape, words::slug},
    settings::open_folder,
};
use gpui::{App, Context};
use navgator_core::{
    command::{Bound, Chord, Command},
    host::Host,
    problem::Problem,
    rebind, starter,
};
use serde_json::{json, Map, Value};

impl Editor {
    /// The entry with the changes of the user and nothing else changed.
    pub(in crate::shell::settings) fn draft(&self, cx: &App) -> Map<String, Value> {
        let mut entry = self.old.clone();
        self.fields.patch(&mut entry, cx);
        entry
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) -> Result<(), Problem> {
        match &self.edit {
            Edit::Lookup => Ok(()),
            Edit::NewPlugin => self.make_plugin(cx),
            Edit::Terminal => {
                let program = self.draft(cx).remove("terminal").unwrap_or(Value::Null);
                self.edits.set("Terminal", "app.terminal", &program)
            }
            Edit::Plugin(id) => self.save_plugin(id, cx),
            _ => self.save_entry(cx),
        }
        .map(|()| {
            if !matches!(self.edit, Edit::Action { .. } | Edit::Preview { .. }) {
                cx.emit(EditorEvent::Saved(String::new()));
            }
        })
    }

    pub(super) fn save_entry(&mut self, cx: &mut Context<Self>) -> Result<(), Problem> {
        let Some((list, at)) = self.edit.entry() else {
            return Ok(());
        };
        let draft = self.draft(cx);
        let text = |key: &str| draft.get(key).and_then(Value::as_str).unwrap_or_default();
        let (name, needs) = match &self.edit {
            Edit::Source { plugin, .. } => match text("name") {
                "" => (plugin.clone(), None),
                name => (name.to_string(), None),
            },
            Edit::Rule { .. } => (text("when").to_string(), None),
            Edit::Action { .. } => (text("label").to_string(), Some("open")),
            _ => (text("title").to_string(), Some("site")),
        };
        if list == "rules" && draft.keys().all(|key| key == "when") {
            return Err(Problem::new("This rule changes nothing")
                .because("Say what happens to the items that it finds."));
        }
        if needs.is_some_and(|other| !draft.contains_key("run") && !draft.contains_key(other)) {
            return Err(Problem::new("It has nothing to do")
                .because("Give it a program to run or an address."));
        }
        let id = match (needs, self.id()) {
            (Some(_), "") => free_id(&self.host, &name),
            (_, id) => id.to_string(),
        };
        let word = if at.is_some() { "Change" } else { "Add" };
        let mut missing = false;
        let mut keys = self.host.config().keys.clone();
        self.change_keys(&id, &mut keys);
        self.edits.change(&format!("{word} {name}"), |config| {
            let Some(all) = self.edits.list_in(config, list) else {
                return;
            };
            let place = at.map(|at| place_of(all, at, self.id()));
            // Patch what is in the file, and not what we made of it.
            let mut entry = match place {
                Some(Some(place)) => all[place].as_object().cloned().unwrap_or_default(),
                Some(None) => {
                    missing = true;
                    return;
                }
                None => self.old.clone(),
            };
            self.fields.patch(&mut entry, cx);
            entry.retain(|key, _| !key.starts_with('#'));
            if needs.is_some() {
                entry.entry("id").or_insert_with(|| json!(id));
            }
            match place {
                Some(Some(place)) => all[place] = Value::Object(entry),
                _ => all.push(Value::Object(entry)),
            }
            if keys != self.host.config().keys {
                config.insert("keys".to_string(), json!(keys));
            }
        })?;
        if missing {
            return Err(Problem::new(format!("{name} is gone from the config"))
                .because("Another program removed it. Close this and add it again."));
        }
        if needs.is_some() {
            cx.emit(EditorEvent::Saved(id));
        }
        Ok(())
    }

    pub(super) fn save_plugin(&self, id: &str, cx: &mut Context<Self>) -> Result<(), Problem> {
        self.edits.change(&format!("Settings of {id}"), |config| {
            let plugins = config.entry("plugins").or_insert_with(|| json!({}));
            let Some(plugins) = plugins.as_object_mut() else {
                return;
            };
            let mut entry = plugins
                .get(id)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            self.fields.patch(&mut entry, cx);
            if entry.is_empty() {
                plugins.remove(id);
            } else {
                plugins.insert(id.to_string(), Value::Object(entry));
            }
        })
    }

    pub(super) fn make_plugin(&self, cx: &mut Context<Self>) -> Result<(), Problem> {
        let name = self.text("id", cx);
        let id = if starter::valid_id(&name) {
            name
        } else {
            slug(&name)
        };
        let world = self.host.world();
        let folder = starter::create(world.as_ref(), &id)?;
        let path = world.path(navgator_core::world::Place::Config, &folder);
        if let Some(path) = path {
            cx.emit(EditorEvent::Do(open_folder(path)));
        }
        // The plugins folder is watched, so its row comes by itself.
        cx.emit(EditorEvent::Say("The plugin is ready to change".into()));
        Ok(())
    }

    pub fn remove(&mut self, cx: &mut Context<Self>) {
        let Some((list, Some(at))) = self.edit.entry() else {
            return;
        };
        let name = ["label", "title", "when", "name", "plugin"]
            .iter()
            .find_map(|key| self.old.get(*key)?.as_str());
        let what = format!("Remove {}", name.unwrap_or_default());
        match remove(&self.host, &self.edits, &what, list, at, self.id()) {
            Ok(()) => cx.emit(EditorEvent::Removed),
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    /// The keys that the user gave and took, for the `[keys]` of the config.
    fn change_keys(&self, id: &str, keys: &mut rebind::Keys) {
        let Some(field) = self
            .fields
            .all
            .iter()
            .find(|one| one.plan.shape == Shape::Keys)
        else {
            return;
        };
        let chords = |value: Option<&Value>| {
            let all = value.and_then(Value::as_array).into_iter().flatten();
            all.filter_map(|key| key.as_str()?.parse::<Chord>().ok())
                .collect::<Vec<_>>()
        };
        let (before, now) = (
            chords(self.old.get(&field.plan.key)),
            chords(Some(&field.value)),
        );
        for chord in before.iter().filter(|chord| !now.contains(chord)) {
            rebind::unbind(keys, chord);
        }
        for chord in now.iter().filter(|chord| !before.contains(chord)) {
            rebind::bind(keys, chord, &Bound::Action(id.to_string()));
        }
    }
}

/// Where the entry is by now. One with an id is found by it.
fn place_of(all: &[Value], at: usize, id: &str) -> Option<usize> {
    if id.is_empty() {
        return (at < all.len()).then_some(at);
    }
    all.iter().position(|one| one["id"] == id)
}

/// Take an entry out of its list. The keys of an action go with it.
pub(in crate::shell::settings) fn remove(
    host: &Host,
    edits: &Edits,
    what: &str,
    list: &str,
    at: usize,
    id: &str,
) -> Result<(), Problem> {
    let mut keys = host.config().keys.clone();
    if list == "actions" && !id.is_empty() {
        keys.retain(|_, have| have != id);
    }
    edits.change(what, |config| {
        if let Some(all) = edits.list_in(config, list) {
            if let Some(place) = place_of(all, at, id) {
                all.remove(place);
            }
        }
        if keys != host.config().keys {
            config.insert("keys".to_string(), json!(keys));
        }
    })
}

/// An id that nothing else has which a key can be bound to.
fn free_id(host: &Host, name: &str) -> String {
    let config = host.config();
    let taken = |id: &str| {
        id == "off"
            || Command::ALL.iter().any(|command| command.id() == id)
            || config.actions.iter().any(|one| one.id == id)
            || config.previews.iter().any(|one| one.id == id)
    };
    let slug = match slug(name) {
        slug if slug.is_empty() => "mine".to_string(),
        slug => slug,
    };
    let more = (2..).map(|number| format!("{slug}-{number}"));
    std::iter::once(slug.clone())
        .chain(more)
        .find(|id| !taken(id))
        .expect("there is always another number")
}
