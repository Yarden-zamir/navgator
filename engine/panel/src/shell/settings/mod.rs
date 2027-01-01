//! The settings: a page beside the list, so that each change shows on the real
//! thing at once.

mod app;
mod controls;
mod draw;
mod editor;
mod keymap;
mod keys;
mod known;
mod look;
mod offers;
mod own;
mod parts;
mod plugins;
mod rules;
mod sources;
mod spot;
mod trial;

pub use editor::{Edit, Editor, EditorEvent, ShowKeys};
pub use keys::Took;
pub use known::{Known, Shared};
pub use parts::{Control, Part, Row};
pub use spot::Spot;

use crate::later::Later;
use gpui::{
    prelude::*, App, Context, Entity, EventEmitter, FocusHandle, ScrollHandle, SharedString, Window,
};
use gpui_component::input::{InputEvent, InputState};
use keymap::Recording;
use navgator_core::{
    command::{Chord, Command},
    config::{
        change::{entries, is_same, Now},
        Config,
    },
    host::Host,
    item::{Item, ItemId},
    plugin::Effect,
    problem::Problem,
};
use parts::{act, does, entry_key, Entry, Parts};
use serde_json::Value;
use std::{cell::Cell, rc::Rc, sync::Arc};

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

    fn title_and_icon(self) -> (&'static str, &'static str) {
        match self {
            Self::Look => ("Look", "\u{f1fc}"),
            Self::List => ("List", "\u{f03a}"),
            Self::Sources => ("Sources", "\u{f1c0}"),
            Self::Rules => ("Rules", "\u{f0b0}"),
            Self::Actions => ("Actions", "\u{f0e7}"),
            Self::Previews => ("Previews", "\u{f06e}"),
            Self::Plugins => ("Plugins", "\u{f1e6}"),
            Self::Keys => ("Keys", "\u{f11c}"),
            Self::App => ("App", "\u{f2d0}"),
        }
    }

    pub fn title(self) -> &'static str {
        self.title_and_icon().0
    }

    pub fn icon(self) -> &'static str {
        self.title_and_icon().1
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

/// More rows than anybody reads through, and than one frame draws.
const MOST_FOUND: usize = 80;

pub struct Page {
    host: Arc<Host>,
    /// The zoom of the app, which comes on top of the text size.
    zoom: f32,
    pub section: Section,
    pub search: Entity<InputState>,
    text: String,
    /// Show each row that the search finds, however many.
    finds_all: bool,
    pub parts: Vec<Part>,
    /// The rows that a fold holds back, each with its heading.
    hidden: Vec<(SharedString, SharedString)>,
    /// The config that the parts show.
    shown: Arc<Config>,
    /// The part with the selected row.
    pub at: usize,
    pub editor: Option<Entity<Editor>>,
    /// The row that the editor hangs below, with the entry as it was then.
    edited: Row,
    /// What the user can try an action on.
    pub item: Option<Arc<Item>>,
    pub recording: Option<Recording>,
    /// The button of the selected row that Enter presses, once the user went
    /// there. By its name, as news can bring others.
    pub picked: Option<SharedString>,
    /// Show only what this key does.
    pressed: Option<Chord>,
    /// The row whose form led to the keys. Back goes there.
    pub(super) came_from: Option<SharedString>,
    /// What went wrong, and at which row.
    pub problem: Option<(SharedString, Problem)>,
    known: Shared,
    asked: known::Asked,
    /// `None` until the plugins were asked.
    offers: Option<Vec<sources::Offer>>,
    /// How much the cache holds, once somebody asked.
    cache: Option<SharedString>,
    /// The keyboard layouts of this Mac, by id and name, once somebody looked.
    layouts: Option<Vec<(String, String)>>,
    /// The user pressed once on something that cannot be undone.
    sure: bool,
    later: Later<Self>,
    /// The row under the mouse.
    pub over: Option<usize>,
    /// The form that just opened may be out of sight.
    bring: Rc<Cell<bool>>,
    scroll: ScrollHandle,
    pub sidebar: ScrollHandle,
    /// Has the keyboard while no text field needs it.
    root: FocusHandle,
}

