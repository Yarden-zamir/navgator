//! The whole app: two panes, the footer, and what lies above them.

mod cards;
mod commands;
mod config;
mod create;
mod draw;
mod form;
mod hold;
mod keys;
mod overlay;
pub mod settings;
mod state;
mod tasks;

pub use create::{actions::ActionMenu, CreateSheet};
pub use form::{Form, FormField};
pub use overlay::{Again, Menu, Overlay};
pub use settings::{Page, Section};
pub use state::Saved;
pub use tasks::Run;

use crate::{
    list::{ListEvent, ListPane},
    platform,
    preview::{PreviewEvent, PreviewPane},
    theme::{self, Palette},
    ui::{Metrics, Ui},
};
use config::Edits;
use gpui::{
    prelude::*, Context, Entity, FocusHandle, Focusable, Pixels, ScrollHandle, Subscription, Task,
    WeakEntity, Window,
};
use hold::Hold;
use navgator_core::{
    config::Config,
    host::{Change, Host},
    item::{Item, ItemId},
    plugin::{Action, Effect, Event, Step, Suggestion},
    problem::Problem,
    remote::{self, Reply},
    theme as core_theme,
    world::Place,
};
use settings::SettingsEvent;
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

const FADE: Duration = Duration::from_millis(90);
/// Scans bring many small changes. Draw at most this often for them.
const BREATH: Duration = Duration::from_millis(60);
/// Look for changes when the panel shows and the last look is older, in
/// seconds.
const STALE: i64 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneId {
    List,
    Preview,
}

/// Who asked waits for this. Dropping it means that the user did not choose.
pub type Answer = Box<dyn FnOnce(Reply) + Send>;

/// What the rest of the system asks of the app.
pub enum Request {
    Show,
    Toggle,
    /// The actions of this path, or of the selected item.
    Actions(Option<String>),
    /// The ways to create something, or one of them by its id.
    Create {
        recipe: Option<String>,
        near: Option<String>,
    },
    Settings,
    /// Let the user choose, starting with this search.
    Pick {
        text: String,
        answer: Answer,
    },
    /// Open an item as Enter does.
    Open {
        id: ItemId,
        answer: Answer,
    },
    Quit,
}

impl Request {
    /// `answer` goes with the requests that wait for the user or for a result.
    /// The others are answered at once.
    pub fn from_remote(request: remote::Request, answer: Answer) -> Self {
        use remote::Request as Remote;
        let request = match request {
            Remote::Pick { query } => {
                return Self::Pick {
                    text: query,
                    answer,
                }
            }
            Remote::Open { id } => return Self::Open { id, answer },
            Remote::Show => Self::Show,
            Remote::Toggle => Self::Toggle,
            Remote::Settings => Self::Settings,
            Remote::Actions { path } => Self::Actions(path),
            Remote::Create { recipe, path } => Self::Create { recipe, near: path },
            Remote::Quit => Self::Quit,
        };
        answer(Reply::Opened);
        request
    }
}

/// What happened outside the main thread.
enum News {
    Changed(Change),
    Step(u64, Event<Step>),
    Performed(u64, Result<String, Problem>),
    Suggested(u64, Vec<Suggestion>),
}

pub struct Toast {
    pub text: String,
    /// Click it to read the rest.
    pub problem: Option<Problem>,
    /// The item that the problem is about.
    about: Option<Arc<Item>>,
    id: u64,
}

