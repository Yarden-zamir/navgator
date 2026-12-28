//! The settings: a page beside the list, so that each change shows on the real
//! thing at once.

mod app;
mod controls;
mod draw;
mod editor;
mod keymap;
mod keys;
mod look;
mod own;
mod parts;
mod plugins;
mod rules;
mod sources;
mod trial;

pub(super) use controls::switch;
pub use editor::{action as action_editor, Editor, EditorEvent};
pub use keys::Took;
pub use parts::{Control, Part, Row};

pub use super::config::ensure as ensure_config;
use super::{
    config::{is_same, Edits, Now},
    form::plan::Plan,
};
use editor::{Edit, Start};
use gpui::{
    prelude::*, Context, Entity, EventEmitter, FocusHandle, ScrollHandle, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use keymap::Recording;
use navgator_core::{
    command::Chord,
    config::Config,
    host::{Brings, Host},
    item::{Item, ItemId},
    plugin::Effect,
    problem::Problem,
    theme::Theme,
    world::Place,
};
use parts::Shift;
use serde_json::{Map, Value};
use std::{collections::BTreeMap, rc::Rc, sync::Arc};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Look,
    List,
    Sources,
    Rules,
    Actions,
    Previews,
    Plugins,
    Keys,
    App,
}

impl Section {
    pub const ALL: [Self; 9] = [
        Self::Look,
        Self::List,
        Self::Sources,
        Self::Rules,
        Self::Actions,
        Self::Previews,
        Self::Plugins,
        Self::Keys,
        Self::App,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Look => "Look",
            Self::List => "List",
            Self::Sources => "Sources",
            Self::Rules => "Rules",
            Self::Actions => "Actions",
            Self::Previews => "Previews",
            Self::Plugins => "Plugins",
            Self::Keys => "Keys",
            Self::App => "App",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Look => "\u{f1fc}",
            Self::List => "\u{f03a}",
            Self::Sources => "\u{f1c0}",
            Self::Rules => "\u{f0b0}",
            Self::Actions => "\u{f0e7}",
            Self::Previews => "\u{f06e}",
            Self::Plugins => "\u{f1e6}",
            Self::Keys => "\u{f11c}",
            Self::App => "\u{f2d0}",
        }
    }
}

/// What the page asks of the shell. Commands and actions go through `Ui::run`.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsEvent {
    Do(Effect),
    Say(String),
    /// Select this item in the list.
    Go(ItemId),
}

/// What happened outside the main thread.
enum News {
    /// A plugin knows a source that the user may want.
    Place(sources::Offer),
    Cache(u64),
    Cleared(Result<(), Problem>),
}

/// The themes that there are, and the files that are none.
#[derive(Clone, Default)]
pub struct Themes {
    pub all: Vec<Theme>,
    /// The id of each file with a mistake.
    pub broken: Vec<(String, Problem)>,
}

pub struct Page {
    host: Arc<Host>,
    edits: Edits,
    pub themes: Themes,
    /// The zoom of the app, which comes on top of the text size.
    zoom: f32,
    pub section: Section,
    pub search: Entity<InputState>,
    text: String,
    pub parts: Vec<Part>,
    /// The part with the selected row.
    pub at: usize,
    /// The form that is open, and the row that it hangs below.
    pub editor: Option<Entity<Editor>>,
    editor_at: SharedString,
    /// The entry that it changes, as the config had it.
    editor_entry: Value,
    _editor: Option<Subscription>,
    /// What the user can try an action on.
    pub item: Option<Arc<Item>>,
    pub recording: Option<Recording>,
    /// Show only what this key does.
    pressed: Option<Chord>,
    /// What went wrong, and at which row.
    pub problem: Option<(SharedString, Problem)>,
    brings: BTreeMap<String, Brings>,
    offers: Vec<sources::Offer>,
    asked: bool,
    cache: Option<u64>,
    measured: bool,
    /// The user pressed once on something that cannot be undone.
    sure: Option<SharedString>,
    news: UnboundedSender<News>,
    scroll: ScrollHandle,
    pub sidebar: ScrollHandle,
    /// Has the keyboard while no text field needs it.
    root: FocusHandle,
    _changes: Subscription,
}

impl EventEmitter<SettingsEvent> for Page {}

