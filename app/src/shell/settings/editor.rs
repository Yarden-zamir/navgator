//! Edits one entry of the config: a source, a rule, an action, a preview or the
//! settings of a plugin. It is a view of its own, so the settings page and the
//! action menu have the same one.

use super::{
    keys::{command_at, Took},
    own,
    trial::{Answer, Trial},
};
use crate::{
    components::{glyph, problem_card, spinner, Button, Kind},
    shell::{
        config::Edits,
        form::{
            draw_fields,
            fields::{hear, Did, Fields, Filled, Plan, Shape},
            recorder::{self, Ask, Heard},
            words::{count, slug},
            VALUES,
        },
    },
    ui::Ui,
};
use gpui::{
    div, prelude::*, rems, AnyElement, App, Context, Div, Entity, EventEmitter, ScrollHandle,
    SharedString, Task, Window,
};
use gpui_component::input::InputState;
use navgator_core::{
    command::{Bound, Chord, Command, Where},
    config::UserAction,
    host::Host,
    item::{Icon, Item, ItemId},
    list::{self, HiddenReason, Matches},
    plugin::{Effect, Event, Suggestion},
    problem::Problem,
    rebind, starter,
};
use serde_json::{json, Map, Value};
use std::sync::Arc;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

/// Rows in the list below a field that finds items.
const SHOWN: usize = 7;

/// Signs for an action or a preview, by what people look for.
const SIGNS: [(&str, &str); 12] = [
    ("\u{f0e7}", "Bolt"),
    ("\u{f120}", "Terminal"),
    ("\u{f044}", "Editor"),
    ("\u{f08e}", "Open"),
    ("\u{f0ac}", "Web"),
    ("\u{f04b}", "Run"),
    ("\u{f0c3}", "Test"),
    ("\u{f0ad}", "Tool"),
    ("\u{e725}", "Git"),
    ("\u{f07b}", "Folder"),
    ("\u{f135}", "Launch"),
    ("\u{f005}", "Star"),
];

/// What the form is for. `at` is the place of the entry in its list, `None` for
/// a new one.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Source {
        plugin: String,
        at: Option<usize>,
    },
    Rule {
        at: Option<usize>,
    },
    Action {
        at: Option<usize>,
    },
    Preview {
        at: Option<usize>,
    },
    /// `[plugins.<id>]`
    Plugin(String),
    NewPlugin,
    /// Find out why an item does not show.
    Lookup,
    Terminal,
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
    Do(Effect),
    Say(String),
    /// Select this item in the list.
    Go(ItemId),
    /// Show where the items come from.
    Sources,
}

pub(super) enum News {
    Trial(u64, Answer),
    Suggested(u64, Vec<Suggestion>),
}

/// What the lookup found, in the order of the suggestions.
#[derive(Clone, Debug, PartialEq)]
enum Found {
    Hidden(ItemId, String),
    Shown(ItemId),
    /// No source brings it.
    Nowhere,
}