impl EventEmitter<SettingsEvent> for Page {}

impl Page {
    pub fn new(
        host: Arc<Host>,
        known: Shared,
        zoom: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search the settings"));
        cx.subscribe(&search, |this, input, event, cx| match event {
            InputEvent::Change => {
                let text = input.read(cx).value().trim().to_lowercase();
                if text != this.text {
                    this.came_from = None;
                    this.text = text;
                    this.start_over(cx);
                }
            }
            // A click into the search leaves a form as it is, but the keys go
            // to the search now.
            InputEvent::Focus => cx.notify(),
            _ => {}
        })
        .detach();
        let mut page = Self {
            host,
            zoom,
            section: Section::Look,
            search,
            text: String::new(),
            finds_all: false,
            parts: Vec::new(),
            hidden: Vec::new(),
            shown: Arc::default(),
            at: 0,
            editor: None,
            edited: Row::default(),
            item: None,
            recording: None,
            picked: None,
            pressed: None,
            came_from: None,
            problem: None,
            known,
            asked: known::Asked::default(),
            offers: None,
            cache: None,
            layouts: None,
            sure: false,
            later: Later::new(cx),
            over: None,
            bring: Rc::default(),
            scroll: ScrollHandle::new(),
            sidebar: ScrollHandle::new(),
            root: cx.focus_handle(),
        };
        page.refresh(cx);
        page
    }

    /// Something changed outside of the page.
    pub fn news(&mut self, plugins: bool, window: &mut Window, cx: &mut Context<Self>) {
        if plugins {
            self.asked.plugins_changed();
        }
        if let Some(editor) = self.editor.clone() {
            editor.update(cx, |editor, cx| editor.follow(window, cx));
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
        self.section = section;
        self.came_from = None;
        self.stop_recording(cx);
        self.clear_search(window, cx);
        self.start_over(cx);
        self.show_section();
    }

    /// Its name can be out of sight in a low window.
    fn show_section(&self) {
        self.sidebar.scroll_to_item(self.section as usize);
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.clear();
        self.search.update(cx, |input, cx| input.set_value("", window, cx));
    }

    /// Other rows, without what the user began in the old ones.
    fn start_over(&mut self, cx: &mut Context<Self>) {
        self.leave_editor(cx);
        self.pressed = None;
        self.problem = None;
        self.sure = false;
        self.finds_all = false;
        self.picked = None;
        self.at = 0;
        self.refresh(cx);
        self.scroll.scroll_to_item(0);
    }

    pub fn searches(&self) -> bool {
        !self.text.is_empty()
    }

    fn build(&mut self, section: Section) -> Parts {
        // Who looks for something wants to see it, not where it is folded away.
        let flat = self.searches() || self.pressed.is_some();
        let mut parts = Parts::new(self.known.borrow().folds.clone(), flat);
        match section {
            Section::Look => self.look(&mut parts),
            Section::List => self.list(&mut parts),
            Section::Sources => self.sources(&mut parts),
            Section::Rules => self.rules(&mut parts),
            Section::Actions => self.actions(&mut parts),
            Section::Previews => self.previews(&mut parts),
            Section::Plugins => self.plugins(&mut parts),
            Section::Keys => self.keys(&mut parts),
            Section::App => self.app(&mut parts),
        }
        parts
    }

    /// The rows of every section that have all words of the search, those of the
    /// open section first.
    fn found(&mut self) -> Parts {
        let text = self.text.clone();
        let words = text.split_whitespace().collect::<Vec<_>>();
        let mut found = Parts::default();
        let here = self.section;
        let others = Section::ALL.into_iter().filter(|section| *section != here);
        for section in std::iter::once(here).chain(others) {
            let mut rows = self.build(section).all;
            rows.retain(|part| part.row().is_some_and(|row| row.fits(&words, section.title())));
            if !rows.is_empty() {
                found.title(section.title(), "");
                found.all.append(&mut rows);
            }
        }
        let more = found.all.len().saturating_sub(MOST_FOUND);
        if more > 0 && !self.finds_all {
            found.all.truncate(MOST_FOUND);
            // A title without rows says nothing.
            while found.all.last().is_some_and(|part| part.row().is_none()) {
                found.all.pop();
            }
            let all = act(|page, cx| {
                page.finds_all = true;
                // The first of them takes this place.
                page.refresh(cx);
            });
            found.row(Row::new("found.more", format!("{more} more")).button("Show all", all));
        }
        if found.all.is_empty() {
            found.note("No setting has these words. The config file may know more.");
            let clear = Rc::new(|page: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                page.clear_search(window, cx);
                page.start_over(cx);
            });
            found.row(Row::new("found.clear", "All settings").button("Clear the search", clear));
            let file = does(Command::OpenConfig);
            found.row(Row::new("found.file", "Config file").button("Open it", file));
        }
        found
    }