impl Page {
    pub fn new(
        host: Arc<Host>,
        edits: Edits,
        themes: Themes,
        zoom: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (news, incoming) = unbounded_channel();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the settings"));
        let changes = cx.subscribe_in(&search, window, |this, input, event, _, cx| match event {
            InputEvent::Change => {
                let text = input.read(cx).value().trim().to_lowercase();
                if text != this.text {
                    this.text = text;
                    this.pressed = None;
                    this.problem = None;
                    this.leave_editor(cx);
                    this.at = 0;
                    this.refresh(cx);
                    this.scroll.scroll_to_item(0);
                }
            }
            // A click into the search leaves a form as it is, but the keys go
            // to the search now.
            InputEvent::Focus => cx.notify(),
            _ => {}
        });
        Self::listen(incoming, window, cx);
        let mut page = Self {
            host,
            edits,
            themes,
            zoom,
            section: Section::Look,
            search,
            text: String::new(),
            parts: Vec::new(),
            at: 0,
            editor: None,
            editor_at: SharedString::default(),
            editor_entry: Value::Null,
            _editor: None,
            item: None,
            recording: None,
            pressed: None,
            problem: None,
            brings: BTreeMap::new(),
            offers: Vec::new(),
            asked: false,
            cache: None,
            measured: false,
            sure: None,
            news,
            scroll: ScrollHandle::new(),
            sidebar: ScrollHandle::new(),
            root: cx.focus_handle(),
            _changes: changes,
        };
        page.refresh(cx);
        page
    }

    fn listen(mut incoming: UnboundedReceiver<News>, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(news) = incoming.recv().await {
                let heard = this.update_in(cx, |this, _, cx| {
                    this.hear(news);
                    while let Ok(news) = incoming.try_recv() {
                        this.hear(news);
                    }
                    this.refresh(cx);
                });
                if heard.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Place(offer) => self.offers.push(offer),
            News::Cache(size) => self.cache = Some(size),
            News::Cleared(result) => {
                self.finish(result);
                self.measure();
            }
        }
    }

    /// Something changed outside of the page.
    pub fn news(&mut self, themes: Themes, plugins: bool, cx: &mut Context<Self>) {
        self.themes = themes;
        if plugins {
            self.brings.clear();
        }
        self.refresh(cx);
    }

    pub fn zoomed(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom;
        self.refresh(cx);
        self.show_section();
    }

    // --------------------------------------------------------------- parts

    /// Another section, from the top.
    pub fn open(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_search(window, cx);
        self.section = section;
        self.leave_editor(cx);
        self.stop_recording();
        self.pressed = None;
        self.problem = None;
        self.sure = None;
        self.at = 0;
        self.refresh(cx);
        self.scroll.scroll_to_item(0);
        self.show_section();
        self.focus(window, cx);
    }

    /// Its name can be out of sight in a low window.
    fn show_section(&self) {
        let at = Section::ALL.iter().position(|one| *one == self.section);
        self.sidebar.scroll_to_item(at.unwrap_or(0));
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.clear();
        self.problem = None;
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    pub fn searches(&self) -> bool {
        !self.text.is_empty()
    }

    fn build(&mut self, section: Section) -> Vec<Part> {
        match section {
            Section::Look => self.look(),
            Section::List => self.list(),
            Section::Sources => self.sources(),
            Section::Rules => self.rules(),
            Section::Actions => self.actions(),
            Section::Previews => self.previews(),
            Section::Plugins => self.plugins(),
            Section::Keys => self.keys(),
            Section::App => self.app(),
        }
    }

    /// Read everything again. The selection stays on its row.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let selected = self.row().map(|row| (row.key.clone(), row.entry.clone()));
        self.parts = if self.searches() {
            let text = self.text.clone();
            let words = text.split_whitespace().collect::<Vec<_>>();
            let mut found = Vec::new();
            for section in Section::ALL {
                let mut rows = self.build(section);
                rows.retain(
                    |part| matches!(part, Part::Row(row) if row.fits(&words, section.title())),
                );
                if !rows.is_empty() {
                    found.push(parts::title(section.title()));
                    found.append(&mut rows);
                }
            }
            if found.is_empty() {
                found.push(Part::Note(
                    "No setting has these words. The config file may know more.".into(),
                ));
            }
            found
        } else {
            self.build(self.section)
        };
        let known = selected.and_then(|(key, entry)| self.again(&key, &entry));
        self.at = known.or_else(|| self.near(self.at)).unwrap_or(0);
        let here = self.row().map(|row| row.key.clone()).unwrap_or_default();
        if self.editor.is_some() {
            // The form stays with its entry, and in sight without it.
            let at = self.again(&self.editor_at, &self.editor_entry);
            self.editor_at = match at.map(|at| &self.parts[at]) {
                Some(Part::Row(row)) => row.key.clone(),
                _ => here.clone(),
            };
        }
        // The reason of a failure outlives its row.
        let lost = |key: &SharedString| self.find(key).is_none();
        if self.problem.as_ref().is_some_and(|(key, _)| lost(key)) {
            if let Some((key, _)) = &mut self.problem {
                *key = here;
            }
        }
        cx.notify();
    }