pub struct Editor {
    pub(super) host: Arc<Host>,
    edits: Edits,
    pub edit: Edit,
    pub fields: Fields,
    /// The entry as it was.
    old: Map<String, Value>,
    /// What an action can be tried on.
    item: Option<Arc<Item>>,
    /// Quiet lines above the fields.
    about: Vec<(&'static str, String)>,
    pub problem: Option<Problem>,
    pub trial: Option<Trial>,
    /// What the search in the form finds.
    pub matches: Option<Matches>,
    found: Vec<Found>,
    /// Its owner has no place for them.
    has_buttons: bool,
    /// The user pressed "Try it" once on something that asks first.
    sure: bool,
    pub(super) news: UnboundedSender<News>,
    pub(super) _wait: Option<Task<()>>,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Edit {
    /// The list in the config and the place in it.
    pub fn entry(&self) -> Option<(&'static str, Option<usize>)> {
        match self {
            Self::Source { at, .. } => Some(("sources", *at)),
            Self::Rule { at } => Some(("rules", *at)),
            Self::Action { at } => Some(("actions", *at)),
            Self::Preview { at } => Some(("previews", *at)),
            _ => None,
        }
    }

    pub fn is_new(&self) -> bool {
        matches!(self.entry(), Some((_, None))) || *self == Self::NewPlugin
    }

    /// The start of the keys of its rows.
    pub(super) fn row(&self) -> &'static str {
        match self {
            Self::Source { .. } => "source",
            Self::Rule { .. } => "rule",
            Self::Action { .. } => "action",
            Self::Preview { .. } => "preview",
            _ => "",
        }
    }
}

/// What an editor starts with.
pub struct Start {
    pub edit: Edit,
    pub plans: Vec<Plan>,
    pub old: Map<String, Value>,
    pub item: Option<Arc<Item>>,
    pub about: Vec<(&'static str, String)>,
    pub scroll: ScrollHandle,
    pub has_buttons: bool,
}

impl Editor {
    pub fn new(
        host: Arc<Host>,
        edits: Edits,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (news, mut incoming) = unbounded_channel();
        cx.spawn(async move |this, cx| {
            while let Some(news) = incoming.recv().await {
                let heard = this.update(cx, |this, cx| {
                    match news {
                        News::Trial(turn, answer) => {
                            if let Some(trial) = this.trial.as_mut().filter(|one| one.turn == turn)
                            {
                                trial.hear(answer);
                            }
                        }
                        News::Suggested(turn, all) => this.suggested(turn, all),
                    }
                    cx.notify();
                });
                if heard.is_err() {
                    return;
                }
            }
        })
        .detach();
        let fields = Fields::new(start.plans, &start.old, start.scroll, window, cx);
        let mut editor = Self {
            host,
            edits,
            edit: start.edit,
            fields,
            old: start.old,
            item: start.item,
            about: start.about,
            problem: None,
            trial: None,
            matches: None,
            found: Vec::new(),
            has_buttons: start.has_buttons,
            sure: false,
            news,
            _wait: None,
        };
        editor.ask(true, window, cx);
        editor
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
        let command = command_at(&[Where::Form, Where::Always], chords, cx);
        match self.fields.asks.clone() {
            Some(Ask::Press) => {
                self.record(&chords[0], cx);
                return Took::Yes;
            }
            Some(Ask::Taken(_)) => {
                match recorder::answer(command) {
                    Some(true) => self.press(self.fields.active, window, cx),
                    Some(false) => self.fields.asks = None,
                    None => {}
                }
                cx.notify();
                return Took::Yes;
            }
            None => {}
        }
        match command {
            Some(Command::Bigger | Command::Smaller | Command::NormalSize | Command::Leave) => {
                return Took::No;
            }
            Some(Command::Back) => {
                if !self.fields.suggestions.leave() {
                    cx.emit(EditorEvent::Closed);
                }
                cx.notify();
                return Took::Yes;
            }
            // There is nothing to save, so Enter is for the first answer.
            Some(Command::Confirm)
                if self.edit == Edit::Lookup && self.fields.suggestions.picked.is_none() =>
            {
                self.accept(0, window, cx);
                return Took::Yes;
            }
            _ => {}
        }
        let did = self.fields.key(command, &chords[0]);
        if self.did(did, window, cx) {
            Took::Yes
        } else {
            Took::Text
        }
    }

    // ---------------------------------------------------------------- keys

    /// What the action is called in the keymap. A new one has no name yet.
    fn bound(&self) -> Bound {
        Bound::Action(self.id().to_string())
    }

