//! From the form to the config: the entry, its keys, and nothing else.

use super::{super::parts::entry_key, Edit, Editor, EditorEvent, SettingsEvent};
use crate::shell::{
    form::{plan::Shape, recorder::name_of, words::slug},
    settings::open_folder,
};
use gpui::{App, Context};
use navgator_core::{
    command::{Bound, Chord},
    config::{change::Now, Config},
    host::Host,
    name::ActionName,
    problem::Problem,
    rebind, starter, user,
    world::Place,
};
use serde_json::{json, Map, Value};
use std::sync::Arc;

impl Editor {
    /// The entry with the changes of the user and nothing else changed.
    pub(in crate::shell::settings) fn draft(&self, cx: &App) -> Map<String, Value> {
        let mut entry = self.edit.entry();
        self.fields.patch(&mut entry, cx);
        entry
    }

    /// Gives the id, if it has one.
    pub(super) fn save(&mut self, cx: &mut Context<Self>) -> Result<String, Problem> {
        match &self.edit {
            Edit::New(list, _) | Edit::Entry(list, _) => return self.save_entry(list, cx),
            Edit::Plugin(id) => self.save_plugin(id, cx)?,
            Edit::NewPlugin => self.make_plugin(cx)?,
            Edit::Lookup => {}
            Edit::Terminal => {
                let program = self.fields.all[0].now(cx);
                self.host.set("Terminal", "app.terminal", &program)?;
            }
        }
        Ok(String::new())
    }

    fn save_entry(
        &mut self,
        list: &'static str,
        cx: &mut Context<Self>,
    ) -> Result<String, Problem> {
        let draft = self.draft(cx);
        let text = |key: &str| draft.get(key).and_then(Value::as_str).unwrap_or_default();
        let (name, address) = match list {
            "sources" if text("name").is_empty() => (text("plugin"), None),
            "sources" => (text("name"), None),
            "rules" => (text("when"), None),
            "actions" => (text("label"), Some("open")),
            _ => (text("title"), Some("site")),
        };
        if list == "rules" && draft.keys().all(|key| key == "when") {
            return Err(Problem::new("This rule changes nothing")
                .because("Say what happens to the items that it finds."));
        }
        if address.is_some_and(|other| !draft.contains_key("run") && !draft.contains_key(other)) {
            return Err(Problem::new("It has nothing to do")
                .because("Give it a program to run or an address."));
        }
        let word = if self.edit.is_new() { "Add" } else { "Change" };
        let (id, place) = self.host.change(&format!("{word} {name}"), |now| {
            let id = match self.edit.text("id").unwrap_or_default() {
                "" if address.is_some() => free_id(&now.config, name),
                id => id.to_string(),
            };
            // Patch what is in the file, and not what we made of it.
            let place = match &self.edit {
                Edit::Entry(_, was) => now.find(list, was)?,
                _ => {
                    let all = now.list(list)?;
                    all.push(Value::Object(self.edit.entry()));
                    all.len() - 1
                }
            };
            if let Some(entry) = now.list(list)?[place].as_object_mut() {
                self.fields.patch(entry, cx);
                if address.is_some() {
                    entry.entry("id").or_insert_with(|| json!(id));
                }
            }
            self.change_keys(&id, now)?;
            Ok((id, place))
        })?;
        self.saved = Some(entry_key(list, place));
        Ok(id)
    }

    fn save_plugin(&self, id: &str, cx: &App) -> Result<(), Problem> {
        self.host.change(&format!("Settings of {id}"), |now| {
            let plugins = now.part("plugins")?;
            let mut entry = plugins.get(id).and_then(Value::as_object).cloned().unwrap_or_default();
            self.fields.patch(&mut entry, cx);
            match entry.is_empty() {
                true => plugins.remove(id),
                false => plugins.insert(id.to_string(), Value::Object(entry)),
            };
            Ok(())
        })
    }

    fn make_plugin(&self, cx: &mut Context<Self>) -> Result<(), Problem> {
        let name = self.text("id", cx);
        let id = if starter::valid_id(&name) { name } else { slug(&name) };
        let world = self.host.world();
        let folder = starter::create(world.as_ref(), &id)?;
        if let Some(path) = world.path(Place::Config, &folder) {
            cx.emit(EditorEvent::Tell(SettingsEvent::Do(open_folder(path))));
        }
        // The plugins folder is watched, so its row comes by itself.
        self.say("The plugin is ready to change".to_string(), cx);
        Ok(())
    }

    pub fn remove(&mut self, cx: &mut Context<Self>) {
        let Edit::Entry(list, was) = &self.edit else {
            return;
        };
        let name = ["label", "title", "when", "name", "plugin"];
        let name = name.iter().find_map(|key| was[*key].as_str()).unwrap_or_default();
        match remove(&self.host, &format!("Remove {name}"), list, was) {
            Ok(()) => cx.emit(EditorEvent::Removed),
            Err(problem) => self.problem = Some(problem),
        }
        cx.notify();
    }

    /// The keys that the user gave and took, for the `[keys]` of the config.
    fn change_keys(&self, id: &str, now: &mut Now) -> Result<(), Problem> {
        let Some(field) = self.fields.all.iter().find(|one| one.plan.shape == Shape::Keys) else {
            return Ok(());
        };
        let only_in = |here: &Value, there: &Value| {
            let there = there.as_array().cloned().unwrap_or_default();
            let keys = here.as_array().into_iter().flatten().filter(|key| !there.contains(key));
            keys.filter_map(|key| key.as_str()?.parse::<Chord>().ok()).collect::<Vec<_>>()
        };
        let bound = Bound::Action(ActionName::short(user::ID, id));
        for chord in only_in(&self.had, &field.value) {
            // Somebody else may have the key by now.
            let keymap = now.config.keymap().unwrap_or_default();
            if keymap.chords_that(|has| has.fits(user::ID, id)).contains(&&chord) {
                now.keys(|keys| rebind::unbind(keys, &chord, &bound));
            }
        }
        for chord in only_in(&field.value, &self.had) {
            let seen = self.seen.get(&chord).map_or(&[][..], Vec::as_slice);
            now.bind(&chord, &bound, seen, |bound| name_of(&self.host, &self.brings, bound))?;
        }
        Ok(())
    }
}

/// Take an entry out of its list. The keys of an action go with it.
pub(in crate::shell::settings) fn remove(
    host: &Arc<Host>,
    what: &str,
    list: &str,
    was: &Value,
) -> Result<(), Problem> {
    host.change(what, |now| {
        let place = now.find(list, was)?;
        now.list(list)?.remove(place);
        let id = was["id"].as_str().filter(|id| !id.is_empty() && list == "actions");
        if let Some(id) = id {
            now.keys(|keys| keys.retain(|_, have| !Bound::from(have.as_str()).fits(user::ID, id)));
        }
        Ok(())
    })
}

/// An id that nothing else has which a key can be bound to.
fn free_id(config: &Config, name: &str) -> String {
    let taken = |id: &str| {
        !matches!(Bound::from(id), Bound::Action(_))
            || config.actions.iter().any(|one| one.id == id)
            || config.previews.iter().any(|one| one.id == id)
    };
    let slug = Some(slug(name)).filter(|slug| !slug.is_empty()).unwrap_or("mine".to_string());
    let more = (2..).map(|number| format!("{slug}-{number}"));
    let mut all = std::iter::once(slug.clone()).chain(more);
    all.find(|id| !taken(id)).expect("there is always another number")
}