    fn find(&self, key: &str) -> Option<usize> {
        let is = |part: &Part| matches!(part, Part::Row(row) if row.key == key);
        self.parts.iter().position(is)
    }

    /// The row of the same entry, wherever it is by now. Else the one with the
    /// same key.
    fn again(&self, key: &str, entry: &Value) -> Option<usize> {
        let (kind, _) = key.split_once(':').unwrap_or((key, ""));
        let list = format!("{kind}s");
        let is = |part: &Part| match part {
            Part::Row(row) => {
                let known = !row.entry.is_null() && row.key.split(':').next() == Some(kind);
                known && is_same(&list, entry, &row.entry)
            }
            _ => false,
        };
        let mut all = (0..self.parts.len()).filter(|at| is(&self.parts[*at]));
        match (all.next(), all.next()) {
            (Some(only), None) => Some(only),
            _ => self.find(key),
        }
    }

    /// The next row from here, or else the one before.
    fn near(&self, at: usize) -> Option<usize> {
        let is = |at: &usize| matches!(self.parts.get(*at), Some(Part::Row(_)));
        let count = self.parts.len();
        (at..count)
            .find(is)
            .or_else(|| (0..at.min(count)).rev().find(is))
    }

    pub fn row(&self) -> Option<&Row> {
        match self.parts.get(self.at) {
            Some(Part::Row(row)) => Some(row),
            _ => None,
        }
    }

    /// Select the row with this key, if there is one.
    pub fn select(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(at) = self.find(key) {
            self.at = at;
            self.scroll.scroll_to_item(at);
            cx.notify();
        }
    }

    // ------------------------------------------------------------- changes

    /// The result of a change. A failure shows at the row that caused it.
    fn finish(&mut self, result: Result<(), Problem>) -> bool {
        let key = self.row().map(|row| row.key.clone()).unwrap_or_default();
        self.sure = None;
        self.problem = result.err().map(|problem| (key, problem));
        self.problem.is_none()
    }

    fn set(&mut self, what: &str, path: &str, value: Value, cx: &mut Context<Self>) {
        let result = self.edits.set(what, path, &value);
        self.finish(result);
        self.refresh(cx);
    }

    /// Set one value that follows from the one of this moment.
    fn adjust(
        &mut self,
        what: &str,
        path: &str,
        value: impl FnOnce(&Config) -> Result<Value, Problem>,
        cx: &mut Context<Self>,
    ) {
        let result = self.edits.adjust(what, path, value);
        self.finish(result);
        self.refresh(cx);
    }

    /// Change the config as it is at this moment. `None` when that failed.
    fn change<R>(
        &mut self,
        what: &str,
        edit: impl FnOnce(&mut Now) -> Result<R, Problem>,
        cx: &mut Context<Self>,
    ) -> Option<R> {
        let result = self.edits.change(what, edit);
        let (given, result) = match result {
            Ok(given) => (Some(given), Ok(())),
            Err(problem) => (None, Err(problem)),
        };
        self.finish(result);
        self.refresh(cx);
        given
    }

    /// Put a new entry at the end of a list. Gives its place.
    fn add(
        &mut self,
        what: &str,
        list: &str,
        entry: Value,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let add = |now: &mut Now| {
            let all = now.list(list)?;
            all.push(entry);
            Ok(all.len() - 1)
        };
        self.change(what, add, cx)
    }

    /// Take the last change back, or do it once more.
    pub fn step(&mut self, again: bool, cx: &mut Context<Self>) {
        match self.edits.step(again) {
            Ok(Some(what)) => {
                self.finish(Ok(()));
                let word = if again { "Again" } else { "Undone" };
                cx.emit(SettingsEvent::Say(format!("{word}: {what}")));
            }
            Ok(None) => cx.emit(SettingsEvent::Say("There is nothing left to undo".into())),
            Err(problem) => {
                self.finish(Err(problem));
            }
        }
        self.refresh(cx);
    }

    // --------------------------------------------------------------- files

    /// Open one of our files in the editor for texts.
    fn open_file(&self, name: &str, cx: &mut Context<Self>) {
        match open_effect(&self.host, name) {
            Some(effect) => cx.emit(SettingsEvent::Do(effect)),
            None => cx.emit(SettingsEvent::Say("There are no files here".to_string())),
        }
    }

    fn open_folder(&self, path: String, cx: &mut Context<Self>) {
        cx.emit(SettingsEvent::Do(open_folder(path)));
    }

