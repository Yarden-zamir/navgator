//! Edits one entry of the config: a source, a rule, an action, a preview or the
//! settings of a plugin. It is a view of its own, so the settings page and the
//! action menu have the same one.

mod draw;
mod find;
mod save;

pub(super) use save::remove;

use super::{
    keys::{command_at, Took},
    own,
    trial::{Answer, Trial},
};
use crate::shell::{
    config::Edits,
    form::{
        fields::Fields,
        filled::Filled,
        plan::{Plan, Shape},
        recorder::{self, Ask, Heard},
    },
};
use find::Found;
use gpui::{App, Context, Entity, EventEmitter, ScrollHandle, Task, Window};
use gpui_component::input::InputState;
use navgator_core::{
    command::{Bound, Chord, Command},
    config::UserAction,
    host::Host,
    item::{Item, ItemId},
    list::{self, Matches},
    plugin::{Effect, Suggestion},
    problem::Problem,
    rebind::Owner,
};
use serde_json::{json, Map, Value};
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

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

pub struct Editor {
    pub(super) host: Arc<Host>,
    edits: Edits,
    pub edit: Edit,
    pub fields: Fields,
    /// The entry as it was.
    old: Map<String, Value>,
    /// Where it is in its list since it was saved.
    pub place: Option<usize>,
    /// Who had the new keys when the user gave them to this action.
    seen: BTreeMap<Chord, Vec<Owner>>,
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
            place: None,
            seen: BTreeMap::new(),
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
        let command = command_at(recorder::IN_FORMS, chords, cx);
        match self.fields.asks.clone() {
            Some(Ask::Press) => {
                self.record(chords, cx);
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

    fn record(&mut self, chords: &[Chord], cx: &mut Context<Self>) {
        self.fields.asks = None;
        self.problem = None;
        let name = match self.text("label", cx) {
            name if name.is_empty() => "this action".to_string(),
            name => name,
        };
        match recorder::hear(&self.host, chords, &self.bound(), &name) {
            Heard::Stop => {}
            Heard::Refused(problem) => self.problem = Some(problem),
            Heard::Free(chord) => self.add_key(&chord, Vec::new()),
            Heard::Taken(taken) => self.fields.asks = Some(Ask::Taken(taken)),
        }
        cx.notify();
    }

    fn add_key(&mut self, chord: &Chord, seen: Vec<Owner>) {
        self.seen.insert(chord.clone(), seen);
        let active = self.fields.active;
        let field = &mut self.fields.all[active];
        let mut keys = field.value.as_array().cloned().unwrap_or_default();
        let key = json!(chord.to_string());
        if !keys.contains(&key) {
            keys.push(key);
        }
        field.value = Value::Array(keys);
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
            (Shape::Keys, Some(Ask::Taken(taken))) => {
                self.add_key(&taken.chord, taken.owners);
            }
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
