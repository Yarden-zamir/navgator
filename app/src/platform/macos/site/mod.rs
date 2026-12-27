//! Live websites in the preview.
//!
//! gpui puts a native view below its own layer and leaves a hole for it, so
//! menus and dialogs cover a page like any other element. A few pages stay
//! warm: going back to an item shows its site at once, with its scroll place
//! and its forms.

mod guard;
mod page;
pub mod shield;

use gpui::{
    actions, div, prelude::*, AnyElement, App, Context, EventEmitter, FocusHandle, Focusable,
    KeyBinding, KeyBindingContextPredicate, Keystroke, NativeView, Pixels, Size, Task, Window,
};
use navgator_core::{
    command::{Bound, Chord, Keymap},
    problem::Problem,
};
use navgator_local::address;
use objc2::{rc::Retained, MainThreadMarker};
use objc2_web_kit::{WKContentRuleList, WKWebsiteDataStore};
use page::{Edit, News, Page};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

actions!(navgator_site, [PanelKey]);

/// Enough for a site and its neighbors in the list. A page takes 10 to 130 MB.
const WARM: usize = 3;
/// Pages with endless requests never finish. This long after the first pixels
/// there is something to see.
const SETTLED: Duration = Duration::from_millis(2500);
/// A site that failed gets another try when the user comes back to it, and not
/// with each news of its neighbors.
const AGAIN: Duration = Duration::from_secs(1);
const CONTEXT: &str = "Site";

/// Keys that a page needs help with, because the app has no Edit menu, and
/// those that go through its history.
const PAGE_KEYS: &[(&str, Edit)] = &[
    ("cmd-a", Edit::SelectAll),
    ("cmd-c", Edit::Copy),
    ("cmd-x", Edit::Cut),
    ("cmd-v", Edit::Paste),
    ("cmd-z", Edit::Undo),
    ("cmd-shift-z", Edit::Redo),
    ("cmd-[", Edit::Back),
    ("cmd-]", Edit::Forward),
];

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Loading,
    /// There is a page to see. `status` is the answer of the server, so that a
    /// "not found" does not count as a find.
    Ready {
        status: Option<u16>,
    },
    Failed(Problem),
}

impl State {
    /// Worth showing before the other previews.
    pub fn is_good(&self) -> bool {
        matches!(self, Self::Ready { status } if status.is_none_or(|code| code < 400))
    }
}

/// The address is the one that [`Sites::load`] got.
#[derive(Clone, Debug, PartialEq)]
pub enum SiteEvent {
    Changed(String),
    /// A link that wants a window of its own: open it in the browser.
    Outside(String),
    /// The page is still there, but a step in it failed.
    Trouble(Problem),
}

struct Warm {
    /// Tells late news of an old load apart.
    number: u64,
    url: String,
    page: Page,
    native: Option<NativeView>,
    state: State,
    /// Something of the page is on it, maybe still that of the last load.
    painted: bool,
    status: Option<u16>,
    used: u64,
    /// When the state was new.
    since: Instant,
    _settle: Option<Task<()>>,
}

/// Whether a page can be made without a wait for macOS.
enum Gate {
    /// The question, which nobody asked yet.
    Closed(Box<dyn FnOnce() + Send>),
    Asked,
    Open,
}

pub struct Sites {
    store: Retained<WKWebsiteDataStore>,
    news: UnboundedSender<(u64, News)>,
    pages: Vec<Warm>,
    /// Made ahead: the first page of an app stops it for 100 ms.
    spare: Option<(u64, Page)>,
    shield: Shield,
    gate: Gate,
    /// Sites that wait for the gate.
    early: Vec<(String, Size<Pixels>)>,
    /// The page on the screen.
    shown: Option<u64>,
    dark: bool,
    zoom: f32,
    count: u64,
}

/// Rules that keep public pages out of the own network. No public page loads
/// without them.
enum Shield {
    Coming,
    Here(Retained<WKContentRuleList>),
    Failed(String),
}

impl EventEmitter<SiteEvent> for Sites {}

/// The websites of the app. A test keeps nothing on this Mac.
pub fn open(cx: &mut Context<Sites>) -> Sites {
    let remember = !super::panel::is_offscreen();
    Sites::new(&super::process::cache_folder(), remember, page::ask, cx)
}