    /// Read everything again. The selection stays on its row, and so does the
    /// form.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let selected = self.row().cloned();
        self.shown = self.host.config();
        let parts = if self.searches() { self.found() } else { self.build(self.section) };
        (self.parts, self.hidden) = (parts.all, parts.hidden);
        let known = selected.and_then(|row| self.again(&row));
        let near = || self.next(self.at, 1).or_else(|| self.next(self.at, -1));
        self.at = known.or_else(near).unwrap_or(0);
        let here = self.key();
        // The form and the reason of a failure outlive their row.
        let edited = self.again(&self.edited).and_then(|at| self.parts[at].row());
        self.edited.key = edited.map_or_else(|| here.clone(), |row| row.key.clone());
        let lost = self.problem.as_ref().is_some_and(|(key, _)| self.find(key).is_none());
        if let Some((key, _)) = self.problem.as_mut().filter(|_| lost) {
            *key = here;
        }
        cx.notify();
    }

    fn find(&self, key: &str) -> Option<usize> {
        self.parts.iter().position(|part| part.row().is_some_and(|row| row.key == key))
    }

    /// The row of the same entry, wherever it is by now. Else the one with the
    /// same key.
    fn again(&self, row: &Row) -> Option<usize> {
        let same = |at: &usize| match (&row.entry, self.parts[*at].row().map(|row| &row.entry)) {
            (Some(was), Some(Some(now))) => {
                was.list == now.list && is_same(was.list, &was.was, &now.was)
            }
            _ => false,
        };
        let mut all = (0..self.parts.len()).filter(same);
        match (all.next(), all.next()) {
            (Some(only), None) => Some(only),
            _ => self.find(&row.key),
        }
    }

    /// The first row from here on, or with `by` below zero the last one before.
    fn next(&self, from: usize, by: isize) -> Option<usize> {
        let count = self.parts.len();
        let is_row = |at: &usize| self.parts[*at].row().is_some();
        match by < 0 {
            true => (0..from.min(count)).rev().find(is_row),
            false => (from..count).find(is_row),
        }
    }

    pub fn row(&self) -> Option<&Row> {
        self.parts.get(self.at)?.row()
    }

    fn key(&self) -> SharedString {
        self.row().map(|row| row.key.clone()).unwrap_or_default()
    }

    /// Select the row with this key, if there is one. Its fold opens for it.
    fn select(&mut self, key: &str, cx: &mut Context<Self>) {
        let heading = self.hidden.iter().find(|(row, _)| row == key);
        if let Some((_, heading)) = heading.cloned() {
            self.known.borrow_mut().folds.insert(heading, true);
            self.refresh(cx);
        }
        if let Some(at) = self.find(key) {
            self.picked = None;
            self.at = at;
            self.scroll.scroll_to_item(at);
            cx.notify();
        }
    }

    // --------------------------------------------------------------- folds

    /// Fold or unfold what is below this heading.
    fn fold(&mut self, heading: &SharedString, open: bool, cx: &mut Context<Self>) {
        self.known.borrow_mut().folds.insert(heading.clone(), open);
        self.refresh(cx);
        self.scroll.scroll_to_item(self.at);
    }

    /// The same for the whole section. The selection goes to what still shows it.
    fn fold_all(&mut self, open: bool, cx: &mut Context<Self>) {
        let heading = self.row().and_then(|row| row.within.clone());
        let rows = self.parts.iter().filter_map(Part::row);
        let headings = rows.filter(|row| matches!(row.control, Control::Fold { .. }));
        let headings = headings.map(|row| (row.key.clone(), open)).collect::<Vec<_>>();
        self.known.borrow_mut().folds.extend(headings);
        if let Some(heading) = heading.filter(|_| !open) {
            self.select(&heading, cx);
        }
        self.refresh(cx);
        self.scroll.scroll_to_item(self.at);
    }

    // ------------------------------------------------------------- changes

    /// What came of a change. A failure shows at the row that caused it.
    fn did<R>(&mut self, result: Result<R, Problem>, cx: &mut Context<Self>) -> Option<R> {
        self.sure = false;
        self.problem = None;
        let given = result.map_err(|problem| self.problem = Some((self.key(), problem))).ok();
        self.refresh(cx);
        given
    }

    fn set(&mut self, what: &str, path: &str, value: Value, cx: &mut Context<Self>) {
        let result = self.host.set(what, path, &value);
        self.did(result, cx);
    }

    /// Put a new entry at the end of a list. Gives its place.
    fn add(
        &mut self,
        what: &str,
        list: &str,
        entry: &Value,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let result = self.host.change(what, |now| {
            let all = now.list(list)?;
            all.push(entry.clone());
            Ok(all.len() - 1)
        });
        self.did(result, cx)
    }

    /// Change an entry in its list, and select it where it is then.
    fn change_entry(
        &mut self,
        what: &str,
        list: &str,
        change: impl FnOnce(&mut Now) -> Result<usize, Problem>,
        cx: &mut Context<Self>,
    ) {
        let result = self.host.change(what, change);
        if let Some(at) = self.did(result, cx) {
            self.select(&entry_key(list, at), cx);
        }
    }

    /// Move the selected entry up or down in its list, past the one that stands
    /// there.
    fn shift(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(Entry { list, at, was }) = self.row().and_then(|row| row.entry.clone()) else {
            return;
        };
        // The neighbor that the user sees, which can be gone by now.
        let all = entries(&self.shown, list);
        let Some(other) = at.checked_add_signed(by).and_then(|at| all.get(at)) else {
            return;
        };
        let swap = |now: &mut Now| {
            let (from, to) = (now.find(list, &was)?, now.find(list, other)?);
            if from.checked_add_signed(by) != Some(to) {
                return Err(Problem::new("The order is another one by now")
                    .because("Another program changed the config, so nothing was saved."));
            }
            now.list(list)?.swap(from, to);
            Ok(to)
        };
        let what = if by < 0 { "Move up" } else { "Move down" };
        self.change_entry(what, list, swap, cx);
    }

    /// Take the last change back, or do it once more.
    pub fn step(&mut self, again: bool, cx: &mut Context<Self>) {
        let result = self.host.undo(again);
        let text = match self.did(result, cx) {
            Some(Some(what)) => format!("{}: {what}", if again { "Again" } else { "Undone" }),
            Some(None) => "There is nothing left to undo".to_string(),
            None => return,
        };
        cx.emit(SettingsEvent::Say(text));
    }

    /// Open one of our files in the editor for texts.
    fn open_file(&self, name: &str, cx: &mut Context<Self>) {
        self.open_spot(&Spot::File(name.to_string()), cx);
    }

    fn open_spot(&self, spot: &Spot, cx: &mut Context<Self>) {
        spot.open(&self.host).into_iter().for_each(|event| cx.emit(event));
    }

    /// Open what the selected row or the open form is about in its file.
    pub fn open_in_file(&mut self, cx: &mut Context<Self>) {
        match self.spot(cx) {
            Some(spot) => self.open_spot(&spot, cx),
            None => cx.emit(SettingsEvent::Say("This is in no file".to_string())),
        }
    }

    /// Where the selected row or the open form stands.
    pub(super) fn spot(&self, cx: &App) -> Option<Spot> {
        let row = self.row()?;
        match self.editor.as_ref().map(|editor| &editor.read(cx).edit) {
            Some(Edit::New(..) | Edit::NewPlugin | Edit::Lookup) => None,
            Some(Edit::Plugin(id)) => Some(Spot::config(["plugins", id])),
            _ => self.spot_of(row),
        }
    }

    pub fn spot_of(&self, row: &Row) -> Option<Spot> {
        Spot::of(row, &self.host)
    }

    // -------------------------------------------------------------- editor

    /// Open a form below the selected row.
    fn edit(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_recording(cx);
        self.picked = None;
        self.problem = None;
        self.sure = false;
        self.edited = self.row().cloned().unwrap_or_default();
        let about = self.brought(&edit);
        let host = Arc::clone(&self.host);
        let (item, scroll) = (self.item.clone(), self.scroll.clone());
        let known = Shared::clone(&self.known);
        self.leave_editor(cx);
        let editor = cx.new(|cx| Editor::new(host, known, edit, item, scroll, window, cx));
        let keys = match &editor.read(cx).edit {
            Edit::Plugin(id) => self.keys_of_plugins().remove(id).unwrap_or_default(),
            _ => Vec::new(),
        };
        editor.update(cx, |editor, cx| {
            (editor.about, editor.keys) = (about, keys);
            editor.add_keys(window, cx);
        });
        cx.subscribe_in(&editor, window, Self::on_editor).detach();
        // The line below the rows says how the field with the keyboard works.
        editor.update(cx, |editor, _| editor.fields.brief = true);
        cx.observe(&editor, |_, _, cx| cx.notify()).detach();
        self.editor = Some(editor);
        self.bring.set(true);
        cx.notify();
    }

    /// Another row, another section or a key to record takes its place.
    pub(super) fn leave_editor(&mut self, cx: &mut Context<Self>) {
        if self.keep_editor(cx) {
            cx.emit(SettingsEvent::Say(editor::WAITS.to_string()));
        }
        self.editor = None;
    }

    /// Nobody may come back to the open form. `true` when something of it is not
    /// saved.
    pub fn keep_editor(&mut self, cx: &mut Context<Self>) -> bool {
        let editor = self.editor.as_ref();
        editor.is_some_and(|editor| editor.update(cx, |editor, cx| editor.leave(cx)))
    }

    fn on_editor(
        &mut self,
        editor: &Entity<Editor>,
        event: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorEvent::Saved(_) | EditorEvent::Removed | EditorEvent::Closed => {
                self.editor = None;
                self.refresh(cx);
                if let Some(row) = &editor.read(cx).saved {
                    self.select(&row.clone(), cx);
                }
            }
            EditorEvent::Focus => {}
            EditorEvent::Tell(event) => cx.emit(event.clone()),
            EditorEvent::Sources => self.open(Section::Sources, window, cx),
            EditorEvent::InFile => self.open_in_file(cx),
            EditorEvent::Keys(show) => self.show_keys(show, window, cx),
        }
        self.focus(window, cx);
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
}

fn open_folder(path: String) -> Effect {
    Effect::launch("/usr/bin/open", [path])
}
