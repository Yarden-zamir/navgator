//! Edits one entry of the config: a source, a rule, an action, a preview or the
//! settings of a plugin. It is a view of its own, so the settings page and the
//! action menu have the same one.

mod draw;
mod find;
mod forms;
mod save;

use forms::TRY;
pub(super) use save::remove;

use super::{keymap::PluginKey, keys::Took, known::Shared, trial::Trial, SettingsEvent, Spot};
use crate::{
    later::Later,
    shell::form::{
        fields::Fields,
        filled::Filled,
        plan::{Plan, Shape},
        recorder::{self, command_at, Ask, Heard},
    },
};
use gpui::{App, AppContext, Context, Entity, EventEmitter, ScrollHandle, Task, Window};
use gpui_component::input::InputState;
use navgator_core::{
    catalog::Catalog,
    command::{Bound, Chord, Command, Where},
    config::{
        change::{entries, is_same},
        Config, UserAction,
    },
    host::Host,
    item::{Item, ItemId},
    list::{self, Matches},
    name::ActionName,
    plugin::Suggestion,
    problem::Problem,
    rebind::Owner,
    user,
};
use serde_json::{json, Map, Value};
use std::{collections::BTreeMap, rc::Rc, sync::Arc, time::Duration};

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

    /// Where it stands. `None` for what is in no file yet.
    pub(super) fn spot(&self, host: &Host) -> Option<Spot> {
        match self {
            Self::Entry(list, was) => {
                let all = entries(&host.config(), list);
                let at = all.iter().position(|one| is_same(list, was, one))?;
                Some(Spot::config([list, &at.to_string()]))
            }
            Self::Plugin(id) => Some(Spot::config(["plugins", id])),
            Self::Terminal => Some(Spot::config(["app", "terminal"])),
            _ => None,
        }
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
    /// Show this row of the keys page, or all that the plugin could have.
    Keys(Option<String>),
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
    /// What the plugins bring, for the names of their actions.
    shared: Shared,
    /// The keys of a plugin.
    pub(super) keys: Vec<PluginKey>,
    pub problem: Option<Problem>,
    pub trial: Option<Trial>,
    /// The list that the answers of the lookup come from.
    looked: Arc<Catalog>,
    /// What the search in the form finds.
    pub matches: Option<Matches>,
    /// What `matches` is for: the list and the text. A pick asks twice, once
    /// itself and once as the text changes.
    counted: Option<(u64, String)>,
    /// The same for what can follow at a place of the text.
    follows: Option<((u64, String, usize), Vec<Suggestion>)>,
    /// `false` when its owner has a place for them.
    pub has_buttons: bool,
    /// The user pressed "Try it" once on something that asks first.
    sure: bool,
    /// What stood in the fields when the form opened, or was saved last.
    opened: Vec<(String, Value)>,
    /// What stands in them is from before, and not saved.
    pub(super) is_draft: bool,
    /// The settings of the plugin, as the form knows them.
    known: Map<String, Value>,
    /// What the form changed of them, and what stood there when it opened.
    wrote: BTreeMap<String, Value>,
    pub(super) later: Later<Self>,
    /// Ends the wait for a second Esc.
    stops: Option<Task<()>>,
    pub(super) _wait: Option<Task<()>>,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Editor {
    /// The form for this. One that the user left with something unsaved is the
    /// same one again.
    pub fn open(
        host: Arc<Host>,
        shared: &Shared,
        edit: Edit,
        item: Option<Arc<Item>>,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let mut forms = std::mem::take(&mut shared.borrow_mut().forms);
        forms.retain(|form| form.read(cx).has_unsaved(cx));
        let known = forms.iter().find(|form| form.read(cx).edit == edit).cloned();
        let form = known.unwrap_or_else(|| {
            let shared = Shared::clone(shared);
            let new = cx.new(|cx| Self::new(host, shared, edit, item.clone(), window, cx));
            forms.push(new.clone());
            new
        });
        shared.borrow_mut().forms = forms;
        form.update(cx, |form, cx| {
            form.is_draft = form.has_unsaved(cx);
            (form.item, form.fields.scroll, form.has_buttons) = (item, scroll, true);
            form.ask(true, window, cx);
        });
        form
    }

    fn new(
        host: Arc<Host>,
        shared: Shared,
        edit: Edit,
        item: Option<Arc<Item>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (plans, old) = edit.form(&host, item.is_some());
        cx.on_app_quit(|this, cx| {
            this.write(cx);
            async {}
        })
        .detach();
        let mut fields = Fields::new(plans, &old, ScrollHandle::new(), window, cx);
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
            counted: None,
            follows: None,
            has_buttons: true,
            sure: false,
            opened: Vec::new(),
            is_draft: false,
            known: old,
            wrote: BTreeMap::new(),
            later: Later::new(cx),
            stops: None,
            _wait: None,
        };
        editor.opened = editor.fields.typed(cx);
        editor
    }

    /// Something stands in the form that is saved nowhere.
    fn has_unsaved(&self, cx: &App) -> bool {
        match self.edit {
            Edit::Lookup => false,
            // What fits is saved already.
            Edit::Plugin(_) => self.fields.all.iter().any(|field| field.is_edited(cx)),
            _ => self.fields.typed(cx) != self.opened,
        }
    }

    /// Something is other than when the form opened.
    pub(super) fn can_discard(&self, cx: &App) -> bool {
        let is = |key| self.known.get(key).unwrap_or(&Value::Null);
        self.has_unsaved(cx) || self.wrote.iter().any(|(key, was)| is(key) != was)
    }

    /// What stands in the form now is saved, or as it was.
    fn settled(&mut self, cx: &App) {
        self.opened = self.fields.typed(cx);
        self.is_draft = false;
    }

    /// The form goes from sight. Gives what to say when something waits in it.
    pub(super) fn leave(&mut self, cx: &App) -> Option<SettingsEvent> {
        self.write(cx);
        let text = "Not saved yet. Your changes wait in the form";
        self.has_unsaved(cx).then(|| SettingsEvent::Say(text.to_string()))
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.leave(cx).into_iter().for_each(|event| cx.emit(EditorEvent::Tell(event)));
        cx.emit(EditorEvent::Closed);
    }

    /// A row for each key of the plugin, and one for another key.
    pub(super) fn add_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Edit::Plugin(id) = &self.edit else { return };
        self.fields.all.retain(|field| !field.plan.key.starts_with(KEY));
        let brings = Rc::clone(&self.shared.borrow().brings);
        let brings = brings.get(id);
        // While it is off, a new key would do nothing.
        let acts = brings.is_some_and(|one| !one.actions.is_empty());
        let keys = self.keys.iter().map(|key| (key.signs.clone(), key.does.clone()));
        let more = acts.then(|| {
            (
                "Add a key…".to_string(),
                "For an action of this plugin, in the panel or in every app".to_string(),
            )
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
                let spot = self.edit.spot(&self.host);
                let none = || vec![SettingsEvent::Say("It is in no file yet".to_string())];
                let all = spot.map_or_else(none, |spot| spot.open(&self.host));
                all.into_iter().for_each(|event| cx.emit(EditorEvent::Tell(event)));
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
            let asks = when.map(|field| (catalog.version, field.text(cx)));
            if asks.is_none() || asks != self.counted {
                let text = asks.as_ref().map(|(_, text)| text.as_str().into());
                self.matches = text.map(|text| list::rule_matches(&catalog, &text, now, 4));
                self.counted = asks;
            }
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
                let number = self.fields.all[at].plan.key.strip_prefix(KEY);
                let key = number.and_then(|number| self.keys.get(number.parse::<usize>().ok()?));
                let show = key.map(|key| key.row.clone());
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