impl Sites {
    /// `cache` is the cache folder of navgator. With `remember`, a sign-in
    /// lasts until the user clears it; tests go without. `ask` runs on a thread
    /// of its own, and no page is made before it returned.
    pub fn new(
        cache: &Path,
        remember: bool,
        ask: impl FnOnce() + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let main = MainThreadMarker::new().expect("gpui runs on the main thread");
        let (news, mut incoming) = unbounded_channel();
        // WebKit calls at any moment, also while gpui draws. The channel moves
        // its news to a moment of our own.
        cx.spawn(async move |this, cx| {
            while let Some((number, news)) = incoming.recv().await {
                if this
                    .update(cx, |this, cx| this.hear(number, news, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        let (ready, compiled) = tokio::sync::oneshot::channel();
        shield::compile(&cache.join("shield"), main, move |rules| {
            // Nobody waits any more when the app ends.
            let _ = ready.send(rules);
        });
        cx.spawn(async move |this, cx| {
            let rules = compiled
                .await
                .unwrap_or_else(|_| Err("WebKit gave no answer".to_string()));
            let _ = this.update(cx, |this, cx| this.arm(rules, cx));
        })
        .detach();
        Self {
            store: page::store(remember, main),
            news,
            pages: Vec::new(),
            spare: None,
            shield: Shield::Coming,
            gate: Gate::Closed(Box::new(ask)),
            early: Vec::new(),
            shown: None,
            dark: false,
            zoom: 1.,
            count: 0,
        }
    }

    /// Make a page ahead. Call it when the app has nothing to do.
    pub fn warm_up(&mut self, cx: &mut Context<Self>) {
        if self.passes(cx) && self.spare.is_none() && self.pages.is_empty() {
            self.spare = Some(self.make());
        }
    }

    /// Whether a page can be made now. Else everything that waits goes on by
    /// itself.
    fn passes(&mut self, cx: &mut Context<Self>) -> bool {
        match std::mem::replace(&mut self.gate, Gate::Asked) {
            Gate::Open => {
                self.gate = Gate::Open;
                return true;
            }
            Gate::Asked => {}
            Gate::Closed(ask) => {
                let (send, answer) = tokio::sync::oneshot::channel();
                std::thread::spawn(move || {
                    ask();
                    // Nobody waits any more when the app ends.
                    let _ = send.send(());
                });
                cx.spawn(async move |this, cx| {
                    // Without an answer, a page is still worth a try.
                    let _ = answer.await;
                    let _ = this.update(cx, |this, cx| {
                        this.gate = Gate::Open;
                        this.warm_up(cx);
                        for (url, size) in std::mem::take(&mut this.early) {
                            this.load(&url, size, cx);
                        }
                    });
                })
                .detach();
            }
        }
        false
    }

    pub fn is_warm(&self) -> bool {
        self.spare.is_some()
    }

    fn make(&mut self) -> (u64, Page) {
        self.count += 1;
        let main = MainThreadMarker::new().expect("gpui runs on the main thread");
        let page = Page::new(&self.store, self.count, self.news.clone(), main);
        page.look(self.dark, self.zoom);
        (self.count, page)
    }

    fn at(&self, url: &str) -> Option<usize> {
        self.pages.iter().position(|page| page.url == url)
    }

    /// Start to load a site, or keep the page that is still there. `size` is
    /// the size that it will have, so that it does not lay itself out twice.
    pub fn load(&mut self, url: &str, size: Size<Pixels>, cx: &mut Context<Self>) {
        self.count += 1;
        let used = self.count;
        if let Some(at) = self.at(url) {
            let page = &mut self.pages[at];
            page.used = used;
            // Its server may be there by now.
            if matches!(page.state, State::Failed(_)) && page.since.elapsed() > AGAIN {
                self.start(at, cx);
            }
            return;
        }
        if !self.passes(cx) {
            if !self.early.iter().any(|(early, _)| early == url) {
                self.early.push((url.to_string(), size));
                let more = self.early.len().saturating_sub(WARM);
                self.early.drain(..more);
                cx.emit(SiteEvent::Changed(url.to_string()));
                cx.notify();
            }
            return;
        }
        let (number, page) = match self.spare.take() {
            Some(spare) => spare,
            None => self.make(),
        };
        page.resize(size);
        self.pages.push(Warm {
            number,
            url: url.to_string(),
            page,
            native: None,
            state: State::Loading,
            painted: false,
            status: None,
            used,
            since: Instant::now(),
            _settle: None,
        });
        while self.pages.len() > WARM {
            let shown = self.shown;
            let oldest = (0..self.pages.len() - 1)
                .filter(|at| Some(self.pages[*at].number) != shown)
                .min_by_key(|at| self.pages[*at].used);
            match oldest {
                Some(at) => drop(self.pages.remove(at)),
                None => break,
            }
        }
        self.start(self.pages.len() - 1, cx);
    }

    fn start(&mut self, at: usize, cx: &mut Context<Self>) {
        let warm = &mut self.pages[at];
        warm.state = State::Loading;
        warm.status = None;
        warm._settle = None;
        let failed = match (address::web(&warm.url), &self.shield) {
            (None, _) => Some("This is not the address of a website".to_string()),
            (Some(url), Shield::Failed(why)) if !address::is_private(&url) => {
                Some(format!("Cannot keep it out of your network: {why}"))
            }
            // `arm` starts it.
            (Some(_), Shield::Coming) => None,
            (Some(url), shield) => {
                if let Shield::Here(rules) = shield {
                    warm.page.protect(rules.clone());
                }
                warm.page.load(&url);
                None
            }
        };
        if let Some(why) = failed {
            warm.state = State::Failed(broken().because(why));
        }
        warm.since = Instant::now();
        let url = warm.url.clone();
        cx.emit(SiteEvent::Changed(url));
        cx.notify();
    }

    fn arm(&mut self, rules: Result<Retained<WKContentRuleList>, String>, cx: &mut Context<Self>) {
        self.shield = match rules {
            Ok(rules) => Shield::Here(rules),
            Err(why) => Shield::Failed(why),
        };
        for at in 0..self.pages.len() {
            self.start(at, cx);
        }
    }

    fn hear(&mut self, number: u64, news: News, cx: &mut Context<Self>) {
        // News of a page that left the pool.
        let Some(at) = self.pages.iter().position(|page| page.number == number) else {
            return;
        };
        let warm = &mut self.pages[at];
        let loading = warm.state == State::Loading;
        let before = warm.state.clone();
        match news {
            News::Status(code) => warm.status = Some(code),
            News::Committed if loading => {
                warm.painted = true;
                warm._settle = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SETTLED).await;
                    let _ = this.update(cx, |this, cx| this.hear(number, News::Settled, cx));
                }));
            }
            News::Committed => {}
            News::Finished | News::Settled if loading => {
                warm._settle = None;
                warm.state = if warm.page.is_blank() {
                    // WebKit shows nothing, and calls that a success, when it
                    // does not like the port.
                    State::Failed(broken().because("WebKit does not open this address"))
                } else {
                    State::Ready {
                        status: warm.status,
                    }
                };
            }
            News::Finished | News::Settled => {}
            News::Failed(why) if loading => {
                warm._settle = None;
                warm.state = State::Failed(broken().because(why).try_again());
            }
            News::Failed(why) => {
                let problem = Problem::new("The page did not open").because(why);
                cx.emit(SiteEvent::Trouble(problem));
            }
            News::Died => {
                warm._settle = None;
                let problem = Problem::new("The website stopped").because("Its process ended");
                warm.state = State::Failed(problem.try_again());
            }
            News::Outside(url) => cx.emit(SiteEvent::Outside(url)),
        }
        if self.pages[at].state != before {
            self.pages[at].since = Instant::now();
            cx.emit(SiteEvent::Changed(self.pages[at].url.clone()));
        }
        cx.notify();
    }

    /// `None` when the site is not loaded, or not any more.
    pub fn state(&self, url: &str) -> Option<&State> {
        let early = || self.early.iter().any(|(early, _)| early == url);
        match self.at(url) {
            Some(at) => Some(&self.pages[at].state),
            None => early().then_some(&State::Loading),
        }
    }

    /// There is something to see, also while the rest loads.
    pub fn is_painted(&self, url: &str) -> bool {
        self.at(url).is_some_and(|at| {
            let page = &self.pages[at];
            page.painted && !matches!(page.state, State::Failed(_))
        })
    }

    /// One page back or forward.
    pub fn step(&self, url: &str, back: bool) {
        if let Some(at) = self.at(url) {
            let edit = if back { Edit::Back } else { Edit::Forward };
            self.pages[at].page.edit(edit);
        }
    }

    /// Scroll a page that does not have the keyboard, by lines of text.
    pub fn scroll(&self, url: &str, lines: f32) {
        if let Some(at) = self.at(url) {
            self.pages[at].page.scroll(lines * 20.);
        }
    }

    /// Whether [`Self::step`] leads somewhere: back, and forward.
    pub fn steps(&self, url: &str) -> (bool, bool) {
        self.at(url)
            .map_or((false, false), |at| self.pages[at].page.steps())
    }

    /// Forget every sign-in and everything else that sites stored. Open pages
    /// go too, because they would write it again.
    pub fn forget(&mut self, done: impl FnOnce() + 'static, cx: &mut Context<Self>) {
        self.pages.clear();
        self.early.clear();
        self.spare = None;
        self.shown = None;
        page::forget(&self.store, done);
        cx.notify();
    }

    /// Where the page is now: the user may have followed a link.
    pub fn address(&self, url: &str) -> Option<String> {
        self.pages[self.at(url)?].page.address()
    }

    pub fn title(&self, url: &str) -> Option<String> {
        self.pages[self.at(url)?].page.title()
    }

    /// The page as an element that fills its parent. Call it while drawing.
    /// `Err` when gpui cannot take the page.
    pub fn view(
        &mut self,
        url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Result<AnyElement, Problem>> {
        let at = self.at(url)?;
        let number = self.pages[at].number;
        let warm = &mut self.pages[at];
        if warm.native.is_none() {
            match warm.page.embed(window, cx) {
                Ok(native) => {
                    native.reserve_action::<PanelKey>();
                    warm.native = Some(native);
                }
                Err(error) => return Some(Err(broken().because(error))),
            }
        }
        let native = warm.native.clone()?;
        if self.shown != Some(number) {
            self.shown = Some(number);
            self.listen();
        }
        Some(Ok(div()
            .key_context(CONTEXT)
            .size_full()
            .child(native)
            .into_any_element()))
    }

    /// No page is on the screen now. It keeps its state, without sound.
    pub fn hide(&mut self) {
        if self.shown.take().is_some() {
            self.listen();
        }
    }

    /// Only the page on the screen may play.
    fn listen(&self) {
        for warm in &self.pages {
            warm.page.quiet(Some(warm.number) != self.shown);
        }
    }

    pub fn reload(&mut self, url: &str, cx: &mut Context<Self>) {
        let Some(at) = self.at(url) else { return };
        let warm = &mut self.pages[at];
        // A page that failed has no address to load again.
        if matches!(warm.state, State::Ready { .. }) && warm.page.reload() {
            warm.state = State::Loading;
            warm.status = None;
            cx.emit(SiteEvent::Changed(url.to_string()));
            cx.notify();
        } else {
            self.start(at, cx);
        }
    }

    /// The colors and the size of the app count for pages too.
    pub fn look(&mut self, dark: bool, zoom: f32) {
        if (self.dark, self.zoom) == (dark, zoom) {
            return;
        }
        (self.dark, self.zoom) = (dark, zoom);
        let spare = self.spare.iter().map(|(_, page)| page);
        for page in self.pages.iter().map(|warm| &warm.page).chain(spare) {
            page.look(dark, zoom);
        }
    }

    /// Of the page on the screen.
    pub fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        let shown = self
            .pages
            .iter()
            .find(|page| Some(page.number) == self.shown)?;
        Some(shown.native.as_ref()?.focus_handle(cx))
    }

    /// Give the keyboard to the page on the screen.
    pub fn focus(&self, window: &mut Window, cx: &mut App) -> bool {
        let handle = self.focus_handle(cx);
        if let Some(handle) = &handle {
            window.focus(handle, cx);
        }
        handle.is_some()
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.focus_handle(cx)
            .is_some_and(|handle| handle.is_focused(window))
    }

    /// Do what a key means in a page, such as copy. `false` when the page does
    /// not have the keyboard or the key is none of these.
    pub fn press(&self, key: &Keystroke, window: &Window, cx: &App) -> bool {
        if !self.is_focused(window, cx) {
            return false;
        }
        let wanted = PAGE_KEYS.iter().find(|(name, _)| {
            Keystroke::parse(name)
                .is_ok_and(|known| known.key == key.key && known.modifiers == key.modifiers)
        });
        let shown = self
            .pages
            .iter()
            .find(|page| Some(page.number) == self.shown);
        match (wanted, shown) {
            (Some((_, edit)), Some(warm)) => {
                warm.page.edit(*edit);
                true
            }
            _ => false,
        }
    }
}

fn broken() -> Problem {
    Problem::new("The website did not load")
}

/// Keep the keys of the panel from the pages, which otherwise see each key
/// first. Call it again after the keymap changed.
pub fn reserve_keys(keymap: &Keymap, cx: &mut App) {
    let context = KeyBindingContextPredicate::parse(CONTEXT).expect("one word is a context");
    let context = std::rc::Rc::new(context);
    let ours = keymap
        .all()
        .filter(|(_, chord, bound)| **bound != Bound::Off && is_ours(chord))
        .map(|(_, chord, _)| chord.to_string().replacen('+', "-", modifiers(chord)));
    let pages = PAGE_KEYS.iter().map(|(name, _)| (*name).to_string());
    let bindings = ours
        .chain(pages)
        .filter_map(|keys| {
            let action = Box::new(PanelKey);
            // A key that gpui does not know cannot reach the page either.
            KeyBinding::load(&keys, action, Some(context.clone()), false, None, cx).ok()
        })
        .collect::<Vec<_>>();
    cx.bind_keys(bindings);
}

fn modifiers(chord: &Chord) -> usize {
    let mods = chord.mods;
    [mods.cmd, mods.ctrl, mods.alt, mods.shift]
        .iter()
        .filter(|held| **held)
        .count()
}

/// Letters, arrows and Tab belong to the page, and so do the Control keys that
/// move the text cursor on a Mac.
fn is_ours(chord: &Chord) -> bool {
    let function = chord
        .key
        .strip_prefix('f')
        .is_some_and(|number| number.parse::<u8>().is_ok());
    chord.mods.cmd || chord.key == "escape" || function || (chord.mods.ctrl && chord.key == "tab")
}
