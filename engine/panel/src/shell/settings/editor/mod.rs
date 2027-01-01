//! Edits one entry of the config: a source, a rule, an action, a preview or the
//! settings of a plugin. It is a view of its own, so the settings page and the
//! action menu have the same one.

mod draft;
mod draw;
mod find;
mod forms;
mod save;

pub(super) use draft::{Draft, WAITS};
use forms::TRY;
pub(super) use save::remove;

use super::{keymap::PluginKey, keys::Took, known::Shared, trial::Trial, SettingsEvent};
use crate::{
    later::Later,
    shell::form::{
        fields::Fields,
        filled::Filled,
        plan::{Plan, Shape},
        recorder::{self, command_at, Ask, Heard},
    },
};
use gpui::{App, Context, Entity, EventEmitter, ScrollHandle, Task, Window};
use gpui_component::input::InputState;
use navgator_core::{
    catalog::Catalog,
    command::{Bound, Chord, Command, Where},
    config::{change::entries, Config, UserAction},
    host::Host,
    item::{Item, ItemId},
    list::{self, Matches},
    name::ActionName,
    problem::Problem,
    rebind::Owner,
    user,
};
use serde_json::{json, Map, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

/// Starts the name of the row for a key of a plugin.
const KEY: &str = "#key-";

/// What the form is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// A new entry of this list of the config, and what it starts with.
    New(&'static str, Value),
    /// An entry of this list, as the config has it.
    Entry(&'static str, Value),
    /// `[plugins.<id>]`
    Plugin(String),
    NewPlugin,
    /// Find out why an item does not show.
    Lookup,
    Terminal,
}

impl Edit {
    pub fn source(plugin: &str) -> Self {
        Self::New("sources", json!({ "plugin": plugin }))
    }

    /// The action of the user with this id, or a new one.
    pub fn action(config: &Config, id: Option<&str>) -> Self {
        let mut all = entries(config, "actions").into_iter();
        let known = id.and_then(|id| all.find(|one| one["id"] == id));
        known.map_or(Self::New("actions", json!({})), |was| Self::Entry("actions", was))
    }

    /// Of a source.
    pub(super) fn plugin(&self) -> Option<&str> {
        match self {
            Self::New("sources", was) | Self::Entry("sources", was) => was["plugin"].as_str(),
            _ => None,
        }
    }

    pub fn is_new(&self) -> bool {
        matches!(self, Self::New(..) | Self::NewPlugin)
    }

    fn entry(&self) -> Map<String, Value> {
        match self {
            Self::New(_, was) | Self::Entry(_, was) => was.as_object().cloned(),
            _ => None,
        }
        .unwrap_or_default()
    }

    /// The own action that it is about.
    pub fn action_id(&self) -> Option<&str> {
        matches!(self, Self::Entry("actions", _)).then(|| self.id())
    }

    /// The id that it has in the config.
    fn id(&self) -> &str {
        match self {
            Self::New(_, was) | Self::Entry(_, was) => was["id"].as_str().unwrap_or_default(),
            _ => "",
        }
    }
}

/// The key of the address, for what has one in place of a program.
fn address(list: &str) -> Option<&'static str> {
    match list {
        "actions" => Some("open"),
        "previews" => Some("site"),
        _ => None,
    }
}

/// What the owner of the editor has to do.
#[derive(Clone, Debug, PartialEq)]
pub enum EditorEvent {
    /// It is in the config, with this id if it has one.
    Saved(String),
    Removed,
    Closed,
    /// Another field has the keyboard.
    Focus,
    Tell(SettingsEvent),
    /// Show where the items come from.
    Sources,
    Keys(ShowKeys),
    /// Open the entry in its file.
    InFile,
}

/// What of the keys page to show.
#[derive(Clone, Debug, PartialEq)]
pub enum ShowKeys {
    /// This row.
    One(String),
    /// What the plugin with this name has or could have a key for.
    Of(String),
}

pub struct Editor {
    pub(super) host: Arc<Host>,
    pub edit: Edit,
    pub fields: Fields,
    /// The keys that the action had.
    had: Value,
    /// Who had the new keys when the user gave them to this action.
    seen: BTreeMap<Chord, Vec<Owner>>,
    /// The row of the entry since it was saved.
    pub(super) saved: Option<String>,
    /// What an action can be tried on.
    item: Option<Arc<Item>>,
    /// Quiet lines above the fields.
    pub about: Vec<(&'static str, String)>,
    /// What the plugins bring, for the names of their actions, and the drafts.
    shared: Shared,
    /// The keys of a plugin.
    pub(super) keys: Vec<PluginKey>,
    pub problem: Option<Problem>,
    pub trial: Option<Trial>,
    /// The list that the answers of the lookup come from.
    looked: Arc<Catalog>,
    /// What the search in the form finds.
    pub matches: Option<Matches>,
    /// `false` when its owner has a place for them.
    pub has_buttons: bool,
    /// The user pressed "Try it" once on something that asks first.
    sure: bool,
    /// What stood in the fields when the form opened, or was saved last.
    opened: Vec<(String, Value)>,
    /// What stands in them is from before, and not saved.
    pub(super) is_draft: bool,
    /// The settings of the plugin when the form opened, and as the form knows
    /// them now.
    began: Map<String, Value>,
    known: Map<String, Value>,
    /// The keys that the form changed.
    wrote: BTreeSet<String>,
    pub(super) later: Later<Self>,
    /// Ends the wait for a second Esc.
    stops: Option<Task<()>>,
    pub(super) _wait: Option<Task<()>>,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Editor {
    pub fn new(
        host: Arc<Host>,
        shared: Shared,
        edit: Edit,
        item: Option<Arc<Item>>,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (plans, old) = edit.form(&host, item.is_some());
        // However it goes, nothing of it is lost.
        cx.on_release(|this, cx| _ = this.leave(cx)).detach();
        cx.on_app_quit(|this, cx| {
            this.leave(cx);
            async {}
        })
        .detach();
        let mut fields = Fields::new(plans, &old, scroll, window, cx);
        if matches!(edit, Edit::Plugin(_)) {
            fields.all_saved(cx);
        }
        let keys = fields.all.iter().find(|field| field.plan.shape == Shape::Keys);
        let mut editor = Self {
            host,
            edit,
            had: keys.map(|field| field.value.clone()).unwrap_or_default(),
            fields,
            seen: BTreeMap::new(),
            saved: None,
            item,
            about: Vec::new(),
            shared,
            keys: Vec::new(),
            problem: None,
            trial: None,
            looked: Arc::default(),
            matches: None,
            has_buttons: true,
            sure: false,
            opened: Vec::new(),
            is_draft: false,
            began: old.clone(),
            known: old,
            wrote: BTreeSet::new(),
            later: Later::new(cx),
            stops: None,
            _wait: None,
        };
        editor.opened = editor.fields.typed(cx);
        editor.take_draft(window, cx);
        editor.ask(true, window, cx);
        editor
    }

    /// A row for each key of the plugin, and one for another key.
    pub(super) fn add_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Edit::Plugin(id) = &self.edit else { return };
        let brings = Rc::clone(&self.shared.borrow().brings);
        let brings = brings.get(id);
        // While it is off, a new key would do nothing.
        let acts = brings.is_some_and(|one| !one.actions.is_empty());
        let keys = self.keys.iter().map(|key| (key.signs.clone(), key.does.clone()));
        let more = acts.then(|| {
            ("Add a key…".to_string(), "For an action of this plugin (in [keys])".to_string())
        });
        let all = keys.chain(more).collect::<Vec<_>>();
        for (at, (label, hint)) in all.into_iter().enumerate() {
            let plan = Plan::new(&format!("{KEY}{at}"), label, Shape::Press).hint(hint);
            self.fields.add(plan, &Map::new(), None, window, cx);
        }
    }

    /// `None` when something else than a text has the keyboard.
    pub fn input(&self) -> Option<Entity<InputState>> {
        self.fields.input()
    }

    pub fn on_key(
        &mut self,
        chords: &[Chord],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Took {
        cx.notify();
        let command = recorder::command_in_form(chords, cx);
        match (&self.fields.asks, command) {
            (Some(Ask::Press | Ask::Escape), _) => self.record(chords, window, cx),
            (Some(Ask::Taken(_)), _) => match recorder::answer(command) {
                Some(true) => self.press(self.fields.active, window, cx),
                Some(false) => self.fields.asks = None,
                None => {}
            },
            (
                _,
                Some(Command::Bigger | Command::Smaller | Command::NormalSize | Command::Leave),
            ) => return Took::No,
            (_, Some(Command::Back)) => {
                if !self.fields.suggestions.leave() {
                    self.close(cx);
                }
            }
            (_, Some(Command::RemoveEntry)) if matches!(self.edit, Edit::Entry(..)) => {
                self.remove(cx);
            }
            _ if command_at(&[Where::Menu], chords, cx) == Some(Command::OpenInFile) => {
                self.write(cx);
                cx.emit(EditorEvent::InFile);
            }
            (_, Some(Command::Discard)) if self.can_discard(cx) => self.discard(window, cx),
            // Nothing to fill in, so there is nothing to save.
            (_, Some(Command::Confirm)) if self.fields.all.is_empty() => {
                cx.emit(EditorEvent::Closed);
            }
            // There is nothing to save, so Enter is for the first answer.
            (_, Some(Command::Confirm))
                if self.edit == Edit::Lookup && self.fields.suggestions.picked.is_none() =>
            {
                self.accept(0, window, cx);
            }
            _ => {
                let did = self.fields.key(command, &chords[0], cx);
                if !self.did(did, window, cx) {
                    return Took::Text;
                }
            }
        }
        Took::Yes
    }

    fn say(&self, text: String, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Tell(SettingsEvent::Say(text)));
    }

    // ---------------------------------------------------------------- keys

    fn text(&self, key: &str, cx: &App) -> String {
        self.fields.values(cx).remove(key).unwrap_or_default()
    }

    fn record(&mut self, chords: &[Chord], window: &mut Window, cx: &mut Context<Self>) {
        let again = self.fields.asks.take() == Some(Ask::Escape);
        self.problem = None;
        let field = &mut self.fields.all[self.fields.active];
        if field.plan.shape == Shape::Pressed {
            let escape = chords[0].to_string() == "escape";
            if escape && !again {
                return self.stop_soon(cx);
            }
            // After Esc, another key only ends the wait.
            if escape == again {
                field.push(chords[0].to_string());
                self.ask(true, window, cx);
            }
            return;
        }
        let name = match self.text("label", cx) {
            name if name.is_empty() => "this action".to_string(),
            name => name,
        };
        // A new action has no id yet, and so no keys.
        let action = Bound::Action(ActionName::short(user::ID, self.edit.id()));
        let brings = Rc::clone(&self.shared.borrow().brings);
        match recorder::hear(&self.host, &brings, chords, &action, &name) {
            Heard::Stop => {}
            Heard::Refused(problem) => self.problem = Some(problem),
            Heard::Free(chord) => self.add_key(chord, Vec::new()),
            Heard::Taken(taken) => self.fields.asks = Some(Ask::Taken(taken)),
        }
    }

    /// Esc gives up. Where it can be the key that is wanted, it has a moment to
    /// come once more.
    fn stop_soon(&mut self, cx: &mut Context<Self>) {
        const MOMENT: Duration = Duration::from_millis(1500);
        self.fields.asks = Some(Ask::Escape);
        self.stops = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MOMENT).await;
            // Without the form there is nothing to stop.
            let _ = this.update(cx, |this, cx| {
                if this.fields.asks == Some(Ask::Escape) {
                    this.fields.asks = None;
                    cx.notify();
                }
            });
        }));
    }

    fn add_key(&mut self, chord: Chord, seen: Vec<Owner>) {
        self.fields.all[self.fields.active].push(chord.to_string());
        self.seen.insert(chord, seen);
    }

    /// Run the action once, as it is now, on the selected item.
    fn try_it(&mut self, cx: &mut Context<Self>) -> Result<(), Problem> {
        let Some(item) = &self.item else { return Ok(()) };
        let action = serde_json::from_value::<UserAction>(Value::Object(self.draft(cx)))
            .map_err(|error| Problem::new("The action has a mistake").because(error))?;
        let effect = action.effect(item).ok_or_else(|| {
            Problem::new(format!("It does not fit {}", item.name))
                .because("It has nothing to run, or asks for a value that this item lacks.")
        })?;
        // The question is there because it cannot be undone.
        let question = action.confirm.filter(|_| !self.sure);
        let text = match &question {
            Some(question) => format!("{question} Press it again."),
            None => {
                cx.emit(EditorEvent::Tell(SettingsEvent::Do(effect)));
                format!("Tried it on {}", item.name)
            }
        };
        self.sure = question.is_some();
        self.say(text, cx);
        Ok(())
    }
}

