//! The left pane: the search box and the tree of items below it.

// spec: docs/specs/list.md

mod draw;
pub mod edit;

pub use edit::{EditKind, InlineEdit};

use crate::{
    choice::{self, Choice},
    components::Eyes,
    context::Spot,
    search::{Changed, ChipMenu, Search},
    ui::Ui,
};
use gpui::{
    prelude::*, Context, Entity, EventEmitter, Pixels, Point, ScrollHandle, ScrollStrategy,
    Subscription, UniformListScrollHandle, Window,
};
use navgator_core::{
    catalog::{Catalog, Entry},
    command::Command,
    host::Host,
    item::{flag, kind, Item, ItemId},
    list::{Ask, ItemRow, Row, View},
    plugin::{Action, Kind},
    theme::Theme,
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

/// What one line of the list shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Line {
    /// By its place in the rows of `view`.
    Row(usize),
    /// A command, by its place in `choices`.
    Choice(usize),
    /// "+ Add a source", below everything.
    Add,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ListEvent {
    /// Another item is selected, or the same one has news.
    Selected,
    /// The search text changed.
    Searched,
    /// Do what Enter does.
    Open,
    /// Show the actions.
    Actions,
    /// The right button was pressed on this.
    Menu(Spot, Point<Pixels>),
    /// The user clicked in here.
    Focus,
    /// The user clicked on a part of a line.
    Part(ItemId),
}

pub struct ListPane {
    host: Arc<Host>,
    pub search: Entity<Search>,
    pub eyes: Entity<Eyes>,
    pub ask: Ask,
    /// The items that the user stepped into, the last one last, each with what
    /// was typed before.
    inside: Vec<(ItemId, String)>,
    /// What each kind of item here is called.
    pub kinds: HashMap<String, Kind>,
    /// What the user folded while there was no search.
    resting: HashMap<ItemId, bool>,
    pub catalog: Arc<Catalog>,
    pub view: View,
    pub lines: Vec<Line>,
    pub at: usize,
    /// The row under the pointer. Only this one has buttons.
    pub hovered: Option<usize>,
    selected: Option<ItemId>,
    /// All selected items, when they are more than one.
    chosen: BTreeSet<ItemId>,
    /// What the first click of a double click was on.
    clicked: Option<ItemId>,
    /// Where the selection of several began.
    anchor: Option<ItemId>,
    /// Select this item as soon as it is there.
    wanted: Option<ItemId>,
    /// What `>` finds, for the item that was selected before.
    pub choices: Vec<Choice>,
    pub actions: Vec<Action>,
    /// What `actions` are for.
    pub acting: Option<Arc<Item>>,
    /// The user moved the selection since the list started over.
    touched: bool,
    /// Grows with each thing that the user types, selects or folds.
    pub deeds: u64,
    pub themes: Vec<Theme>,
    pub scroll: UniformListScrollHandle,
    pub focused: bool,
    pub busy: bool,
    /// The sources look for more than their lists hold.
    pub beyond: bool,
    /// The width of the pane in rems.
    pub width: f32,
    pub edit: Option<InlineEdit>,
    pub edit_scroll: ScrollHandle,
    _changes: Subscription,
}

impl EventEmitter<ListEvent> for ListPane {}

impl ListPane {
    pub fn new(host: Arc<Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| Search::new(window, cx));
        cx.subscribe(&search, |_, _, ChipMenu(term, place): &ChipMenu, cx| {
            cx.emit(ListEvent::Focus);
            cx.emit(ListEvent::Menu(Spot::Chip(term.clone()), *place));
        })
        .detach();
        let changes = cx.subscribe(&search, |this, _, _: &Changed, cx| {
            this.deeds += 1;
            this.searched(cx);
        });
        Self {
            host,
            search,
            eyes: cx.new(Eyes::new),
            ask: Ask::default(),
            inside: Vec::new(),
            kinds: HashMap::new(),
            resting: HashMap::new(),
            catalog: Arc::default(),
            view: View::default(),
            lines: Vec::new(),
            at: 0,
            selected: None,
            chosen: BTreeSet::new(),
            anchor: None,
            clicked: None,
            wanted: None,
            choices: Vec::new(),
            actions: Vec::new(),
            acting: None,
            hovered: None,
            touched: false,
            deeds: 0,
            themes: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            focused: true,
            busy: false,
            beyond: false,
            width: 40.,
            edit: None,
            edit_scroll: ScrollHandle::new(),
            _changes: changes,
        }
    }

    // --------------------------------------------------------------- lines

    /// Search for this text now. What the caller does next, such as selecting an
    /// item, stays.
    pub fn set_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| search.set_text(text, window, cx));
        self.searched(cx);
    }

    fn searched(&mut self, cx: &mut Context<Self>) {
        let search = self.search.read(cx);
        let commands = search.command().is_some();
        let text = if commands { String::new() } else { search.asked() };
        if text != self.ask.text {
            // Folds during a search belong to that search.
            if self.ask.text.is_empty() {
                self.resting = std::mem::take(&mut self.ask.open);
            } else {
                self.ask.open.clear();
            }
            self.ask.all.clear();
            self.ask.text = text;
            if self.ask.text.is_empty() {
                self.ask.open = std::mem::take(&mut self.resting);
            }
            // The best hit is what the user wants, not what was selected.
            if !commands {
                self.selected = None;
                self.at = 0;
            }
        }
        if commands {
            self.at = 0;
        }
        self.wanted = None;
        self.chosen.clear();
        // This comes after a reset too, which empties the search.
        self.touched = !self.search.read(cx).is_empty();
        self.rebuild(cx);
        crate::platform::typed();
        cx.emit(ListEvent::Searched);
    }

    /// While `>` searches commands, there can be others now. What the user is on
    /// stays selected.
    pub fn find_again(&mut self, cx: &mut Context<Self>) {
        let Some(had) = self.choice().map(Choice::id) else {
            return;
        };
        self.rebuild(cx);
        let same = |line: &Line| matches!(line, Line::Choice(at) if self.choices[*at].id() == had);
        if let Some(at) = self.lines.iter().position(same) {
            self.at = at;
            self.show_row(ScrollStrategy::Center);
        }
    }

    /// Go on with the text of the search.
    pub fn type_on(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.search.read(cx).input.clone();
        input.update(cx, |input, cx| input.insert(text, window, cx));
    }

    /// Read the catalog and the config again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.catalog, self.host.catalog());
        self.ask.now = self.host.world().now();
        let catalog = Arc::clone(&self.catalog);
        self.search.update(cx, |search, _| search.set_catalog(&catalog));
        // To give back thousands of items takes as long as a letter.
        cx.background_executor().spawn(async move { drop(old) }).detach();
        for entry in &self.catalog.entries {
            let kind = &entry.item.kind;
            if !self.kinds.contains_key(kind) {
                self.kinds.insert(kind.clone(), self.host.kind(kind));
            }
        }
        // What it was inside of can be gone.
        let known = |(id, _): &(ItemId, String)| self.catalog.at(id).is_some();
        if !self.inside.iter().all(known) {
            self.inside.clear();
            self.ask.inside = None;
        }
        self.busy = self.catalog.sources.iter().any(|source| source.loading);
        self.beyond = self.host.searching();
        if self.choice().is_some() {
            return self.find_again(cx);
        }
        self.rebuild(cx);
    }

    pub fn rebuild(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.search.read(cx).command() {
            let (config, item) = (self.host.config(), self.acting.clone());
            self.choices =
                choice::commands(&config, &self.themes, &self.actions, item, Ui::get(cx));
            self.lines = choice::find(&self.choices, text).into_iter().map(Line::Choice).collect();
            self.at = self.at.min(self.lines.len().saturating_sub(1));
            self.show_row(ScrollStrategy::Center);
            return cx.notify();
        }
        if let Some(id) = self.wanted.clone() {
            if self.catalog.at(&id).is_some() {
                self.reveal(&id);
                self.selected = Some(id);
            }
        }
        self.view = View::of(&self.catalog, &self.ask);
        self.lines = (0..self.view.rows.len()).map(Line::Row).collect();
        let whole = self.ask.text.is_empty() && self.ask.inside.is_none();
        if whole && !self.catalog.entries.is_empty() {
            self.lines.push(Line::Add);
        }
        let known = self.selected.as_ref().and_then(|id| self.place(id));
        // An item without a row, such as a hidden one, stays wanted: then it is
        // the selected one, and no row is.
        if known.is_some() && self.wanted == self.selected {
            self.wanted = None;
        }
        // Without its item, the selection stays at its place.
        let before = self.at;
        let from = self.at.min(self.lines.len().saturating_sub(1));
        self.at = known.unwrap_or_else(|| {
            (from..self.lines.len()).chain((0..from).rev()).find(|&at| self.rests(at)).unwrap_or(0)
        });
        self.settled(self.at != before || self.at == 0, cx);
    }

    fn item_of(&self, entry: usize) -> &Item {
        &self.catalog.entries[entry].item
    }

    /// The line of an item.
    fn place(&self, id: &ItemId) -> Option<usize> {
        (0..self.lines.len()).find(|&at| self.item_at(at).is_some_and(|item| item.id == *id))
    }

    fn show_row(&self, how: ScrollStrategy) {
        self.scroll.scroll_to_item(self.at, how);
    }

    /// Others are selected, or the same with news.
    fn changed(&self, cx: &mut Context<Self>) {
        cx.emit(ListEvent::Selected);
        cx.notify();
    }

    /// Open everything above an item, so that its row exists.
    fn reveal(&mut self, id: &ItemId) {
        let mut at = self.catalog.at(id).and_then(|at| self.catalog.entries[at].parent);
        while let Some(parent) = at {
            let entry = &self.catalog.entries[parent];
            self.ask.open.insert(entry.item.id.clone(), true);
            at = entry.parent;
        }
    }

    fn settled(&mut self, scroll: bool, cx: &mut Context<Self>) {
        // A command is no item. It is for the one from before.
        if self.choice().is_none() {
            self.selected = self.wanted.clone().or_else(|| self.id_at(self.at));
        }
        if scroll {
            self.show_row(ScrollStrategy::Center);
        }
        self.changed(cx);
    }

    /// The selection can rest here.
    fn rests(&self, at: usize) -> bool {
        at < self.lines.len() && !matches!(self.row(at), Some(Row::Title(_)))
    }

    /// `by` lines on, without the titles. It stops at the ends, so that a held
    /// key does not start over.
    fn step(&self, by: isize) -> usize {
        let lines = self.lines.len();
        let ahead: Box<dyn Iterator<Item = usize>> = match by > 0 {
            true => Box::new(self.at + 1..lines),
            false => Box::new((0..self.at.min(lines)).rev()),
        };
        ahead.filter(|&at| self.rests(at)).take(by.unsigned_abs()).last().unwrap_or(self.at)
    }

    /// The next one of the same level. Behind the last one, go on with the
    /// level above, so that the key never gets stuck.
    fn sibling(&self, ahead: bool) -> usize {
        let mut from = Some(self.at);
        while let Some(at) = from {
            let next = if ahead { self.view.next_sibling(at) } else { self.view.prev_sibling(at) };
            let above = self.view.parent_row(at);
            match (next, above) {
                (Some(next), _) => return next,
                // Up from the first child is its parent.
                (None, Some(above)) if !ahead => return above,
                (None, above) => from = above,
            }
        }
        self.at
    }

    // ----------------------------------------------------------- selection

    pub fn row(&self, at: usize) -> Option<&Row> {
        match self.lines.get(at)? {
            Line::Row(at) => self.view.rows.get(*at),
            _ => None,
        }
    }

    pub fn row_at(&self, at: usize) -> Option<&ItemRow> {
        match self.row(at) {
            Some(Row::Item(row)) => Some(row),
            _ => None,
        }
    }

    /// An item that has no row (yet). When the catalog knows it, it is the
    /// selected one. One that a source has yet to bring takes the selection when
    /// it comes. Until then nothing is selected: Enter must not open another one.
    pub fn waiting(&self) -> Option<&ItemId> {
        self.wanted.as_ref()
    }

    pub fn entry(&self) -> Option<&Entry> {
        if let Some(id) = &self.wanted {
            return self.catalog.get(id);
        }
        self.row_at(self.at)
            .and_then(|row| self.catalog.entries.get(row.entry))
            // While `>` searches commands, they are about the item from before.
            .or_else(|| {
                let commands = matches!(self.lines.get(self.at), Some(Line::Choice(_)));
                self.catalog.get(self.selected.as_ref().filter(|_| commands)?)
            })
    }

    /// The selected item.
    pub fn item(&self) -> Option<&Item> {
        self.entry().map(|entry| &entry.item)
    }

    /// What Enter opens. A folded repo stands for the worktree that its row
    /// names; unfold it to open the repo itself.
    pub fn target(&self) -> Option<&Item> {
        let row = self.row_at(self.at).filter(|_| self.wanted.is_none());
        let shown = row.and_then(|row| self.stands_for(row));
        shown.map(|at| self.item_of(at)).or_else(|| self.item())
    }

    /// The child that a folded row speaks for: the one that made it recent,
    /// or the last one of what has nothing of its own.
    pub fn stands_for(&self, row: &ItemRow) -> Option<usize> {
        let entry = &self.catalog.entries[row.entry];
        // A search unfolds by itself. That must not change what Enter opens.
        let by_hand = self.ask.open.get(&entry.item.id) == Some(&true);
        if row.open.is_none() || by_hand || kind::only_holds(&entry.item.kind) {
            return None;
        }
        let is_copy = |at: &usize| self.is_copy(*at);
        row.because.filter(is_copy).or_else(|| {
            let shows =
                |at: &usize| entry.hidden.is_some() || self.catalog.entries[*at].hidden.is_none();
            let copies = entry.children.iter().copied().filter(is_copy).filter(shows);
            let last = copies.max_by_key(|at| self.item_of(*at).recent());
            last.filter(|_| entry.item.is(flag::HOLLOW))
        })
    }

    pub fn choice(&self) -> Option<&Choice> {
        match self.lines.get(self.at)? {
            Line::Choice(index) => self.choices.get(*index),
            _ => None,
        }
    }

    /// The row that adds a source.
    pub fn is_button(&self) -> bool {
        self.lines.get(self.at) == Some(&Line::Add)
    }

    /// The user goes to this line, and only this one is selected.
    pub fn select(&mut self, at: usize, cx: &mut Context<Self>) {
        self.choose_one(cx);
        self.go_to(at, cx);
    }

    /// Select one item again. `false` when no more were.
    pub fn choose_one(&mut self, cx: &mut Context<Self>) -> bool {
        self.anchor = None;
        let many = !std::mem::take(&mut self.chosen).is_empty();
        if many {
            self.changed(cx);
        }
        many
    }

    fn item_at(&self, at: usize) -> Option<&Item> {
        self.row_at(at).map(|row| self.item_of(row.entry))
    }

    pub fn id_at(&self, at: usize) -> Option<ItemId> {
        self.item_at(at).map(|item| item.id.clone())
    }

    /// The item of a row that can be one of several. A group is not: what is
    /// done with it would be for all that it holds.
    fn single_at(&self, at: usize) -> Option<ItemId> {
        let item = self.item_at(at).filter(|item| !kind::only_holds(&item.kind));
        item.map(|item| item.id.clone())
    }

    /// Everything from where the selection began to this line.
    pub fn select_to(&mut self, at: usize, cx: &mut Context<Self>) {
        // Below the last item is only a button.
        if self.row_at(at).is_none() {
            return;
        }
        // While the selected item has no row, the range begins right here.
        let start = if self.wanted.is_some() { at } else { self.at };
        let anchor = self.anchor.clone().or_else(|| self.id_at(start));
        let from = anchor.as_ref().and_then(|id| self.place(id)).unwrap_or(start);
        self.anchor = anchor;
        self.go_to(at, cx);
        let (first, last) = (from.min(self.at), from.max(self.at));
        self.chosen = (first..=last).filter_map(|at| self.single_at(at)).collect();
        self.changed(cx);
    }

    /// Take this line into the selection, or out of it.
    pub fn select_too(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(id) = self.single_at(at) else { return };
        if self.chosen.is_empty() && self.wanted.is_none() {
            self.chosen.extend(self.single_at(self.at));
        }
        if !self.chosen.remove(&id) {
            self.chosen.insert(id.clone());
            self.go_to(at, cx);
        } else {
            // The cursor never rests on one that is out.
            let near = (0..self.lines.len()).filter(|&row| self.is_chosen(row));
            if let Some(near) = near.min_by_key(|row| row.abs_diff(at)) {
                self.go_to(near, cx);
            }
            if self.chosen.len() == 1 {
                self.chosen.clear();
                self.anchor = None;
                return self.changed(cx);
            }
        }
        self.anchor = Some(id);
        self.changed(cx);
    }

    pub fn is_chosen(&self, at: usize) -> bool {
        !self.chosen.is_empty() && self.id_at(at).is_some_and(|id| self.chosen.contains(&id))
    }

    /// The rows of the selected items, from the top, when there are several.
    fn chosen_rows(&self) -> Vec<&ItemRow> {
        if self.chosen.len() < 2 {
            return Vec::new();
        }
        let rows = (0..self.lines.len()).filter(|&at| self.is_chosen(at));
        rows.filter_map(|at| self.row_at(at)).collect()
    }

    pub fn chosen_ids(&self) -> Vec<ItemId> {
        let rows = self.chosen_rows().into_iter();
        rows.map(|row| self.item_of(row.entry).id.clone()).collect()
    }

    /// What an action for all selected items is for.
    pub fn targets(&self) -> Vec<Item> {
        let rows = self.chosen_rows().into_iter();
        let mut seen = BTreeSet::new();
        // A repo can stand for a worktree that is selected itself.
        let all = rows
            .map(|row| self.stands_for(row).unwrap_or(row.entry))
            .filter(|at| seen.insert(*at))
            .map(|at| self.item_of(at).clone())
            .collect::<Vec<_>>();
        // Two rows of one thing are one item.
        if all.len() < 2 {
            return Vec::new();
        }
        all
    }

    fn go_to(&mut self, at: usize, cx: &mut Context<Self>) {
        self.deeds += 1;
        let waited = self.wanted.take().is_some();
        if self.rests(at) && (at != self.at || waited) {
            self.touched = true;
            self.at = at;
            self.settled(false, cx);
            self.show_row(ScrollStrategy::Nearest);
        }
    }

    /// The items above the list, from the outside in.
    pub fn inside(&self) -> impl Iterator<Item = &Entry> {
        self.inside.iter().filter_map(|(id, _)| self.catalog.get(id))
    }

    /// Show only what belongs to this item. `false` when that is nothing.
    pub fn step_inside(
        &mut self,
        id: &ItemId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(entry) = self.catalog.get(id) else { return false };
        if entry.children.is_empty() && entry.links.is_empty()
            || self.ask.inside.as_ref() == Some(id)
        {
            return false;
        }
        let id = entry.item.id.clone();
        let typed = self.search.read(cx).text();
        self.inside.push((id.clone(), typed));
        self.set_search("", window, cx);
        self.enter(Some(id), None, cx);
        true
    }

    /// Back to the list that the user came from. `false` when this is the whole
    /// one.
    pub fn step_out(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((id, typed)) = self.inside.pop() else { return false };
        self.set_search(&typed, window, cx);
        self.enter(self.inside.last().map(|(id, _)| id.clone()), Some(id), cx);
        true
    }

    /// Select the line of this item, if it has one.
    pub fn choose(&mut self, id: &ItemId, cx: &mut Context<Self>) {
        if let Some(at) = self.place(id) {
            self.select(at, cx);
        }
    }

    fn enter(&mut self, inside: Option<ItemId>, select: Option<ItemId>, cx: &mut Context<Self>) {
        self.deeds += 1;
        self.touched = true;
        self.ask.inside = inside;
        self.chosen.clear();
        self.anchor = None;
        self.at = 0;
        self.selected = select;
        self.rebuild(cx);
        self.show_row(ScrollStrategy::Center);
    }

    pub fn leave_inside(&mut self) {
        self.inside.clear();
        self.ask.inside = None;
    }

    /// Select an item now, or as soon as a scan brings it.
    pub fn want(&mut self, id: ItemId, cx: &mut Context<Self>) {
        self.leave_inside();
        self.wanted = Some(id);
        self.rebuild(cx);
        self.show_row(ScrollStrategy::Center);
    }

    /// Nobody brings it. `false` when it came or the user went on.
    pub fn give_up(&mut self, id: &ItemId, cx: &mut Context<Self>) -> bool {
        let known = self.catalog.at(id).is_some();
        let waits = self.wanted.as_ref() == Some(id) && !self.busy && !known;
        if waits {
            self.wanted = None;
            self.settled(false, cx);
        }
        waits
    }

    /// Items on the screen that the lists hold, without those of the live
    /// search.
    pub fn found_here(&self) -> usize {
        let live = self.host.live();
        let is_live = |row: &&Row| matches!(row, Row::Item(row) if live.contains(&self.item_of(row.entry).id));
        let live = self.view.rows.iter().filter(is_live);
        self.view.found.saturating_sub(live.count())
    }

    /// Start over: everything folded, at the first row. Enter then opens the
    /// same thing each time, whatever was unfolded before.
    pub fn to_top(&mut self, cx: &mut Context<Self>) {
        self.leave_inside();
        self.ask.open.clear();
        self.resting.clear();
        self.touched = false;
        self.selected = None;
        self.chosen.clear();
        self.anchor = None;
        self.wanted = None;
        self.at = 0;
        self.rebuild(cx);
    }

    /// The panel shows again. What happened meanwhile may have brought another
    /// item to the top, and that is where a new session starts.
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        self.eyes.update(cx, Eyes::wake);
        // The ages count from now, also when no item changed since.
        self.ask.now = self.host.world().now();
        if !self.touched {
            self.to_top(cx);
        } else if self.choice().is_none() {
            self.rebuild(cx);
        }
    }

    fn fold(&mut self, open: bool, cx: &mut Context<Self>) {
        self.touched = true;
        self.deeds += 1;
        if let Some(id) = self.item().map(|item| item.id.clone()) {
            self.ask.open.insert(id, open);
            self.rebuild(cx);
        }
    }

    /// The user goes to another row while they edit something. What they typed
    /// is saved, as by Enter. Gives the place of that row now, or `None` when it
    /// could not be saved and the editor stays.
    pub fn leave_edit(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let id = self.id_at(at);
        if self.edit.as_ref().is_none_or(|edit| Some(&edit.id) == id.as_ref()) {
            return Some(at);
        }
        self.commit_edit(window, cx);
        if self.edit.is_some() {
            return None;
        }
        // The rows can stand elsewhere now.
        let id = id?;
        self.place(&id)
    }

    pub fn toggle(&mut self, at: usize, cx: &mut Context<Self>) {
        self.select(at, cx);
        match self.row_at(at).and_then(|row| row.open) {
            Some(open) => self.fold(!open, cx),
            None => drop(self.show_more(cx)),
        }
    }

    /// "Show 7 more".
    pub fn show_more(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(Row::More { parent, .. }) = self.row(self.at) else {
            return false;
        };
        let id = self.item_of(*parent).id.clone();
        self.ask.all.insert(id);
        // Stay at this place, where the first hidden one shows now.
        self.selected = None;
        self.rebuild(cx);
        true
    }

    fn fold_all(&mut self, open: bool, cx: &mut Context<Self>) {
        for entry in &self.catalog.entries {
            if !entry.children.is_empty() {
                self.ask.open.insert(entry.item.id.clone(), open);
            }
        }
        // Folding hides a selected child; go to what still shows it.
        if !open {
            let mut top = self.row_at(self.at).map(|row| (row.entry, row.depth));
            while let Some((entry, depth)) = top.filter(|(_, depth)| *depth > 0) {
                top = self.catalog.entries[entry].parent.map(|parent| (parent, depth - 1));
            }
            if let Some((entry, _)) = top {
                self.selected = Some(self.item_of(entry).id.clone());
            }
        }
        self.rebuild(cx);
        self.show_row(ScrollStrategy::Center);
    }

    /// Rows that fit on the screen, less one, so that a page overlaps.
    fn page(&self) -> isize {
        let state = self.scroll.0.borrow();
        let rows = state
            .last_item_size
            .map(|size| (size.item.height, size.contents.height))
            .filter(|_| !self.lines.is_empty())
            .map_or(10., |(view, all)| view / (all / self.lines.len() as f32));
        (rows as isize - 1).max(1)
    }

    /// Commands that move through the list. `false` when it is none of them.
    pub fn command(&mut self, command: Command, cx: &mut Context<Self>) -> bool {
        let count = self.lines.len() as isize;
        let open = self.row_at(self.at).and_then(|row| row.open);
        let to = match command {
            Command::Up => self.step(-1),
            Command::Down => self.step(1),
            Command::PageUp => self.step(-self.page()),
            Command::PageDown => self.step(self.page()),
            Command::First => self.step(-count),
            // The last item, not the row that adds a source.
            Command::Last if self.lines.last() == Some(&Line::Add) => {
                self.lines.len().saturating_sub(2)
            }
            Command::Last => self.step(count),
            Command::PreviousSibling => self.sibling(false),
            Command::NextSibling => self.sibling(true),
            Command::Fold if open != Some(true) => self.view.parent_row(self.at).unwrap_or(self.at),
            // The preview is behind what is open already.
            Command::LookInside if open != Some(false) => return self.show_more(cx),
            _ => {
                match command {
                    Command::SelectUp => self.select_to(self.step(-1), cx),
                    Command::SelectDown => self.select_to(self.step(1), cx),
                    Command::Fold => self.fold(false, cx),
                    Command::LookInside => self.fold(true, cx),
                    Command::FoldAll => self.fold_all(false, cx),
                    Command::UnfoldAll => self.fold_all(true, cx),
                    _ => return false,
                }
                return true;
            }
        };
        self.select(to, cx);
        true
    }
}
