//! The left pane: the search box and the tree of items below it.

mod draw;
pub mod edit;

pub use edit::{EditKind, InlineEdit};

use crate::{
    choice::{self, Choice},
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
    item::{kind, Item, ItemId},
    list::{Ask, ItemRow, Row, View},
    plugin::Action,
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
}

pub struct ListPane {
    host: Arc<Host>,
    pub search: Entity<Search>,
    pub ask: Ask,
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
    pub narrow: bool,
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
            ask: Ask::default(),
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
            narrow: false,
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
        self.search
            .update(cx, |search, cx| search.set_text(text, window, cx));
        self.searched(cx);
    }

    fn searched(&mut self, cx: &mut Context<Self>) {
        let search = self.search.read(cx);
        let commands = search.command().is_some();
        let text = if commands {
            String::new()
        } else {
            search.asked()
        };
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
            self.scroll.scroll_to_item(at, ScrollStrategy::Center);
        }
    }

    /// Go on with the text of the search.
    pub fn type_on(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.search.read(cx).input.clone();
        input.update(cx, |input, cx| input.insert(text, window, cx));
    }

    /// Read the catalog and the config again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.catalog = self.host.catalog();
        self.ask.now = self.host.world().now();
        let catalog = Arc::clone(&self.catalog);
        self.search
            .update(cx, |search, _| search.set_catalog(&catalog));
        self.busy = self.catalog.sources.iter().any(|source| source.loading);
        self.beyond = self.host.searching();
        if self.choice().is_some() {
            return self.find_again(cx);
        }
        self.rebuild(cx);
    }

    pub fn rebuild(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.search.read(cx).command().map(str::to_string) {
            let item = self.acting.clone();
            self.choices = choice::commands(
                &self.host.config(),
                &self.themes,
                &self.actions,
                item,
                Ui::get(cx),
            );
            self.lines = choice::find(&self.choices, &text)
                .into_iter()
                .map(Line::Choice)
                .collect();
            self.at = self.at.min(self.lines.len().saturating_sub(1));
            self.scroll.scroll_to_item(self.at, ScrollStrategy::Center);
            cx.notify();
            return;
        }
        if let Some(id) = self.wanted.clone() {
            if self.catalog.at(&id).is_some() {
                self.reveal(&id);
                self.selected = Some(id);
            }
        }
        self.view = View::of(&self.catalog, &self.ask);
        self.lines.clear();
        self.lines.extend((0..self.view.rows.len()).map(Line::Row));
        if self.ask.text.is_empty() && !self.catalog.entries.is_empty() {
            self.lines.push(Line::Add);
        }
        let known = self
            .selected
            .as_ref()
            .and_then(|id| self.lines.iter().position(|line| self.is(line, id)));
        // An item without a row, such as a hidden one, stays wanted: then it is
        // the selected one, and no row is.
        if known.is_some() && self.wanted == self.selected {
            self.wanted = None;
        }
        // Without its item, the selection stays at its place.
        let before = self.at;
        let from = self.at.min(self.lines.len().saturating_sub(1));
        self.at = known.unwrap_or_else(|| {
            (from..self.lines.len())
                .chain((0..from).rev())
                .find(|&at| self.rests(at))
                .unwrap_or(0)
        });
        self.settled(self.at != before || self.at == 0, cx);
    }

    fn is(&self, line: &Line, id: &ItemId) -> bool {
        let Line::Row(at) = line else { return false };
        matches!(&self.view.rows[*at], Row::Item(row) if self.catalog.entries[row.entry].item.id == *id)
    }

    /// Open everything above an item, so that its row exists.
    fn reveal(&mut self, id: &ItemId) {
        let mut at = self
            .catalog
            .at(id)
            .and_then(|at| self.catalog.entries[at].parent);
        while let Some(parent) = at {
            let entry = &self.catalog.entries[parent];
            self.ask.open.insert(entry.item.id.clone(), true);
            at = entry.parent;
        }
    }

    fn settled(&mut self, scroll: bool, cx: &mut Context<Self>) {
        // A command is no item. It is for the one from before.
        if self.choice().is_none() {
            let here = self.row_at(self.at);
            let here = here.map(|row| self.catalog.entries[row.entry].item.id.clone());
            self.selected = self.wanted.clone().or(here);
        }
        if scroll {
            self.scroll.scroll_to_item(self.at, ScrollStrategy::Center);
        }
        cx.emit(ListEvent::Selected);
        cx.notify();
    }

    /// The selection can rest here.
    fn rests(&self, at: usize) -> bool {
        at < self.lines.len() && !matches!(self.row(at), Some(Row::Title(_)))
    }

    /// `by` lines on, without the titles. It stops at the ends, so that a held
    /// key does not start over.
    fn step(&self, by: isize) -> usize {
        let (mut here, mut best) = (self.at, self.at);
        let mut left = by.unsigned_abs();
        while left > 0 {
            let next = here.checked_add_signed(by.signum());
            let Some(next) = next.filter(|next| *next < self.lines.len()) else {
                break;
            };
            here = next;
            if self.rests(here) {
                best = here;
                left -= 1;
            }
        }
        best
    }

    /// The next one of the same level. Behind the last one, go on with the
    /// level above, so that the key never gets stuck.
    fn sibling(&self, ahead: bool) -> usize {
        let mut from = Some(self.at);
        while let Some(at) = from {
            let next = if ahead {
                self.view.next_sibling(at)
            } else {
                self.view.prev_sibling(at)
            };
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
                self.catalog
                    .get(self.selected.as_ref().filter(|_| commands)?)
            })
    }

    /// The selected item.
    pub fn item(&self) -> Option<&Item> {
        self.entry().map(|entry| &entry.item)
    }

    /// What Enter opens. A folded repo stands for the worktree that its row
    /// names; unfold it to open the repo itself.
    pub fn target(&self) -> Option<&Item> {
        let shown = self
            .row_at(self.at)
            .filter(|_| self.wanted.is_none())
            .and_then(|row| self.stands_for(row))
            .map(|at| &self.catalog.entries[at].item);
        shown.or_else(|| self.item())
    }

    /// The child that a folded row speaks for: the one that made it recent,
    /// or the last one of a repo that has no files of its own.
    pub fn stands_for(&self, row: &ItemRow) -> Option<usize> {
        let entry = &self.catalog.entries[row.entry];
        // A search unfolds by itself. That must not change what Enter opens.
        let by_hand = self.ask.open.get(&entry.item.id) == Some(&true);
        if row.open.is_none() || by_hand {
            return None;
        }
        if entry.item.kind == kind::GROUP {
            return None;
        }
        let checkouts = entry
            .children
            .iter()
            .copied()
            .filter(|&at| self.catalog.entries[at].item.kind == kind::WORKTREE)
            .filter(|&at| entry.hidden || !self.catalog.entries[at].hidden);
        row.because
            .filter(|&at| self.catalog.entries[at].item.kind == kind::WORKTREE)
            .or_else(|| {
                let bare = entry
                    .item
                    .facts
                    .get("layout")
                    .is_some_and(|layout| layout == "bare");
                checkouts
                    .max_by_key(|&at| self.catalog.entries[at].item.recent())
                    .filter(|_| bare)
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
            cx.emit(ListEvent::Selected);
            cx.notify();
        }
        many
    }

    pub fn id_at(&self, at: usize) -> Option<ItemId> {
        let row = self.row_at(at)?;
        Some(self.catalog.entries[row.entry].item.id.clone())
    }

    /// The item of a row that can be one of several. A group is not: what is
    /// done with it would be for all that it holds.
    fn single_at(&self, at: usize) -> Option<ItemId> {
        let row = self.row_at(at)?;
        let item = &self.catalog.entries[row.entry].item;
        (item.kind != kind::GROUP).then(|| item.id.clone())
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
        let from = anchor
            .as_ref()
            .and_then(|id| self.lines.iter().position(|line| self.is(line, id)));
        let from = from.unwrap_or(start);
        self.anchor = anchor;
        self.go_to(at, cx);
        let (first, last) = (from.min(self.at), from.max(self.at));
        self.chosen = (first..=last).filter_map(|at| self.single_at(at)).collect();
        cx.emit(ListEvent::Selected);
        cx.notify();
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
                cx.emit(ListEvent::Selected);
                return cx.notify();
            }
        }
        self.anchor = Some(id);
        cx.emit(ListEvent::Selected);
        cx.notify();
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
        rows.map(|row| self.catalog.entries[row.entry].item.id.clone())
            .collect()
    }

    /// What an action for all selected items is for.
    pub fn targets(&self) -> Vec<Item> {
        let rows = self.chosen_rows().into_iter();
        let mut seen = BTreeSet::new();
        // A repo can stand for a worktree that is selected itself.
        let all = rows
            .map(|row| self.stands_for(row).unwrap_or(row.entry))
            .filter(|at| seen.insert(*at))
            .map(|at| self.catalog.entries[at].item.clone())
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
            self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
    }

    /// Select an item now, or as soon as a scan brings it.
    pub fn want(&mut self, id: ItemId, cx: &mut Context<Self>) {
        self.wanted = Some(id);
        self.rebuild(cx);
        self.scroll.scroll_to_item(self.at, ScrollStrategy::Center);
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
        let live = self.view.rows.iter().filter(|row| match row {
            Row::Item(row) => live.contains(&self.catalog.entries[row.entry].item.id),
            _ => false,
        });
        self.view.found.saturating_sub(live.count())
    }

    /// Start over: everything folded, at the first row. Enter then opens the
    /// same thing each time, whatever was unfolded before.
    pub fn to_top(&mut self, cx: &mut Context<Self>) {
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
        if !self.touched {
            self.to_top(cx);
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
        if self
            .edit
            .as_ref()
            .is_none_or(|edit| Some(&edit.id) == id.as_ref())
        {
            return Some(at);
        }
        self.commit_edit(window, cx);
        if self.edit.is_some() {
            return None;
        }
        // The rows can stand elsewhere now.
        let id = id?;
        self.lines.iter().position(|line| self.is(line, &id))
    }

    pub fn toggle(&mut self, at: usize, cx: &mut Context<Self>) {
        self.select(at, cx);
        match self.row_at(at).and_then(|row| row.open) {
            Some(open) => self.fold(!open, cx),
            None => {
                self.show_more(cx);
            }
        }
    }

    /// "Show 7 more".
    pub fn show_more(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(Row::More { parent, .. }) = self.row(self.at) else {
            return false;
        };
        let id = self.catalog.entries[*parent].item.id.clone();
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
                top = self.catalog.entries[entry]
                    .parent
                    .map(|parent| (parent, depth - 1));
            }
            if let Some((entry, _)) = top {
                self.selected = Some(self.catalog.entries[entry].item.id.clone());
            }
        }
        self.rebuild(cx);
        self.scroll.scroll_to_item(self.at, ScrollStrategy::Center);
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
            Command::SelectUp | Command::SelectDown => {
                let by = if command == Command::SelectUp { -1 } else { 1 };
                self.select_to(self.step(by), cx);
                return true;
            }
            Command::PreviousSibling => self.sibling(false),
            Command::NextSibling => self.sibling(true),
            Command::Fold => match self.row_at(self.at).and_then(|row| row.open) {
                Some(true) => {
                    self.fold(false, cx);
                    return true;
                }
                _ => self.view.parent_row(self.at).unwrap_or(self.at),
            },
            // The preview is behind what is open already.
            Command::LookInside => {
                if self.row_at(self.at).and_then(|row| row.open) != Some(false) {
                    return self.show_more(cx);
                }
                self.fold(true, cx);
                return true;
            }
            Command::FoldAll | Command::UnfoldAll => {
                self.fold_all(command == Command::UnfoldAll, cx);
                return true;
            }
            _ => return false,
        };
        self.select(to, cx);
        true
    }
}