    fn id(&self) -> &str {
        self.old
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    fn text(&self, key: &str, cx: &App) -> String {
        self.fields.values(cx).remove(key).unwrap_or_default()
    }

    fn record(&mut self, chord: &Chord, cx: &mut Context<Self>) {
        self.fields.asks = None;
        self.problem = None;
        let name = match self.text("label", cx) {
            name if name.is_empty() => "this action".to_string(),
            name => name,
        };
        match recorder::hear(&self.host, chord, &self.bound(), &name) {
            Heard::Stop => {}
            Heard::Refused(problem) => self.problem = Some(problem),
            Heard::Free(chord) => self.add_key(&chord),
            Heard::Taken(taken) => self.fields.asks = Some(Ask::Taken(taken)),
        }
        cx.notify();
    }

    fn add_key(&mut self, chord: &Chord) {
        let active = self.fields.active;
        let field = &mut self.fields.all[active];
        let mut keys = field.value.as_array().cloned().unwrap_or_default();
        let key = json!(chord.to_string());
        if !keys.contains(&key) {
            keys.push(key);
        }
        field.value = Value::Array(keys);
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

    // --------------------------------------------------------- suggestions

    fn suggest(&mut self, cx: &mut Context<Self>) {
        let active = self.fields.active;
        let turn = self.fields.suggestions.ask(active);
        let Some(field) = self.fields.field() else {
            return;
        };
        let text = field.text(cx);
        let cursor = field
            .input
            .as_ref()
            .map_or(0, |input| input.read(cx).cursor())
            .min(text.len());
        let all = match (&self.edit, &field.plan.shape) {
            (Edit::Lookup, _) => {
                let (found, all) = self.look_up(&text);
                self.found = found;
                all
            }
            (_, Shape::Query) => complete(&self.host, &text, cursor),
            (_, Shape::Icon) => signs(&text),
            (Edit::Source { plugin, .. }, _) if field.plan.suggests => {
                let (send, values) = (self.news.clone(), self.fields.values(cx));
                let key = field.plan.key.clone();
                let cancel = self
                    .host
                    .suggest_source(plugin, &key, &values, move |event| {
                        if let Event::Item(all) = event {
                            // The form may be closed by now.
                            let _ = send.send(News::Suggested(turn, all));
                        }
                    });
                self.fields.suggestions.until(cancel);
                return;
            }
            _ if field.plan.inserts => insert(&text, cursor, self.item.as_deref()),
            _ => Vec::new(),
        };
        self.fields.suggestions.hear(turn, all);
    }

    fn suggested(&mut self, turn: u64, mut all: Vec<Suggestion>) {
        // A source that is there already is no suggestion.
        if let (Edit::Source { plugin, .. }, Some(field)) = (&self.edit, self.fields.field()) {
            let config = self.host.config();
            all.retain(|one| {
                !config.sources.iter().any(|source| {
                    source.plugin == *plugin
                        && source.options.get(&field.plan.key) == Some(&json!(one.value))
                })
            });
        }
        all.truncate(SHOWN);
        self.fields.suggestions.hear(turn, all);
    }

    /// Why an item does not show, or where it is. First what is hidden, since
    /// that is what the user misses.
    fn look_up(&self, text: &str) -> (Vec<Found>, Vec<Suggestion>) {
        let catalog = self.host.catalog();
        let text = text.trim().to_lowercase();
        let words = text.split_whitespace().collect::<Vec<_>>();
        let named = catalog.entries.iter().filter_map(|entry| {
            let prefix = entry.item.prefix.as_deref().unwrap_or_default();
            let name = format!("{prefix}{}", entry.item.name);
            let lower = name.to_lowercase();
            let fits = words.iter().all(|word| lower.contains(word));
            // Without a name, only what is hidden is worth a line.
            (fits && (entry.hidden || !words.is_empty())).then_some((entry, name))
        });
        let mut named = named.collect::<Vec<_>>();
        named.sort_by_key(|(entry, _)| !entry.hidden);
        named.truncate(SHOWN);
        let (mut found, mut told) = (Vec::new(), Vec::new());
        for (entry, name) in named {
            let id = entry.item.id.clone();
            let about = if entry.hidden {
                match self.host.why_hidden(&id) {
                    Some(HiddenReason::Rule { when, .. }) => format!("the rule {when}"),
                    Some(HiddenReason::UserMark) => "you hid it".to_string(),
                    Some(HiddenReason::Below(above)) => format!("{above} is hidden"),
                    None => String::new(),
                }
            } else {
                match entry.above.last() {
                    Some(above) => format!("it shows, inside {above}"),
                    None => "it shows".to_string(),
                }
            };
            told.push(Suggestion {
                value: id.to_string(),
                label: name.clone(),
                about,
                icon: entry.item.icon.clone(),
            });
            found.push(if entry.hidden {
                Found::Hidden(id, name)
            } else {
                Found::Shown(id)
            });
        }
        if found.is_empty() && !words.is_empty() {
            found.push(Found::Nowhere);
            told.push(Suggestion {
                label: "No source brings this".to_string(),
                about: "see the sources".to_string(),
                icon: Some(Icon::Glyph("\u{f1c0}".to_string())),
                ..Suggestion::default()
            });
        }
        (found, told)
    }

    // ---------------------------------------------------------------- save

    /// The entry with the changes of the user and nothing else changed.
    pub(super) fn draft(&self, cx: &App) -> Map<String, Value> {
        let mut entry = self.old.clone();
        self.fields.patch(&mut entry, cx);
        entry
    }

    fn save(&mut self, cx: &mut Context<Self>) -> Result<(), Problem> {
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

    fn save_entry(&mut self, cx: &mut Context<Self>) -> Result<(), Problem> {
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

    fn save_plugin(&self, id: &str, cx: &mut Context<Self>) -> Result<(), Problem> {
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

    fn make_plugin(&self, cx: &mut Context<Self>) -> Result<(), Problem> {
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
            cx.emit(EditorEvent::Do(super::open_folder(path)));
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

    /// Run the action once, as it is now, on the selected item.
    fn try_it(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        let draft = self.draft(cx);
        let action = serde_json::from_value::<UserAction>(Value::Object(
            draft
                .into_iter()
                .filter(|(key, _)| !key.starts_with('#'))
                .collect(),
        ));
        let action = match action {
            Ok(action) => action,
            Err(error) => {
                self.problem = Some(Problem::new("The action has a mistake").because(error));
                return;
            }
        };
        let Some(item) = &self.item else { return };
        let Some(effect) = action.effect(item) else {
            self.problem = Some(
                Problem::new(format!("It does not fit {}", item.name))
                    .because("It has nothing to run, or asks for a value that this item lacks."),
            );
            return;
        };
        // The question is there because it cannot be undone.
        if let Some(question) = action.confirm.filter(|_| !self.sure) {
            self.sure = true;
            cx.emit(EditorEvent::Say(format!("{question} Press it again.")));
            return;
        }
        self.sure = false;
        cx.emit(EditorEvent::Do(effect));
        cx.emit(EditorEvent::Say(format!("Tried it on {}", item.name)));
    }
}

impl Filled for Editor {
    fn fields(&mut self) -> Option<&mut Fields> {
        Some(&mut self.fields)
    }

    fn ask(&mut self, changed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if changed {
            self.problem = None;
            self.sure = false;
            let mut fields = self.fields.all.iter();
            let when = fields.find(|field| field.plan.shape == Shape::Query);
            // A rule without a search is not finished; an action without one
            // is for all items.
            let when = when.filter(|field| !field.is_missing(cx));
            let now = self.host.world().now();
            self.matches = when.map(|field| {
                let catalog = self.host.catalog();
                list::rule_matches(&catalog, &field.text(cx), now, 4)
            });
            self.try_soon(window, cx);
        }
        self.suggest(cx);
        cx.notify();
    }

    fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.fields.check(cx) {
            if let Err(problem) = self.save(cx) {
                self.problem = Some(problem);
            }
        }
        cx.emit(EditorEvent::Focus);
        cx.notify();
    }

    fn refocus(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(EditorEvent::Focus);
    }

    fn press(&mut self, at: usize, _: &mut Window, cx: &mut Context<Self>) {
        match (&self.fields.all[at].plan.shape, self.fields.asks.take()) {
            (Shape::Keys, Some(Ask::Taken(taken))) => self.add_key(&taken.chord),
            (Shape::Keys, Some(Ask::Press)) => {}
            (Shape::Keys, None) => {
                self.problem = None;
                self.fields.asks = Some(Ask::Press);
            }
            _ => self.try_it(cx),
        }
        cx.emit(EditorEvent::Focus);
    }

    fn accept(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit != Edit::Lookup {
            let one = self.fields.suggestions.all.get(at);
            if let Some(value) = one.map(|one| one.value.clone()) {
                self.fields.set_text(self.fields.active, &value, window, cx);
            }
            self.ask(true, window, cx);
            return self.refocus(window, cx);
        }
        match self.found.get(at).cloned() {
            Some(Found::Hidden(id, name)) => {
                // The word of the user is stronger than every rule.
                let what = format!("Always show {name}");
                match self.edits.hide(&what, &id, Some(false)) {
                    Ok(()) => cx.emit(EditorEvent::Say(format!("{name} shows from now on"))),
                    Err(problem) => self.problem = Some(problem),
                }
                self.suggest(cx);
            }
            Some(Found::Shown(id)) => cx.emit(EditorEvent::Go(id)),
            Some(Found::Nowhere) => cx.emit(EditorEvent::Sources),
            None => {}
        }
        cx.notify();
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
pub(super) fn remove(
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

/// Ways to go on with a search. The value is the whole new text.
fn complete(host: &Host, text: &str, cursor: usize) -> Vec<Suggestion> {
    let options = list::complete(&host.catalog(), text, cursor);
    let finished = options
        .iter()
        .any(|one| one.text == text[one.range.clone()]);
    if finished {
        return Vec::new();
    }
    let options = options.into_iter().take(SHOWN);
    options
        .map(|one| {
            let mut value = text.to_string();
            value.replace_range(one.range, &one.text);
            // `lang:` waits for its value; anything else is finished.
            if !value.ends_with(':') {
                value.push(' ');
            }
            Suggestion {
                value,
                label: one.text,
                about: one.about,
                icon: None,
            }
        })
        .collect()
}

/// The signs whose name fits, or all of them next to one that is there.
fn signs(text: &str) -> Vec<Suggestion> {
    let text = text.trim().to_lowercase();
    let known = text.is_empty() || SIGNS.iter().any(|(sign, _)| *sign == text);
    let fit = SIGNS
        .iter()
        .filter(|(_, name)| known || name.to_lowercase().contains(&text));
    fit.map(|(sign, name)| Suggestion {
        value: sign.to_string(),
        label: name.to_string(),
        ..Suggestion::default()
    })
    .collect()
}

/// Values of the item after a `{`, with what they are now.
fn insert(text: &str, cursor: usize, item: Option<&Item>) -> Vec<Suggestion> {
    let Some(before) = text.get(..cursor) else {
        return Vec::new();
    };
    let Some(start) = before.rfind('{').filter(|at| !before[*at..].contains('}')) else {
        return Vec::new();
    };
    let typed = &before[start..];
    let facts = item.into_iter().flat_map(|item| item.facts.keys());
    let facts = facts
        .filter(|key| *key != "files")
        .map(|key| format!("{{{key}}}"));
    let names = VALUES.iter().map(ToString::to_string).chain(facts);
    let nothing = navgator_core::plugin::Values::new();
    names
        .filter(|name| name.starts_with(typed) && name != typed)
        .take(SHOWN)
        .map(|name| Suggestion {
            value: format!("{}{name}{}", &text[..start], &text[cursor..]),
            about: navgator_core::user::fill(&name, item, &nothing).unwrap_or_default(),
            label: name,
            icon: None,
        })
        .collect()
}

// ------------------------------------------------------------------ draw

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let palette = ui.palette;
        let hear = hear(cx);
        // What the values lead to stands below the field that decides it.
        let decides = self.fields.all.iter().rposition(|one| {
            one.plan.shape == Shape::Query || (one.plan.required && self.trial.is_some())
        });
        let last = self.fields.all.len().saturating_sub(1);
        let fields = draw_fields(&self.fields, &hear, &ui, cx, |at| {
            let here = at == decides.unwrap_or(last);
            here.then(|| self.outcome(&ui, cx))
                .into_iter()
                .flatten()
                .collect()
        });
        let about = self.about.iter().map(|(name, all)| {
            div()
                .flex()
                .gap(rems(0.6))
                .text_size(rems(ui.size.small))
                .child(
                    div()
                        .flex_none()
                        .w(rems(5.))
                        .text_color(palette.muted)
                        .child(*name),
                )
                .child(div().flex_1().min_w_0().child(all.clone()))
        });
        let about = about.collect::<Vec<_>>();
        let problem = self.problem.as_ref();
        div()
            .id("form")
            .w_full()
            .flex()
            .flex_col()
            .gap(rems(0.6))
            // It is not the row around it that the user clicks.
            .on_click(|_, _, cx| cx.stop_propagation())
            .children(about)
            .children(fields)
            .children(problem.map(|problem| problem_card(problem, None, None, &ui)))
            .children(self.has_buttons.then(|| self.buttons(&cx.entity())))
    }
}

impl Editor {
    fn outcome(&self, ui: &Ui, cx: &App) -> Option<AnyElement> {
        let palette = ui.palette;
        let line = |sign: AnyElement, text: String, more: String| {
            div()
                .px(rems(0.5))
                .py(rems(0.3))
                .flex()
                .gap(rems(0.5))
                .rounded(palette.corner())
                .bg(palette.raised)
                .child(sign)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(palette.strong())
                                .child(SharedString::from(text)),
                        )
                        .when(!more.is_empty(), |texts| {
                            texts.child(
                                div()
                                    .text_size(rems(ui.size.small))
                                    .text_color(palette.muted)
                                    .child(SharedString::from(more)),
                            )
                        }),
                )
        };
        let look = || glyph("\u{f002}", ui).text_color(palette.accent);
        if let Some(trial) = &self.trial {
            let sign = if trial.loading {
                spinner("trial", cx).into_any_element()
            } else {
                look().into_any_element()
            };
            // The items of an entry that is there are not new, and nobody else
            // has them.
            let more = if self.edit.is_new() {
                trial.news()
            } else {
                String::new()
            };
            let problem = trial.problem.as_ref();
            let found = problem.is_none() || !trial.is_empty();
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems(0.4))
                    .children(found.then(|| line(sign, trial.found(), more)))
                    .children(problem.map(|problem| problem_card(problem, None, None, ui)))
                    .into_any_element(),
            );
        }
        let matches = self.matches.as_ref()?;
        let text = match matches.count {
            0 => "No item now".to_string(),
            some => count(some, "item"),
        };
        let more = super::rules::names(matches);
        Some(line(look().into_any_element(), text, more).into_any_element())
    }

    /// What ends the form. It stands below the fields, or in the footer of a dialog
    /// where it never scrolls away.
    pub fn buttons(&self, editor: &Entity<Self>) -> Div {
        let failed = self.trial.as_ref().is_some_and(|one| one.problem.is_some());
        let verb = match &self.edit {
            Edit::Lookup => None,
            Edit::NewPlugin => Some("Make it"),
            edit if edit.is_new() && failed => Some("Add it anyway"),
            edit if edit.is_new() => Some("Add"),
            _ => Some("Save"),
        };
        let there = self.edit.entry().is_some_and(|(_, at)| at.is_some());
        let (remove, close, save) = (editor.clone(), editor.clone(), editor.clone());
        div()
            .flex_1()
            .flex()
            .items_center()
            .gap(rems(0.5))
            .children(there.then(|| {
                Button::new("form-remove", "Remove", Kind::Plain)
                    .on_click(move |_, _, cx| remove.update(cx, |editor, cx| editor.remove(cx)))
            }))
            .child(div().flex_1())
            .child(
                Button::of(Command::Back, Kind::Plain)
                    .icon(None)
                    .label(if verb.is_some() { "Cancel" } else { "Done" })
                    .on_click(move |_, _, cx| {
                        close.update(cx, |_, cx| cx.emit(EditorEvent::Closed))
                    }),
            )
            .children(verb.map(|verb| {
                Button::of(Command::Confirm, Kind::Primary)
                    .icon(None)
                    .label(verb)
                    .on_click(move |_, window, cx| {
                        save.update(cx, |editor, cx| editor.did(Did::Submit, window, cx));
                    })
            }))
    }
}

/// The editor of an action of the user, for the menu and for the settings.
#[allow(clippy::too_many_arguments)] // What both places know.
pub fn action(
    host: Arc<Host>,
    edits: Edits,
    at: Option<usize>,
    item: Option<Arc<Item>>,
    scroll: ScrollHandle,
    has_buttons: bool,
    window: &mut Window,
    cx: &mut Context<Editor>,
) -> Editor {
    let start = Start {
        edit: Edit::Action { at },
        plans: own::action_plans(item.is_some()),
        old: own::action_values(&host, at),
        item,
        about: Vec::new(),
        scroll,
        has_buttons,
    };
    Editor::new(host, edits, start, window, cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_brace_offers_the_values_of_the_item() {
        let mut item = Item::new(ItemId::path("/c/tide"), "repo", "tide");
        item.path = Some("/c/tide".to_string());
        item.facts.insert("lang".to_string(), "Rust".to_string());
        let text = "code {pa --new";
        let all = insert(text, "code {pa".len(), Some(&item));
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].value, "code {path} --new");
        assert_eq!(all[0].about, "/c/tide");
        let lang = insert("echo {la", 8, Some(&item));
        assert_eq!(lang[0].label, "{lang}");
        assert!(insert("echo {path}", 11, Some(&item)).is_empty());
        assert!(insert("echo", 4, Some(&item)).is_empty());
    }

    #[test]
    fn signs_are_found_by_name() {
        assert_eq!(signs("").len(), SIGNS.len());
        assert_eq!(
            signs(SIGNS[3].0).len(),
            SIGNS.len(),
            "to choose another one"
        );
        assert_eq!(signs("term")[0].value, SIGNS[1].0);
        assert!(signs("https://x.dev/a.png").is_empty());
    }
}