impl Filled for Editor {
    fn fields(&mut self) -> Option<&mut Fields> {
        Some(&mut self.fields)
    }

    fn ask(&mut self, changed: bool, _: &mut Window, cx: &mut Context<Self>) {
        if changed {
            self.problem = None;
            self.sure = false;
            let when = self.fields.all.iter().find(|field| field.plan.shape == Shape::Query);
            // A rule without a search is not finished; an action without one
            // is for all items.
            let when = when.filter(|field| !field.is_missing(cx));
            let (catalog, now) = (self.host.catalog(), self.host.world().now());
            self.matches =
                when.map(|field| list::rule_matches(&catalog, &field.text(cx).into(), now, 4));
            self.try_soon(cx);
            if let Edit::Plugin(id) = &self.edit {
                let config = self.host.config();
                let set = config.plugins.get(id).and_then(Value::as_object);
                let mut set = set.cloned().unwrap_or_default();
                self.fields.patch(&mut set, cx);
                self.host.sample(id, &Value::Object(set));
            }
        }
        self.write_soon(changed, cx);
        self.suggest(cx);
        cx.notify();
    }

    fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.write(cx);
        if self.fields.check(cx) {
            match self.save(cx) {
                Ok(id) => {
                    self.settled(cx);
                    cx.emit(EditorEvent::Saved(id));
                }
                Err(problem) => self.problem = Some(problem),
            }
        }
        cx.emit(EditorEvent::Focus);
        cx.notify();
    }

    fn refocus(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Focus);
    }

    fn press(&mut self, at: usize, _: &mut Window, cx: &mut Context<Self>) {
        match self.fields.asks.take() {
            _ if self.fields.all[at].plan.key == TRY => self.problem = self.try_it(cx).err(),
            _ if self.fields.all[at].plan.shape == Shape::Press => {
                let Edit::Plugin(id) = &self.edit else { return };
                let number = self.fields.all[at].plan.key.strip_prefix(KEY);
                let key = number.and_then(|number| self.keys.get(number.parse::<usize>().ok()?));
                let show = key.map(|key| ShowKeys::One(key.row.clone())).unwrap_or_else(|| {
                    let mut all = self.host.plugin_names().into_iter();
                    let name = all.find(|(have, _)| have == id).map(|(_, name)| name);
                    ShowKeys::Of(name.unwrap_or_default())
                });
                self.write(cx);
                return cx.emit(EditorEvent::Keys(show));
            }
            Some(Ask::Taken(taken)) => self.add_key(taken.chord, taken.owners),
            Some(Ask::Press | Ask::Escape) => {}
            None => {
                self.problem = None;
                self.fields.asks = Some(Ask::Press);
            }
        }
        cx.emit(EditorEvent::Focus);
    }

    fn accept(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(one) = self.fields.suggestions.all.get(at).cloned() else {
            return;
        };
        if self.edit != Edit::Lookup {
            self.fields.accept(&one.value, window, cx);
            self.ask(true, window, cx);
            return self.refocus(window, cx);
        }
        let (id, name) = (ItemId::new(&one.value), one.label);
        // What the answer said counts, not what is true by now.
        match self.looked.get(&id) {
            None => cx.emit(EditorEvent::Sources),
            Some(entry) if entry.hidden.is_some() => {
                // The word of the user is stronger than every rule.
                match self.host.hide(&format!("Always show {name}"), &id, Some(false)) {
                    Ok(()) => self.say(format!("{name} shows from now on"), cx),
                    Err(problem) => self.problem = Some(problem),
                }
                self.suggest(cx);
            }
            Some(_) => cx.emit(EditorEvent::Tell(SettingsEvent::Go(id))),
        }
        cx.notify();
    }
}
