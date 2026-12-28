//! The right pane: the tabs of the selected item and what they show.
//!
//! `strip` knows which tab comes first, `pieces` turns a document into lines,
//! `draw` draws them, `live` shows websites, `rows` puts previews in the upper
//! or the lower row and `offers` is the page where the user does it. Each row is
//! a pane of its own. This file loads documents and takes the keys.

mod draw;
mod live;
mod offers;
mod pieces;
pub mod rows;
mod strip;
#[cfg(target_family = "wasm")]
mod web;

use crate::{context::Spot, ui::Ui};
use gpui::{
    prelude::*, px, Context, EventEmitter, FocusHandle, Focusable, KeyDownEvent, ListOffset,
    ListState, Pixels, Point, ScrollHandle, Size, Subscription, Task, Window,
};
use live::Sites;
use navgator_core::{
    command::Command,
    doc::Link,
    host::{Change, Host, Preview, TabOf},
    item::{Item, ItemId},
    plugin::{Action, Load},
    problem::Problem,
};
use pieces::{Folds, Piece};
use rows::Moved;
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
use strip::{Phase, Slot, Strip};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// A held arrow key passes many items. Load when the selection rests.
const REST: Duration = Duration::from_millis(120);

/// The keys of the preview that are no commands, for the list of all keys.
/// `on_key` answers them, and a website gets them itself.
pub const KEYS: &[(&str, &[&str])] = &[
    ("Next or last row, or scroll", &["up", "down"]),
    ("Scroll by a page", &["pageup", "pagedown", "space"]),
    ("Go to the start or the end", &["cmd+up", "cmd+down"]),
    (
        "Open the row, use the website, or open the item",
        &["enter"],
    ),
    ("Unfold, or go to the next preview", &["right"]),
    (
        "Fold, or go to the previous preview and the list",
        &["left"],
    ),
    ("Back and forward in a website", &["cmd+[", "cmd+]"]),
];

/// Websites of strangers that the user agreed to load. Both rows know it.
pub type Agreed = Rc<RefCell<BTreeSet<String>>>;

/// What the preview asks of the shell. Commands go through `Ui::run`.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewEvent {
    /// The user clicked in here.
    Focus,
    /// The arrows left the row of tabs, to the right or to the left.
    Beyond(isize),
    /// The user moved a preview or turned it off. With what to say about it.
    Moved(Moved, String),
    /// Other previews are in the rows now.
    Rows,
    /// The right button was pressed on this.
    Menu(Spot, Point<Pixels>),
    /// Do what Enter does in the list.
    Open,
    /// Select this item in the list.
    Go(ItemId),
    /// Open this address in the browser.
    Url(String),
    /// Run it for the item of the preview, which is not always the one that
    /// Enter opens.
    Run(Box<Action>, Arc<Item>),
    Say(String),
    /// With the item that it is about.
    Trouble(Problem, Option<Arc<Item>>),
}

enum News {
    /// The key of the tab and the turn of its load.
    Answer(String, u64, Preview),
    /// The user turned previews on or off, or wrote one.
    Config,
}

