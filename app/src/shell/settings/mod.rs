//! The settings: a page beside the list, so that each change shows on the real
//! thing at once.

mod app;
mod controls;
mod draw;
mod editor;
mod fields;
mod form;
mod keymap;
mod keys;
mod look;
mod own;
mod parts;
mod plugins;
mod rules;
mod sources;
mod trial;
mod words;

pub use editor::Editor;
pub use keys::Took;
pub use parts::{Control, Part, Row};

use super::config::Edits;
use gpui::{
    prelude::*, Context, Entity, EventEmitter, FocusHandle, ScrollHandle, SharedString,
    Subscription, Task, Window,
};
use gpui_component::input::{InputEvent, InputState};
use keymap::Recording;
use navgator_core::{
    command::Chord,
    config::FILE,
    host::{Brings, Host},
    plugin::Effect,
    problem::Problem,
    theme::Theme,
    world::Place,
};
use std::{cell::Cell, collections::BTreeMap, rc::Rc, sync::Arc};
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
}

/// What happened outside the main thread.
enum News {
    Trial(u64, trial::Answer),
    Suggested(u64, Vec<navgator_core::plugin::Suggestion>),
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
    pub editor: Option<Editor>,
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
    turn: u64,
    scroll: ScrollHandle,
    /// Has the keyboard while no text field needs it.
    root: FocusHandle,
    /// The keys went to another field, which may be out of sight.
    follow: Rc<Cell<bool>>,
    _wait: Option<Task<()>>,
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
                    this.editor = None;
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
            turn: 0,
            scroll: ScrollHandle::new(),
            root: cx.focus_handle(),
            follow: Rc::default(),
            _wait: None,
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
            News::Trial(turn, answer) => {
                if let Some(trial) = self.trial_mut().filter(|trial| trial.turn == turn) {
                    trial.hear(answer);
                }
            }
            News::Suggested(turn, all) => self.suggested(turn, all),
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
    }

    fn next_turn(&mut self) -> u64 {
        self.turn += 1;
        self.turn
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
        self.focus(window, cx);
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.clear();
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
        let selected = self.row().map(|row| row.key.clone());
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
        let known = selected.and_then(|key| self.find(&key));
        self.at = known.or_else(|| self.near(self.at)).unwrap_or(0);
        cx.notify();
    }

    fn find(&self, key: &str) -> Option<usize> {
        let is = |part: &Part| matches!(part, Part::Row(row) if row.key == key);
        self.parts.iter().position(is)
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

    fn set(&mut self, what: &str, path: &str, value: serde_json::Value, cx: &mut Context<Self>) {
        let result = self.edits.set(what, path, &value);
        self.finish(result);
        self.refresh(cx);
    }

    fn edit_list(
        &mut self,
        what: &str,
        key: &str,
        edit: impl FnOnce(&mut Vec<serde_json::Value>),
        cx: &mut Context<Self>,
    ) -> bool {
        let result = self.edits.list(what, key, edit);
        let good = self.finish(result);
        self.refresh(cx);
        good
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
        cx.emit(SettingsEvent::Do(Effect::Launch {
            program: "/usr/bin/open".to_string(),
            args: vec![path],
            folder: None,
        }));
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

/// Make the config file when there is none yet, with a word on what it is for.
pub fn ensure_config(host: &Arc<Host>) -> Result<(), Problem> {
    if host.world().read(Place::Config, FILE)?.is_some() {
        return Ok(());
    }
    host.write_config(
        "# The config of navgator. What you leave out has its default, and what you\n# save here shows at once. `navgator config schema` lists every setting.\n",
    )
}