pub struct Shell {
    host: Arc<Host>,
    config: Arc<Config>,
    pub list: Entity<ListPane>,
    pub preview: Entity<PreviewPane>,
    pub pane: PaneId,
    pub overlay: Option<Overlay>,
    pub toast: Option<Toast>,
    pub visible: bool,
    pub closing: bool,
    /// The preview takes the whole width.
    pub wide: bool,
    /// The actions of what Enter opens, best first.
    pub actions: Vec<Action>,
    /// What Enter opens.
    pub target: Option<Arc<Item>>,
    pub saved: Saved,
    pub themes: settings::Themes,
    /// Every change of a setting, to take it back.
    edits: Edits,
    /// The settings, while a dialog that they opened is above them.
    behind: Option<Entity<Page>>,
    root: FocusHandle,
    news: UnboundedSender<News>,
    hold: Hold,
    runs: BTreeMap<u64, Run>,
    picking: Option<Answer>,
    counter: u64,
    looked: i64,
    /// The last width of the window, for the drag of the line.
    page: Pixels,
    overlay_scroll: ScrollHandle,
    /// The chosen theme that is not there, as the user knows by now.
    lost_theme: Option<String>,
    _live: Option<Task<()>>,
    _settings: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(host: Arc<Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (news, incoming) = unbounded_channel();
        let send = news.clone();
        // A closed channel means that the window is gone.
        host.on_change(move |change| {
            let _ = send.send(News::Changed(change.clone()));
        });
        let list = cx.new(|cx| ListPane::new(Arc::clone(&host), window, cx));
        let preview = cx.new(|cx| PreviewPane::new(Arc::clone(&host), window, cx));
        let this = cx.weak_entity();
        Ui::on_run(cx, move |does, window, cx| {
            // Without the shell, nobody can do anything.
            let _ = this.update(cx, |shell, cx| shell.run(does, window, cx));
        });
        let subscriptions = vec![
            cx.subscribe_in(&list, window, Self::on_list),
            cx.subscribe_in(&preview, window, Self::on_preview),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.visible {
                    this.blurred(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |this, _, cx| this.apply_look(cx)),
            Self::intercept_keys(&cx.weak_entity(), window, cx),
        ];
        Self::listen(incoming, window, cx);
        let (saved, trouble) = Saved::load(&host);
        let mut this = Self {
            config: host.config(),
            list,
            preview,
            pane: PaneId::List,
            overlay: None,
            toast: None,
            visible: false,
            closing: false,
            wide: false,
            actions: Vec::new(),
            target: None,
            saved,
            themes: settings::Themes::default(),
            edits: Edits::new(Arc::clone(&host)),
            behind: None,
            root: cx.focus_handle(),
            news,
            hold: Hold::default(),
            runs: BTreeMap::new(),
            picking: None,
            counter: 0,
            looked: host.world().now(),
            page: gpui::px(0.),
            overlay_scroll: ScrollHandle::new(),
            lost_theme: None,
            _live: None,
            _settings: None,
            _subscriptions: subscriptions,
            host,
        };
        if let Some(problem) = trouble {
            this.trouble(problem, window, cx);
        }
        this.use_config(window, cx);
        this.list.update(cx, |list, cx| list.refresh(cx));
        this
    }

    fn next_id(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    /// Bring what happened elsewhere to the main thread.
    fn listen(mut incoming: UnboundedReceiver<News>, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = incoming.recv().await {
                let mut all = vec![first];
                while let Ok(more) = incoming.try_recv() {
                    all.push(more);
                }
                let quiet = all
                    .iter()
                    .all(|news| matches!(news, News::Changed(Change::Catalog)));
                let updated = this.update_in(cx, |this, window, cx| {
                    let changed = |change: &Change| {
                        all.iter()
                            .any(|news| matches!(news, News::Changed(have) if have == change))
                    };
                    if changed(&Change::Config) || changed(&Change::Themes) {
                        this.use_config(window, cx);
                    }
                    if changed(&Change::Plugins) {
                        this.ask_plugins_again(window, cx);
                    }
                    if changed(&Change::Catalog) || changed(&Change::Config) {
                        this.list.update(cx, |list, cx| list.refresh(cx));
                    }
                    if let Some(page) = this.settings() {
                        let (themes, plugins) = (this.themes.clone(), changed(&Change::Plugins));
                        page.update(cx, |page, cx| page.news(themes, plugins, cx));
                    }
                    for news in all {
                        this.on_news(news, window, cx);
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
                if quiet {
                    cx.background_executor().timer(BREATH).await;
                }
            }
        })
        .detach();
    }

    fn on_news(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        match news {
            News::Changed(Change::Trouble(problem)) => self.trouble(problem, window, cx),
            News::Changed(_) => {}
            News::Step(run, event) => self.on_step(run, event, window, cx),
            News::Performed(run, result) => self.on_performed(run, result, window, cx),
            News::Suggested(turn, suggestions) => match &mut self.overlay {
                Some(Overlay::Form(form)) => form.suggested(turn, suggestions),
                Some(Overlay::Create(sheet)) => sheet.suggested(turn, suggestions),
                _ => {}
            },
        }
    }

    // ---------------------------------------------------------------- look

    fn use_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.config = self.host.config();
        self.read_themes(window, cx);
        let list = self.config.list;
        self.list.update(cx, |view, _| {
            view.ask.sort = list.sort;
            view.ask.group = list.group;
        });
        if let Err(problem) = platform::set_hotkey(&self.config.app.hotkey) {
            self.trouble(problem, window, cx);
        }
        self.apply_look(cx);
    }

    /// The built-in themes and those of the user, which are files in the config
    /// folder. The name of the file is the id.
    fn read_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut themes = settings::Themes {
            all: core_theme::builtin(),
            broken: Vec::new(),
        };
        let world = self.host.world();
        let names = world
            .list(Place::Config, "themes")
            .unwrap_or_else(|problem| {
                themes.broken.push(("themes".to_string(), problem));
                Vec::new()
            });
        for id in names.iter().filter_map(|name| name.strip_suffix(".toml")) {
            let read = world.read(Place::Config, &format!("themes/{id}.toml"));
            match read.and_then(|text| core_theme::parse(&text.unwrap_or_default())) {
                Ok(mut theme) => {
                    theme.id = id.to_string();
                    // A file with the name of a built-in theme replaces it.
                    themes.all.retain(|have| have.id != theme.id);
                    themes.all.push(theme);
                }
                Err(problem) => themes.broken.push((id.to_string(), problem)),
            }
        }
        let id = &self.config.look.theme;
        let there = themes
            .all
            .iter()
            .any(|theme| theme.id.eq_ignore_ascii_case(id));
        let problem = (!there).then(|| {
            let broken = themes.broken.iter().find(|(broken, _)| broken == id);
            broken.map_or_else(
                || {
                    Problem::new(format!("There is no theme {id:?}")).because(format!(
                        "It is not built in, and themes/{id}.toml is not in the config folder."
                    ))
                },
                |(_, problem)| problem.clone(),
            )
        });
        // Say it once, not with each change of another setting.
        let known = self.themes.all.iter().any(|theme| theme.id == *id);
        let said = self.lost_theme.as_ref() == Some(id) && !known;
        self.lost_theme = problem.is_some().then(|| id.clone());
        let all = themes.all.clone();
        self.themes = themes;
        self.list.update(cx, |list, _| list.themes = all);
        if let Some(problem) = problem.filter(|_| !said) {
            self.trouble(problem, window, cx);
        }
    }

    /// The open settings, also behind a dialog.
    fn settings(&self) -> Option<Entity<Page>> {
        match &self.overlay {
            Some(Overlay::Settings(page)) => Some(page.clone()),
            _ => self.behind.clone(),
        }
    }

    /// Nobody presses the new key any more. The key from everywhere sleeps
    /// while it is recorded, and must not sleep on.
    pub(super) fn stop_recording(&self, cx: &mut Context<Self>) {
        if let Some(page) = self.settings() {
            page.update(cx, |page, cx| {
                page.stop_recording();
                cx.notify();
            });
        }
    }

    pub fn open_settings(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.settings().unwrap_or_else(|| {
            let (host, edits) = (Arc::clone(&self.host), self.edits.clone());
            let (themes, zoom) = (self.themes.clone(), self.saved.zoom);
            let page = cx.new(|cx| Page::new(host, edits, themes, zoom, window, cx));
            self._settings = Some(
                cx.subscribe_in(&page, window, |this, _, event, window, cx| {
                    match event.clone() {
                        SettingsEvent::Do(effect) => this.perform(effect, window, cx),
                        SettingsEvent::Say(text) => this.say(text, window, cx),
                    }
                }),
            );
            page
        });
        page.update(cx, |page, cx| page.open(section, window, cx));
        self.show_overlay(Overlay::Settings(page), window, cx);
    }

    /// Another plugin may do other things with the selected item.
    fn ask_plugins_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.target = None;
        self.preview
            .update(cx, |preview, cx| preview.show(None, window, cx));
        self.selected(window, cx);
    }