pub struct PreviewPane {
    host: Arc<Host>,
    /// The lower row.
    below: bool,
    /// The user keeps this item in sight, whatever is selected.
    pinned: Option<Arc<Item>>,
    /// This row has the previews of both, because the other one is taken.
    whole: bool,
    /// The number of the first tab here, for the keys.
    pub first: usize,
    /// A tab of this row is on its way to another place.
    pub dragging: bool,
    /// The tab that the user chose for an item, and when.
    chosen: HashMap<ItemId, (String, i64)>,
    focus: FocusHandle,
    /// Change it with [`Self::set_focused`].
    pub focused: bool,
    pub item: Option<Arc<Item>>,
    strip: Strip,
    /// The document of the tab on the screen, and the tab it is from.
    pieces: Rc<Vec<Piece>>,
    from: Option<String>,
    folds: Folds,
    /// The row that Enter follows.
    cursor: Option<usize>,
    list: ListState,
    tabs_scroll: ScrollHandle,
    /// The page that turns previews on and off, with its selected row.
    offers: Option<usize>,
    sites: gpui::Entity<Sites>,
    agreed: Agreed,
    /// The website has the keyboard, not only the pane around it.
    inside: bool,
    /// The panel is on the screen.
    visible: bool,
    /// What was selected while the panel was away.
    next: Option<Option<Arc<Item>>>,
    /// The panel went away while something loaded.
    stopped: bool,
    /// The room that a website has.
    room: Rc<Cell<Size<Pixels>>>,
    /// What had the keyboard when it was drawn last.
    held: Option<FocusHandle>,
    turn: u64,
    news: UnboundedSender<News>,
    _rest: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PreviewEvent> for PreviewPane {}

impl Focusable for PreviewPane {
    /// Once the user goes into a page, it takes the keyboard itself.
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        let page = self
            .page()
            .filter(|_| self.inside)
            .and_then(|_| self.sites.read(cx).focus_handle(cx));
        page.unwrap_or_else(|| self.focus.clone())
    }
}

impl PreviewPane {
    /// `below` makes the lower row.
    pub fn new(
        host: Arc<Host>,
        below: bool,
        agreed: Agreed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (news, incoming) = unbounded_channel();
        let send = news.clone();
        host.on_change(move |change| {
            if *change == Change::Config {
                // A closed channel means that the window is gone.
                let _ = send.send(News::Config);
            }
        });
        Self::listen(incoming, cx);
        let sites = cx.new(live::open);
        let keymap = Arc::clone(&Ui::get(cx).keymap);
        let focus = cx.focus_handle();
        let mut subscriptions = vec![
            cx.subscribe(&sites, Self::on_site),
            // A click into a page gives it the keyboard behind our back.
            cx.on_focus_in(&focus, window, |this, _, cx| {
                if !this.focused {
                    cx.emit(PreviewEvent::Focus);
                }
            }),
            Self::intercept_page_keys(window, cx),
        ];
        // The keys are the same for the pages of both rows.
        if !below {
            live::reserve_keys(&keymap, cx);
            subscriptions.push(Self::follow_keymap(cx));
        }
        Self {
            host,
            below,
            pinned: None,
            whole: false,
            first: 0,
            dragging: false,
            chosen: HashMap::new(),
            focus,
            focused: false,
            item: None,
            strip: Strip::default(),
            pieces: Rc::default(),
            from: None,
            folds: Folds::new(),
            cursor: None,
            list: ListState::new(0, gpui::ListAlignment::Top, px(400.)),
            tabs_scroll: ScrollHandle::new(),
            offers: None,
            sites,
            agreed,
            inside: false,
            visible: false,
            next: None,
            stopped: false,
            room: Rc::new(Cell::new(gpui::size(px(700.), px(600.)))),
            held: None,
            turn: 0,
            news,
            _rest: None,
            _subscriptions: subscriptions,
        }
    }

    fn listen(mut incoming: UnboundedReceiver<News>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Some(news) = incoming.recv().await {
                let known = this.update(cx, |this, cx| {
                    match news {
                        News::Answer(key, turn, answer) => this.answer(&key, turn, answer, cx),
                        News::Config => this.refresh_tabs(cx),
                    }
                    cx.notify();
                });
                if known.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// The pages must not see keys that got a meaning just now.
    fn follow_keymap(cx: &mut Context<Self>) -> Subscription {
        let mut known = Arc::clone(&Ui::get(cx).keymap);
        cx.observe_global::<Ui>(move |_, cx| {
            let keymap = Arc::clone(&Ui::get(cx).keymap);
            if !keymap.all().eq(known.all()) {
                live::reserve_keys(&keymap, cx);
                known = keymap;
            }
        })
    }

    /// Copy, paste and the like in a page. The app has no menu that does it.
    fn intercept_page_keys(window: &Window, cx: &mut Context<Self>) -> Subscription {
        let this = cx.weak_entity();
        let mine = window.window_handle();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != mine {
                return;
            }
            let sites = this.upgrade().map(|this| this.read(cx).sites.clone());
            if sites.is_some_and(|sites| sites.read(cx).press(&event.keystroke, window, cx)) {
                cx.stop_propagation();
            }
        })
    }

