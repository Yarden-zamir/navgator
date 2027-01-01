//! From the form to the config: the entry, its keys, and nothing else.

use super::{super::parts::entry_key, address, Edit, Editor, EditorEvent, SettingsEvent};
use crate::shell::{
    form::{fields::Field, plan::Shape, recorder::name_of, words::slug, Fields, Filled},
    settings::open_folder,
};
use gpui::{App, Context, Window};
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
use std::{rc::Rc, sync::Arc, time::Duration};

/// So long without a letter, a text is finished.
const REST: Duration = Duration::from_millis(600);

/// What the user calls an entry of any list. A source can have options with the
/// other names.
fn name(entry: &Map<String, Value>) -> &str {
    let keys = ["name", "plugin", "label", "title", "when"];
    let mut names = keys.iter().filter_map(|key| entry.get(*key)?.as_str());
    names.find(|name| !name.is_empty()).unwrap_or_default()
}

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
            // Each change is saved already.
            Edit::Plugin(_) => {}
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
        let (name, address) = (name(&draft), address(list));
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
            let id = match self.edit.id() {
                "" if address.is_some() => now.config.free_id(name),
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

    /// A plugin is set at once: a choice when it is made, a text when the user
    /// rests or leaves it.
    pub(super) fn write_soon(&mut self, changed: bool, cx: &mut Context<Self>) {
        if !matches!(self.edit, Edit::Plugin(_)) {
            return;
        }
        let types = self.fields.field().is_some_and(Field::is_begun);
        if !changed || !types {
            return self.write(cx);
        }
        self._wait = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| {
                this.write(cx);
                cx.notify();
            });
        }));
    }

    /// Write what fits of the settings of a plugin. What does not says why at
    /// its field.
    pub(super) fn write(&mut self, cx: &App) {
        let Edit::Plugin(id) = &self.edit else { return };
        self._wait = None;
        let mut entry = settings_of(&self.host.config(), id);
        let fits = |with: &Map<_, _>| self.host.try_settings(id, &Value::Object(with.clone()));
        let taken = self.fields.take(&mut entry, fits, cx);
        if taken.is_empty() {
            return;
        }
        let names = taken.iter().map(|at| self.fields.all[*at].plan.label.to_string());
        let what = format!("{id}: {}", names.collect::<Vec<_>>().join(", "));
        let written = change_plugin(&self.host, &what, id, |entry| {
            taken.iter().for_each(|at| self.fields.patch_one(*at, entry, cx));
        });
        match written {
            Ok(now) => {
                for at in taken {
                    self.fields.saved(at, cx);
                    let key = &self.fields.all[at].plan.key;
                    let was = self.known.get(key).cloned().unwrap_or_default();
                    self.wrote.entry(key.clone()).or_insert(was);
                }
                self.known = now;
            }
            Err(problem) => {
                // The plugin must not have what the config has not.
                let _ = self.host.try_settings(id, &Value::Object(self.known.clone()));
                self.problem = Some(problem);
            }
        }
    }

    /// Put back what the form changed, and nothing that others did meanwhile.
    pub(super) fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Edit::Plugin(id) = &self.edit else {
            return self.fill_again(window, cx);
        };
        self._wait = None;
        let result = change_plugin(&self.host, &format!("{id}: as before"), id, |entry| {
            for (key, was) in &self.wrote {
                match was {
                    _ if entry.get(key) != self.known.get(key) => None,
                    Value::Null => entry.remove(key),
                    was => entry.insert(key.clone(), was.clone()),
                };
            }
        });
        self.fill_again(window, cx);
        self.problem = result.err();
    }

    /// The config has other settings of the plugin by now, as after an undo.
    pub(in crate::shell::settings) fn follow(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Edit::Plugin(id) = &self.edit else { return };
        let waits = self._wait.is_some() || !self.fields.wrong.is_empty();
        if !waits && settings_of(&self.host.config(), id) != self.known {
            self.fill_again(window, cx);
            cx.notify();
        }
    }

    fn fill_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (plans, old) = self.edit.form(&self.host, self.item.is_some());
        let (active, scroll) = (self.fields.active, self.fields.scroll.clone());
        self.fields = Fields::new(plans, &old, scroll, window, cx);
        self.add_keys(window, cx);
        if matches!(self.edit, Edit::Plugin(_)) {
            self.fields.all_saved(cx);
        }
        self.fields.active = active;
        self.known = old;
        self.seen.clear();
        self.settled(cx);
        self.ask(true, window, cx);
        cx.emit(EditorEvent::Focus);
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
        let Edit::Entry(list, was) = &self.edit else { return };
        let what = format!("Remove {}", name(&self.edit.entry()));
        match remove(&self.host, &what, list, was) {
            Ok(()) => {
                self.settled(cx);
                cx.emit(EditorEvent::Removed);
            }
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
        let brings = Rc::clone(&self.shared.borrow().brings);
        for chord in only_in(&field.value, &self.had) {
            let seen = self.seen.get(&chord).map_or(&[][..], Vec::as_slice);
            now.bind(&chord, &bound, seen, |bound| name_of(&self.host, &brings, bound))?;
        }
        Ok(())
    }
}

/// `[plugins.<id>]`
fn settings_of(config: &Config, id: &str) -> Map<String, Value> {
    config.plugins.get(id).and_then(Value::as_object).cloned().unwrap_or_default()
}

/// Change the settings of a plugin in the config. Gives all that it has then.
fn change_plugin(
    host: &Arc<Host>,
    what: &str,
    id: &str,
    change: impl FnOnce(&mut Map<String, Value>),
) -> Result<Map<String, Value>, Problem> {
    host.change(what, |now| {
        let mut entry = settings_of(&now.config, id);
        change(&mut entry);
        let plugins = now.part("plugins")?;
        match entry.is_empty() {
            true => plugins.remove(id),
            false => plugins.insert(id.to_string(), Value::Object(entry.clone())),
        };
        Ok(entry)
    })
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