    /// Install the theme that the user looks at in the menu, else the chosen
    /// one.
    pub fn apply_look(&mut self, cx: &mut Context<Self>) {
        let look = &self.config.look;
        let name = match &self.overlay {
            Some(Overlay::Themes(at)) => &self.themes.all[*at].id,
            _ => &look.theme,
        };
        let dark = theme::is_dark(look.mode, cx);
        let palette = Palette::new(&core_theme::resolve(name, &self.themes.all), dark);
        let size = Metrics::new(look.density);
        let rem = look.size * self.saved.zoom;
        let ui = Ui::get(cx);
        let keymap = self.config.keymap().unwrap_or_default();
        let new_palette = palette != ui.palette;
        if new_palette {
            palette.install(cx);
        }
        Ui::change(cx, |ui| {
            ui.palette = palette;
            ui.size = size;
            ui.rem = rem;
            ui.keymap = Arc::new(keymap);
        });
    }

    // --------------------------------------------------------------- panes

    fn on_list(
        &mut self,
        _: &Entity<ListPane>,
        event: &ListEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ListEvent::Selected => self.selected(window, cx),
            ListEvent::Searched => self.search_beyond(window, cx),
            ListEvent::Open => self.open(window, cx),
            ListEvent::Actions => self.show_actions(window, cx),
            ListEvent::Focus => self.focus(PaneId::List, window, cx),
        }
    }

    fn on_preview(
        &mut self,
        _: &Entity<PreviewPane>,
        event: &PreviewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PreviewEvent::Focus => self.focus(PaneId::Preview, window, cx),
            PreviewEvent::Go(id) => {
                let id = id.clone();
                self.go(id, window, cx);
            }
            PreviewEvent::Url(url) => self.perform(Effect::OpenUrl(url.clone()), window, cx),
            PreviewEvent::Run(action, item) => {
                self.start((**action).clone(), Some(Arc::clone(item)), window, cx);
            }
            PreviewEvent::Say(text) => self.say(text.clone(), window, cx),
            PreviewEvent::Trouble(problem, about) => {
                self.trouble_with(problem.clone(), about.clone(), window, cx);
            }
        }
    }

    /// Select an item, also when the search hides it.
    fn go(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.set_search("", window, cx);
        self.list.update(cx, |list, cx| list.want(id, cx));
    }

    /// Another item is selected.
    fn selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.list.read(cx);
        let item = list.item().map(|item| Arc::new(item.clone()));
        let target = list.target().map(|item| Arc::new(item.clone()));
        if target != self.target {
            self.actions = target
                .as_ref()
                .map(|item| self.host.actions(item))
                .unwrap_or_default();
            self.target = target;
            let actions = self.actions.clone();
            let target = self.target.clone();
            self.list.update(cx, |list, _| {
                list.actions = actions;
                list.acting = target;
            });
        }
        self.preview
            .update(cx, |preview, cx| preview.show(item, window, cx));
        cx.notify();
    }

    pub fn focus(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if pane == PaneId::List {
            self.wide = false;
        }
        self.pane = pane;
        self.mark_panes(cx);
        self.apply_focus(window, cx);
        cx.notify();
    }

    /// Each pane shows whether it has the keyboard. The settings lie beside the
    /// list, and then none of them has it.
    fn mark_panes(&self, cx: &mut Context<Self>) {
        let free = !matches!(self.overlay, Some(Overlay::Settings(_)));
        let list = free && self.pane == PaneId::List;
        let preview = free && self.pane == PaneId::Preview;
        self.list.update(cx, |view, cx| {
            if view.focused != list {
                view.focused = list;
                cx.notify();
            }
        });
        self.preview.update(cx, |view, cx| {
            if view.focused != preview {
                view.focused = preview;
                cx.notify();
            }
        });
    }

    /// Give the keyboard to the widget that the current state needs.
    fn apply_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let input = match &self.overlay {
            Some(Overlay::Form(form)) => form.input(),
            Some(Overlay::Create(sheet)) => sheet.input(),
            Some(Overlay::Actions(menu)) => menu.input(),
            Some(Overlay::Settings(page)) => {
                return page.update(cx, |page, cx| page.focus(window, cx));
            }
            Some(_) => None,
            None if self.pane == PaneId::List => {
                let list = self.list.read(cx);
                Some(match list.editing() {
                    Some(edit) => edit.input.clone(),
                    None => list.search.read(cx).input.clone(),
                })
            }
            None => {
                let handle = self.preview.focus_handle(cx);
                // It may be on something inside, such as a website.
                if !handle.contains_focused(window, cx) {
                    window.focus(&handle, cx);
                }
                return;
            }
        };
        match input {
            Some(input) => input.update(cx, |input, cx| input.focus(window, cx)),
            None => window.focus(&self.root, cx),
        }
    }

    /// A click on a button or on the page takes the keyboard from the field
    /// that should have it. Give it back once the click is done.
    fn keep_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let this: WeakEntity<Self> = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                if this.root.is_focused(window) {
                    this.apply_focus(window, cx);
                }
            });
        });
    }

    pub fn set_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.list.read(cx).search.clone();
        search.update(cx, |search, cx| search.set_text(text, window, cx));
    }

    /// Ask the sources for more when the lists hold little that fits.
    fn search_beyond(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const ENOUGH: usize = 8;
        const SHORTEST: usize = 3;
        let ask = self.list.read(cx).ask.text.clone();
        let words = navgator_core::query::Query::parse(&ask)
            .words()
            .collect::<Vec<_>>()
            .join(" ");
        self._live = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |this, cx| {
                let few = this.list.read(cx).view.found < ENOUGH;
                let text = if few && words.chars().count() >= SHORTEST {
                    words
                } else {
                    String::new()
                };
                this.host.search(&text);
                this.list.update(cx, |list, cx| list.refresh(cx));
            });
        }));
    }

    // --------------------------------------------------- show, hide, toast

    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.closing = false;
        self.visible = true;
        cx.set_reduce_motion(platform::reduce_motion());
        platform::bring_up(window, cx);
        self.list.update(cx, |list, cx| list.resume(cx));
        // The hotkey itself holds a modifier; that one shows no keys.
        self.hold.start(window.modifiers());
        self.apply_focus(window, cx);
        self.preview
            .update(cx, |preview, cx| preview.visible(true, cx));
        let now = self.host.world().now();
        if now - self.looked > STALE {
            self.looked = now;
            self.host.refresh(&[]);
        }
        cx.notify();
    }

    /// Fade out, then hide the panel. `reset` starts the next time with an
    /// empty search.
    pub fn dismiss(&mut self, reset: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.stop_recording(cx);
        // Without a choice, the shell that waits gets no path.
        self.picking = None;
        self.unhold(cx);
        let wait = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            self.closing = true;
            FADE
        };
        self.preview
            .update(cx, |preview, cx| preview.visible(false, cx));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // The hotkey during the fade shows the panel again.
                if this.visible {
                    return;
                }
                platform::hide(window);
                this.closing = false;
                if reset {
                    this.reset(window, cx);
                }
                cx.notify();
                if platform::ALWAYS_THERE {
                    this.show(window, cx);
                }
            });
        })
        .detach();
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toast = None;
        self.wide = false;
        self.set_search("", window, cx);
        self.list.update(cx, |list, cx| list.to_top(cx));
        self.focus(PaneId::List, window, cx);
    }

    /// Another window took the keyboard. The panel stays while it holds work
    /// that would be lost from sight.
    fn blurred(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unhold(cx);
        self.stop_recording(cx);
        let work = matches!(
            self.overlay,
            Some(
                Overlay::Form(_) | Overlay::Create(_) | Overlay::Progress(_) | Overlay::Settings(_)
            )
        ) || matches!(
            &self.overlay,
            Some(Overlay::Actions(menu)) if menu.editor.is_some()
        ) || self.list.read(cx).editing().is_some();
        if self.config.app.hide_on_blur && !work {
            self.dismiss(false, window, cx);
        }
    }

    pub fn say(&mut self, text: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.set_toast(text.into(), None, None, window, cx);
    }

    /// Something in the background failed that is about no item.
    pub fn trouble(&mut self, problem: Problem, window: &mut Window, cx: &mut Context<Self>) {
        self.trouble_with(problem, None, window, cx);
    }

    /// Something failed for this item.
    pub(super) fn trouble_with(
        &mut self,
        problem: Problem,
        about: Option<Arc<Item>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_toast(problem.title.clone(), Some(problem), about, window, cx);
    }

    /// Go to what the message is about.
    pub fn read_toast(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let toast = self.toast.take();
        let found = toast.and_then(|toast| Some((toast.problem?, toast.about)));
        match found {
            // Nothing that the user works on goes away for it.
            Some((problem, about)) if self.overlay.is_none() => {
                self.show_overlay(Overlay::Problem(problem, about, Again::No), window, cx);
            }
            _ => cx.notify(),
        }
    }

    fn set_toast(
        &mut self,
        text: String,
        problem: Option<Problem>,
        about: Option<Arc<Item>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_id();
        let seconds = if problem.is_some() { 10 } else { 3 };
        self.toast = Some(Toast {
            text,
            problem,
            about,
            id,
        });
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(seconds))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|toast| toast.id == id) {
                    this.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