    // --------------------------------------------------------------- shell

    /// Take the news about the pinned item. A source that lost it takes nothing
    /// away.
    pub fn renew_pinned(&mut self) {
        let Some(pinned) = &self.pinned else { return };
        let news = self.host.catalog();
        let news = news.get(&pinned.id).map(|entry| &entry.item);
        if let Some(news) = news.filter(|news| **news != **pinned) {
            self.pinned = Some(Arc::new(news.clone()));
        }
    }

    /// The selection moved, or the selected item has news.
    pub fn show(&mut self, item: Option<Arc<Item>>, _: &mut Window, cx: &mut Context<Self>) {
        self.renew_pinned();
        let item = self.pinned.clone().or(item);
        if self.visible {
            self.look_at(item, cx);
        } else {
            // Nobody sees it. `visible` goes on from here.
            self.next = Some(item);
        }
    }

    fn look_at(&mut self, item: Option<Arc<Item>>, cx: &mut Context<Self>) {
        if item == self.item {
            return;
        }
        let same = match (&item, &self.item) {
            (Some(new), Some(old)) => new.id == old.id,
            _ => false,
        };
        self.item = item;
        if same {
            return self.refresh_tabs(cx);
        }
        self.offers = None;
        self.inside = false;
        self.folds.clear();
        self.from = None;
        let item = self.item.clone();
        let tabs = item.as_ref().map(|item| self.tabs(item));
        // The old one stops its loads when it goes.
        self.strip = Strip::new(tabs.unwrap_or_default());
        self.strip.change(|strip| {
            // What is known shows in this frame, without a "Loading".
            let keys = strip.slots().iter().map(|slot| slot.key.clone());
            for key in keys.collect::<Vec<_>>() {
                strip.change_slot(&key, |slot| {
                    if let Some(item) = &item {
                        slot.doc = self.host.known_preview(item, &slot.of);
                    }
                });
            }
        });
        if let Some(key) = self.chosen_before() {
            self.strip.wish(&key);
        }
        self.hide_pages(cx);
        self.layout();
        self.load_soon(cx);
        cx.notify();
    }

    /// Nobody draws a row without tabs, and a page in it would play on.
    fn hide_pages(&mut self, cx: &mut Context<Self>) {
        if !self.has_tabs() {
            self.sites.update(cx, |sites, _| sites.hide());
        }
    }

    /// The tab that the user chose for this item, when that is not long ago.
    fn chosen_before(&self) -> Option<String> {
        let (key, when) = self.chosen.get(&self.item.as_ref()?.id)?;
        let within = self.host.config().preview.remembers()?;
        let ago = self.host.world().now() - when;
        (ago < within).then(|| key.clone())
    }

    pub fn pinned(&self) -> Option<&Arc<Item>> {
        self.pinned.as_ref()
    }

    /// Keep this item in sight, with this tab. `None` lets it go.
    pub fn pin(&mut self, item: Option<(Arc<Item>, String)>, cx: &mut Context<Self>) {
        self.pinned = item.as_ref().map(|(item, _)| Arc::clone(item));
        if let Some((item, key)) = item {
            // Its tabs are others now, also for the same item.
            self.item = None;
            self.look_at(Some(item), cx);
            self.strip.wish(&key);
            self.picked(cx);
        }
        cx.notify();
    }

