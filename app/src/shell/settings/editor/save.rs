//! From the form to the config: the entry, its keys, and nothing else.

use super::{Edit, Editor, EditorEvent};
use crate::shell::{
    config::{Edits, Now},
    form::{plan::Shape, recorder::name_of, words::slug},
    settings::open_folder,
};
use gpui::{App, Context};
use navgator_core::{
    command::{Bound, Chord, Command},
    config::Config,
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
        let was = at.map(|_| self.was());
        let word = if at.is_some() { "Change" } else { "Add" };
        let (id, place) = self.edits.change(&format!("{word} {name}"), |now| {
            let id = match (needs, self.id()) {
                (Some(_), "") => free_id(&now.config, &name),
                (_, id) => id.to_string(),
            };
            let place = was.map(|was| now.find(list, &was)).transpose()?;
            let all = now.list(list)?;
            // Patch what is in the file, and not what we made of it.
            let mut entry = match place {
                Some(place) => all[place].as_object().cloned().unwrap_or_default(),
                None => self.old.clone(),
            };
            self.fields.patch(&mut entry, cx);
            entry.retain(|key, _| !key.starts_with('#'));
            if needs.is_some() {
                entry.entry("id").or_insert_with(|| json!(id));
            }
            let place = match place {
                Some(place) => {
                    all[place] = Value::Object(entry);
                    place
                }
                None => {
                    all.push(Value::Object(entry));
                    all.len() - 1
                }
            };
            self.change_keys(&id, now)?;
            Ok((id, place))
        })?;
        self.place = Some(place);
        if needs.is_some() {
            cx.emit(EditorEvent::Saved(id));
        }
        Ok(())
    }

    /// The entry as the config had it, without what only the form needs.
    fn was(&self) -> Value {
        let own = self.old.iter().filter(|(key, _)| !key.starts_with('#'));
        own.map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }

    pub(super) fn save_plugin(&self, id: &str, cx: &mut Context<Self>) -> Result<(), Problem> {
        self.edits.change(&format!("Settings of {id}"), |now| {
            let plugins = now.part("plugins")?;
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
            Ok(())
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
        let Some((list, Some(_))) = self.edit.entry() else {
            return;
        };
        let name = ["label", "title", "when", "name", "plugin"]
            .iter()
            .find_map(|key| self.old.get(*key)?.as_str());
        let what = format!("Remove {}", name.unwrap_or_default());
        match remove(&self.edits, &what, list, &self.was()) {
            Ok(()) => cx.emit(EditorEvent::Removed),
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    /// The keys that the user gave and took, for the `[keys]` of the config.
    fn change_keys(&self, id: &str, now: &mut Now) -> Result<(), Problem> {
        let Some(field) = self
            .fields
            .all
            .iter()
            .find(|one| one.plan.shape == Shape::Keys)
        else {
            return Ok(());
        };
        let chords = |value: Option<&Value>| {
            let all = value.and_then(Value::as_array).into_iter().flatten();
            all.filter_map(|key| key.as_str()?.parse::<Chord>().ok())
                .collect::<Vec<_>>()
        };
        let before = chords(self.old.get(&field.plan.key));
        let after = chords(Some(&field.value));
        let bound = Bound::Action(id.to_string());
        for chord in before.iter().filter(|chord| !after.contains(chord)) {
            // Somebody else may have the key by now.
            let keymap = now.config.keymap().unwrap_or_default();
            if keymap.chords(&bound).contains(&chord) {
                now.keys(|keys| rebind::unbind(keys, chord, &bound));
            }
        }
        for chord in after.iter().filter(|chord| !before.contains(chord)) {
            let seen = self.seen.get(chord).map_or(&[][..], Vec::as_slice);
            now.bind(chord, &bound, seen, |bound| name_of(&self.host, bound))?;
        }
        Ok(())
    }
}

/// Take an entry out of its list. The keys of an action go with it.
pub(in crate::shell::settings) fn remove(
    edits: &Edits,
    what: &str,
    list: &str,
    was: &Value,
) -> Result<(), Problem> {
    edits.change(what, |now| {
        let place = now.find(list, was)?;
        now.list(list)?.remove(place);
        let id = was["id"].as_str().filter(|id| !id.is_empty());
        if let Some(id) = id.filter(|_| list == "actions") {
            now.keys(|keys| keys.retain(|_, have| have != id));
        }
        Ok(())
    })
}

/// An id that nothing else has which a key can be bound to.
fn free_id(config: &Config, name: &str) -> String {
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