    // -------------------------------------------------------------- editor

    /// Open a form below the selected row.
    fn edit(
        &mut self,
        edit: Edit,
        plans: Vec<Plan>,
        old: Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let about = match &edit {
            Edit::Plugin(id) => self.brought(id),
            _ => Vec::new(),
        };
        let start = Start {
            edit,
            plans,
            old,
            item: self.item.clone(),
            about,
            scroll: self.scroll.clone(),
            has_buttons: true,
        };
        let (host, edits) = (Arc::clone(&self.host), self.edits.clone());
        let editor = cx.new(|cx| Editor::new(host, edits, start, window, cx));
        self.hold(editor, window, cx);
    }

    fn hold(&mut self, editor: Entity<Editor>, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_recording();
        self.problem = None;
        self.sure = None;
        let row = self.row().map(|row| (row.key.clone(), row.entry.clone()));
        (self.editor_at, self.editor_entry) = row.unwrap_or_default();
        self._editor = Some(cx.subscribe_in(&editor, window, Self::on_editor));
        self.editor = Some(editor);
        self.scroll.scroll_to_item(self.at);
        self.focus(window, cx);
        cx.notify();
    }

    fn on_editor(
        &mut self,
        editor: &Entity<Editor>,
        event: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorEvent::Saved(_) => {
                let editor = editor.read(cx);
                let row = editor.place.map(|at| format!("{}:{at}", editor.edit.row()));
                self.leave_editor(cx);
                self.refresh(cx);
                if let Some(row) = row {
                    self.select(&row, cx);
                }
            }
            EditorEvent::Removed | EditorEvent::Closed => {
                self.leave_editor(cx);
                self.refresh(cx);
            }
            EditorEvent::Focus => {}
            EditorEvent::Do(effect) => cx.emit(SettingsEvent::Do(effect.clone())),
            EditorEvent::Say(text) => cx.emit(SettingsEvent::Say(text.clone())),
            EditorEvent::Go(id) => cx.emit(SettingsEvent::Go(id.clone())),
            EditorEvent::Sources => return self.open(Section::Sources, window, cx),
        }
        self.focus(window, cx);
    }

    fn leave_editor(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        self._editor = None;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let input = match &self.editor {
            _ if self.recording.is_some() => None,
            Some(editor) => editor.read(cx).input(),
            None => Some(self.search.clone()),
        };
        match input {
            Some(input) => input.update(cx, |input, cx| input.focus(window, cx)),
            None => window.focus(&self.root, cx),
        }
    }

    // --------------------------------------------------------------- lists

    /// Take an entry out of its list.
    fn take_out(&mut self, list: &str, was: &Value, name: &str, cx: &mut Context<Self>) {
        self.leave_editor(cx);
        let result = editor::remove(&self.edits, &format!("Remove {name}"), list, was);
        self.finish(result);
        self.refresh(cx);
    }

    /// Moves an entry up or down in its list, past the one that stands there.
    fn shift(list: &'static str, at: usize, all: &[Value]) -> Shift {
        let was = all[at].clone();
        let before = at.checked_sub(1).map(|at| all[at].clone());
        let after = all.get(at + 1).cloned();
        Rc::new(move |page, by, _, cx| {
            let Some(other) = (if by < 0 { &before } else { &after }) else {
                return;
            };
            let key = page.row().map(|row| row.key.clone()).unwrap_or_default();
            page.leave_editor(cx);
            let what = if by < 0 { "Move up" } else { "Move down" };
            let swap = |now: &mut Now| {
                let (from, to) = (now.find(list, &was)?, now.find(list, other)?);
                if from.checked_add_signed(by) != Some(to) {
                    return Err(Problem::new("The order is another one by now")
                        .because("Another program changed the config, so nothing was saved."));
                }
                now.list(list)?.swap(from, to);
                Ok(to)
            };
            if let Some(to) = page.change(what, swap, cx) {
                // The selection goes along.
                if let Some((start, _)) = key.rsplit_once(':') {
                    page.select(&format!("{start}:{to}"), cx);
                }
            }
        })
    }
}

fn open_folder(path: String) -> Effect {
    Effect::Launch {
        program: "/usr/bin/open".to_string(),
        args: vec![path],
        folder: None,
    }
}

/// What opens one of our files, such as the config.
pub fn open_effect(host: &Host, name: &str) -> Option<Effect> {
    let path = host.world().path(Place::Config, name)?;
    Some(Effect::Launch {
        program: "/usr/bin/open".to_string(),
        args: vec!["-t".to_string(), path],
        folder: None,
    })
}