    /// Show the previews of both rows here.
    pub fn set_whole(&mut self, whole: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.whole, whole) != whole {
            self.refresh_tabs(cx);
        }
    }

    /// The tab on the screen, by its key.
    pub fn tab(&self) -> Option<String> {
        self.strip.active().map(|slot| slot.key.clone())
    }

    /// Those of this row.
    fn tabs(&self, item: &Item) -> Vec<TabOf> {
        let mut tabs = self.host.tabs(item);
        if !self.whole && self.pinned.is_none() {
            let (_, rows) = self.host.layout(item);
            tabs.retain(|tab| rows.is_below(&tab.key()) == self.below);
        }
        tabs
    }

    /// There is something in this row.
    pub fn has_tabs(&self) -> bool {
        !self.strip.visible().is_empty()
    }

    /// It has nothing to show but the name of the item.
    pub fn is_bare(&self) -> bool {
        self.item.is_some() && !self.has_tabs() && self.offers.is_none()
    }

    /// The same item can have other tabs now, and other things in them.
    pub fn refresh_tabs(&mut self, cx: &mut Context<Self>) {
        let Some(item) = &self.item else { return };
        self.strip.update(self.tabs(item));
        self.hide_pages(cx);
        self.layout();
        if self.visible {
            self.load_soon(cx);
        } else {
            self.stopped = true;
        }
        cx.notify();
    }

    /// The panel is on the screen, or not. gpui cannot fade a website, so it
    /// goes before the panel does.
    pub fn visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        let was = std::mem::replace(&mut self.visible, visible);
        if visible {
            if let Some(item) = self.next.take() {
                self.look_at(item, cx);
            }
            if std::mem::take(&mut self.stopped) {
                self.load_soon(cx);
            }
            self.load_sites(cx);
        } else {
            self.sites.update(cx, |sites, _| sites.hide());
            if was {
                self.stop_loads();
            }
        }
        cx.notify();
    }

    /// What loads now stops, and starts again when the panel shows.
    fn stop_loads(&mut self) {
        self.stopped = self._rest.take().is_some_and(|rest| !rest.is_ready());
        self.turn += 1;
        let turn = self.turn;
        let loading = self.strip.slots().iter();
        let loading = loading.filter(|slot| slot.phase == Phase::Loading);
        for key in loading.map(|slot| slot.key.clone()).collect::<Vec<_>>() {
            self.stopped = true;
            self.strip.change_slot(&key, |slot| {
                slot.cancel.cancel();
                slot.phase = Phase::Waiting;
                slot.turn = turn;
            });
        }
    }

    /// Get ready for the first website while nothing else happens. It then
    /// shows in half the time, and the panel does not stop for it.
    #[cfg(target_os = "macos")]
    pub fn warm_up(&mut self, cx: &mut Context<Self>) {
        self.sites.update(cx, |sites, cx| sites.warm_up(cx));
    }

    /// The keyboard comes or goes. With it, the user looks at the tab.
    pub fn set_focused(&mut self, focused: bool, cx: &mut Context<Self>) {
        if self.focused == focused {
            return;
        }
        let waits = |slot: &&Slot| self.waits_for_look(slot);
        let waits = self.strip.active().filter(waits);
        let key = waits.map(|slot| slot.key.clone());
        self.focused = focused;
        self.inside &= focused;
        if let Some(key) = key.filter(|_| self.visible) {
            self.load(&key, cx);
        }
        cx.notify();
    }

    /// Commands for the preview. `false` when it is none of them.
    pub fn command(&mut self, command: Command, _: &mut Window, cx: &mut Context<Self>) -> bool {
        match command {
            Command::NextTab | Command::PreviousTab => {
                self.offers = None;
                let by = if command == Command::NextTab { 1 } else { -1 };
                self.strip.step(by);
                self.picked(cx);
            }
            Command::ReloadPreview => self.reload(cx),
            Command::AddPreview => {
                cx.emit(PreviewEvent::Focus);
                self.offers = match self.offers {
                    Some(_) => None,
                    None => Some(0),
                };
            }
            Command::ForgetSites => self.forget_sites(cx),
            _ => return false,
        }
        cx.notify();
        true
    }

    /// The user goes from the page back to the pane around it. `false` when
    /// they were not in one.
    pub fn leave_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was = std::mem::take(&mut self.inside) || self.sites.read(cx).is_focused(window, cx);
        if was {
            window.focus(&self.focus, cx);
            cx.notify();
        }
        was
    }

    /// To the next or the previous tab, and on to what is beside the tabs.
    pub fn turn(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.offers.take().is_some() {
            return cx.notify();
        }
        if self.strip.turn(by) {
            self.picked(cx);
        } else {
            cx.emit(PreviewEvent::Beyond(by));
        }
    }

    /// The keys of the tabs that the user sees, in order.
    pub fn shown(&self) -> Vec<String> {
        let shown = self.strip.visible().into_iter();
        shown.map(|slot| slot.key.clone()).collect()
    }

    pub fn title_of(&self, key: &str) -> gpui::SharedString {
        let slot = self.strip.slot(key);
        slot.map(|slot| slot.of.tab.title.clone().into())
            .unwrap_or_default()
    }

    /// The menu for what the keyboard is on: the row, else the tab.
    pub fn spot(&self) -> Option<Spot> {
        let row = self.cursor.and_then(|at| self.spot_at(at));
        row.or_else(|| Some(self.tab_spot(&self.strip.active()?.key)))
    }

    fn tab_spot(&self, key: &str) -> Spot {
        Spot::Tab {
            below: self.below,
            key: key.to_string(),
        }
    }

    /// What the right button can do with a piece.
    fn spot_at(&self, at: usize) -> Option<Spot> {
        match self.pieces.get(at)? {
            Piece::Row(row) => Some(match (&row.to, &self.item) {
                (Some(to), Some(item)) => {
                    Spot::Link(self.whole(to), row.text.clone(), Arc::clone(item))
                }
                _ => Spot::Text(row.text.clone(), "text"),
            }),
            Piece::Node(branch) => {
                let path = branch.key.trim_start_matches('/').to_string();
                Some(Spot::Text(path, "path"))
            }
            _ => None,
        }
    }

    /// A plugin speaks of its own actions without saying so.
    fn whole(&self, link: &Link) -> Link {
        let mut link = link.clone();
        if let (Link::Action(action), Some(slot)) = (&mut link, self.strip.active()) {
            if action.plugin.is_empty() {
                action.plugin.clone_from(&slot.of.plugin);
            }
        }
        link
    }

    /// Look again for this tab.
    pub fn reload_tab(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(at) = self.shown().iter().position(|have| have == key) {
            self.pick(at, cx);
            self.reload(cx);
        }
    }

    /// The pane has the keyboard and does something with arrows and letters, or
    /// a page in it does.
    pub fn takes_keys(&self, window: &Window, cx: &gpui::App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// Scroll by lines while the preview has the keyboard.
    pub fn scroll_by(&mut self, lines: f32, window: &Window, cx: &mut Context<Self>) {
        self.strip.stay();
        if let Some(url) = self.page().map(|site| site.url.clone()) {
            self.sites.read(cx).scroll(&url, lines);
        } else if lines.abs() > 1e5 {
            // The end is far away, and nothing on the way is measured yet.
            match lines > 0. {
                true => self.list.scroll_to_end(),
                false => self.list.scroll_to(ListOffset::default()),
            }
        } else {
            self.list.scroll_by(window.rem_size() * (lines * 1.5));
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- load

    pub fn pick(&mut self, at: usize, cx: &mut Context<Self>) {
        self.offers = None;
        self.strip.pick(at);
        self.picked(cx);
    }

    /// Another tab is on the screen.
    fn picked(&mut self, cx: &mut Context<Self>) {
        self.inside = false;
        if let (Some(item), Some(key)) = (&self.item, self.tab()) {
            let now = self.host.world().now();
            self.chosen.insert(item.id.clone(), (key, now));
        }
        self.layout();
        let load = self.strip.active().and_then(|slot| {
            let wanted = slot.phase == Phase::Waiting && self.may_ask(slot);
            wanted.then(|| slot.key.clone())
        });
        if let Some(key) = load {
            self.load(&key, cx);
        }
        self.load_sites(cx);
        cx.notify();
    }

    fn load_soon(&mut self, cx: &mut Context<Self>) {
        self._rest = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            // The pane went away with its window.
            let _ = this.update(cx, |this, cx| this.load_all(cx));
        }));
    }

    /// What loads by itself, the tab on the screen first, and what loaded
    /// before.
    fn load_all(&mut self, cx: &mut Context<Self>) {
        let active = self.strip.active().map(|slot| slot.key.clone());
        let mut keys = self
            .strip
            .slots()
            .iter()
            .filter(|slot| {
                let here = Some(&slot.key) == active.as_ref();
                match slot.of.tab.load {
                    Load::Auto => true,
                    Load::OnOpen => {
                        let opened = here && !self.waits_for_look(slot);
                        opened || slot.phase != Phase::Waiting
                    }
                    // The user agreed before, and is back on this tab.
                    Load::OnConfirm => slot.phase != Phase::Waiting || here && self.may_ask(slot),
                }
            })
            .map(|slot| slot.key.clone())
            .collect::<Vec<_>>();
        keys.sort_by_key(|key| Some(key) != active.as_ref());
        for key in keys {
            self.load(&key, cx);
        }
    }

    fn load(&mut self, key: &str, cx: &mut Context<Self>) {
        let (Some(item), Some(slot)) = (self.item.clone(), self.strip.slot(key)) else {
            return;
        };
        let of = slot.of.clone();
        slot.cancel.cancel();
        self.turn += 1;
        let turn = self.turn;
        // The host can answer before it returns, so the turn must be known.
        self.strip.change_slot(key, |slot| {
            slot.phase = Phase::Loading;
            slot.came = false;
            slot.turn = turn;
            slot.opened = true;
        });
        let (send, name) = (self.news.clone(), key.to_string());
        let cancel = self.host.preview(&item, &of, move |answer| {
            // Nobody waits for it when the window is gone.
            let _ = send.send(News::Answer(name.clone(), turn, answer));
        });
        self.strip.change_slot(key, |slot| slot.cancel = cancel);
        self.layout();
        cx.notify();
    }

    fn answer(&mut self, key: &str, turn: u64, answer: Preview, cx: &mut Context<Self>) {
        if self.strip.slot(key).is_none_or(|slot| slot.turn != turn) {
            return;
        }
        self.strip.change_slot(key, |slot| match answer {
            // What is on the screen is as new as what is known.
            Preview::Doc { fresh: false, .. } if slot.fresh => {}
            Preview::Doc { doc, fresh } => {
                slot.doc = Some(doc);
                slot.fresh = fresh;
                slot.came |= fresh;
            }
            Preview::Done(Ok(())) => {
                slot.phase = Phase::Done;
                // Nothing came, so what was known is not true any more.
                if !slot.came {
                    slot.doc = None;
                }
                slot.fresh = true;
            }
            Preview::Done(Err(problem)) => slot.phase = Phase::Failed(problem),
        });
        let good = self.strip.slot(key).is_some_and(|slot| {
            slot.phase == Phase::Done && !slot.is_empty() && slot.site().is_none()
        });
        if good {
            self.ready(key);
        }
        self.layout();
        self.load_sites(cx);
    }

    fn ready(&mut self, key: &str) {
        // Someone who reads or writes in here chose this tab.
        self.strip.touched |= self.focused || self.offers.is_some();
        self.strip.ready(key);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.strip.touched = true;
        let Some(slot) = self.strip.active() else {
            return;
        };
        let key = slot.key.clone();
        if let Some(url) = slot.site().map(|site| site.url.clone()) {
            self.sites.update(cx, |sites, cx| sites.reload(&url, cx));
        }
        self.load(&key, cx);
    }

    /// Turn the document on the screen into pieces. The place in it stays when
    /// it is only newer.
    fn layout(&mut self) {
        let active = self.strip.active();
        let key = active.map(|slot| slot.key.clone());
        let mut pieces = vec![Piece::Place];
        if let Some(slot) = active {
            if let Phase::Failed(problem) = &slot.phase {
                pieces.push(Piece::Problem(problem.clone()));
            }
            if self.waits_for_look(slot) {
                pieces.push(Piece::Look);
            }
            match &slot.doc {
                Some(doc) => pieces.extend(pieces::pieces(doc, &self.folds)),
                None if slot.phase == Phase::Done => {
                    pieces.push(Piece::Note("There is nothing to show here".into()));
                }
                None if slot.phase == Phase::Loading => pieces.push(Piece::Loading),
                None => {}
            }
        }
        if key == self.from && pieces == *self.pieces {
            return;
        }
        self.tabs_scroll.scroll_to_item(self.strip.at());
        let top = self.list.logical_scroll_top();
        let stays = key == self.from;
        self.from = key;
        self.list.reset(pieces.len());
        self.pieces = Rc::new(pieces);
        if stays {
            self.list.scroll_to(top);
            let still = |at: &usize| self.pieces.get(*at).is_some_and(Piece::is_link);
            self.cursor = self.cursor.filter(still);
        } else {
            self.cursor = None;
        }
    }

    // ---------------------------------------------------------------- keys

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A page left this key over. The arrows of a page never leave it.
        if self.sites.read(cx).is_focused(window, cx) {
            return;
        }
        let held = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if held.platform && matches!(key, "up" | "down") {
            self.scroll_by(if key == "up" { -1e6 } else { 1e6 }, window, cx);
        } else if held.modified() {
            if !self.offers_move(event, cx) {
                return;
            }
        } else if !self.offers_key(key, cx) {
            match key {
                "up" => self.walk(-1, window, cx),
                "down" => self.walk(1, window, cx),
                "pageup" => self.scroll_by(-20., window, cx),
                "pagedown" | "space" => self.scroll_by(20., window, cx),
                "enter" => self.enter(cx),
                "right" if !self.fold(true) => self.turn(1, cx),
                "left" if !self.fold(false) => self.turn(-1, cx),
                "right" | "left" => {}
                _ => return,
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// To the next row that leads somewhere when it is near, else scroll.
    fn walk(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        self.strip.stay();
        let is_link = |at: &usize| self.pieces.get(*at).is_some_and(Piece::is_link);
        let next = match (self.cursor, by > 0) {
            (None, true) => (0..self.pieces.len()).find(is_link),
            (Some(at), true) => (at + 1..self.pieces.len()).find(is_link),
            (Some(at), false) => (0..at).rev().find(is_link),
            (None, false) => None,
        };
        let view = self.list.viewport_bounds();
        let near = next.filter(|&next| {
            self.cursor.is_some_and(|at| at.abs_diff(next) == 1)
                || self
                    .list
                    .bounds_for_item(next)
                    .is_some_and(|row| row.top() >= view.top() && row.bottom() <= view.bottom())
        });
        match near {
            Some(next) => {
                self.cursor = Some(next);
                self.list.scroll_to_reveal_item(next);
                cx.notify();
            }
            None => {
                self.cursor = self.cursor.filter(|_| next.is_some() || by < 0);
                self.scroll_by(2. * by as f32, window, cx);
            }
        }
    }

    /// What the selected row leads to, else its text.
    pub fn row_text(&self) -> Option<String> {
        match self.spot_at(self.cursor?)? {
            Spot::Link(Link::Url(url), ..) => Some(url),
            Spot::Link(_, text, _) | Spot::Text(text, _) => Some(text),
            _ => None,
        }
    }

    fn enter(&mut self, cx: &mut Context<Self>) {
        self.strip.stay();
        if self.agree(cx) {
            return;
        }
        if let Some(at) = self.cursor {
            self.follow(at, cx);
        } else if self.page().is_some() {
            // `hand_over` gives it the keyboard.
            self.inside = self.sites.read(cx).focus_handle(cx).is_some();
        } else if self.strip.active().is_none_or(|slot| {
            // One that still loads can become a website, which Enter goes into.
            slot.phase == Phase::Done && slot.site().is_none()
        }) {
            cx.emit(PreviewEvent::Open);
        }
    }

    /// Do what the row at this place says.
    fn follow(&mut self, at: usize, cx: &mut Context<Self>) {
        self.cursor = Some(at);
        let pieces = Rc::clone(&self.pieces);
        match pieces.get(at) {
            Some(Piece::Node(branch)) => {
                if let Some(open) = branch.open {
                    self.folds.insert(branch.key.clone(), !open);
                    self.layout();
                }
            }
            Some(piece) => match (piece.link(), &self.item) {
                (Some(Link::Item(id)), _) => cx.emit(PreviewEvent::Go(id.clone())),
                (Some(Link::Url(url)), _) => cx.emit(PreviewEvent::Url(url.clone())),
                (Some(link @ Link::Action(_)), Some(item)) => {
                    if let Link::Action(action) = self.whole(link) {
                        cx.emit(PreviewEvent::Run(action, Arc::clone(item)));
                    }
                }
                _ => {}
            },
            None => {}
        }
        cx.notify();
    }

    /// Open or close the folder under the cursor. `false` when there is none.
    fn fold(&mut self, open: bool) -> bool {
        let Some(Piece::Node(branch)) = self.cursor.and_then(|at| self.pieces.get(at)) else {
            return false;
        };
        if branch.open.is_none_or(|is| is == open) {
            return false;
        }
        self.folds.insert(branch.key.clone(), open);
        self.layout();
        true
    }
}

/// What the user sees, in words, for the checks.
impl PreviewPane {
    /// `*` is selected, `!` has news, `~` loads and `?` failed.
    pub fn describe_tabs(&self, cx: &gpui::App) -> String {
        use crate::components::TabState;
        let at = self.strip.at();
        let shown = self.strip.visible().into_iter().enumerate();
        let tabs = shown.map(|(index, slot)| {
            let mark = if index == at { "*" } else { "" };
            let state = match self.tab_state(slot, cx) {
                TabState::Ready => "",
                TabState::News => "!",
                TabState::Loading => "~",
                TabState::Failed => "?",
            };
            format!("{mark}{}{state}", slot.of.tab.title)
        });
        tabs.collect::<Vec<_>>().join(" ")
    }

    /// The selected row, or what stands in place of a document.
    pub fn describe_body(&self, _: &gpui::App) -> String {
        if let Some(url) = self.asks() {
            return format!("asks {url}");
        }
        if self.pieces.contains(&Piece::Look) {
            return "look".to_string();
        }
        match self.cursor.and_then(|at| self.pieces.get(at)) {
            Some(Piece::Row(row)) => format!("row {}", row.text),
            Some(Piece::Node(branch)) => format!("branch {}", branch.name),
            _ => format!("{} pieces", self.pieces.len()),
        }
    }

    /// The middle of a tab on the screen.
    pub fn tab_place(&self, at: usize) -> Option<Point<Pixels>> {
        Some(self.tabs_scroll.bounds_for_item(at)?.center())
    }

    pub fn is_at_end(&self) -> bool {
        let end = self.list.viewport_bounds().bottom();
        let last = self.pieces.len().saturating_sub(1);
        let last = self.list.bounds_for_item(last);
        last.is_some_and(|row| row.bottom() <= end + gpui::px(1.))
    }

    /// A website is on the screen now.
    pub fn paints_page(&self, cx: &gpui::App) -> bool {
        self.visible && self.sites.read(cx).focus_handle(cx).is_some()
    }

    pub fn has_page_focus(&self, cx: &gpui::App) -> bool {
        self.focus_handle(cx) != self.focus
    }
}
