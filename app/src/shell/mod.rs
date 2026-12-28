//! The whole app: two panes, the footer, and what lies above them.

mod cards;
mod commands;
mod config;
mod context;
mod create;
mod draw;
mod form;
mod hold;
mod keys;
mod make;
mod many;
mod overlay;
pub mod settings;
mod state;
mod tasks;

pub use create::{actions::ActionMenu, CreateSheet};
pub use form::Form;
pub use overlay::{Again, Menu, Overlay};
pub use settings::{Page, Section};
pub use state::Saved;
pub use tasks::Run;

use crate::{
    choice::Pick,
    list::{ListEvent, ListPane},
    platform,
    preview::{
        rows::{instead, Moved},
        Agreed, PreviewEvent, PreviewPane,
    },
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
    host::{layout::Level, Change, Host},
    item::{flag, Item, ItemId},
    plugin::{Action, Effect, Event, Step, Suggestion},
    problem::Problem,
    query::{Query, Term, Test},
    remote::{self, Reply},
    theme as core_theme, user,
    world::Place,
};
use settings::SettingsEvent;
use std::{collections::BTreeMap, rc::Rc, sync::Arc, time::Duration};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

const FADE: Duration = Duration::from_millis(90);
/// Scans bring many small changes. Draw at most this often for them.
const BREATH: Duration = Duration::from_millis(60);
/// Wait this long for a scan to bring a new item.
const PATIENCE: Duration = Duration::from_secs(4);
/// Nobody reads the actions of a new selection and presses a key before that.
const SETTLED: Duration = Duration::from_millis(300);
/// A shell waits this long at most for what the plugins look up.
const LEARNS: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneId {
    List,
    Preview,
    /// The lower row of previews.
    Below,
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
    /// Create something, starting with this text, and answer with its path.
    Make {
        text: String,
        near: Option<String>,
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
            Remote::Make { text, path } => {
                return Self::Make {
                    text,
                    near: path,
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
    /// The plugins know what they can do with the item that a shell opens.
    Learned(u64),
    Step(u64, Event<Step>),
    Performed(u64, Result<String, Problem>),
    Suggested(u64, Vec<Suggestion>),
}

/// Where a click on a message leads.
pub enum Lead {
    Nowhere,
    /// To the reason and the ways out. The item is what it is about.
    Problem(Problem, Option<Arc<Item>>, Again),
    Item(ItemId),
    /// The rows of previews changed for some items, and these are the other
    /// choices.
    Moved(Moved, Arc<Item>),
    /// To the next step of an action that ended while the user was busy.
    Start(Action, Option<Arc<Item>>),
}

pub struct Toast {
    pub text: String,
    pub lead: Lead,
    id: u64,
}

pub struct Shell {
    host: Arc<Host>,
    config: Arc<Config>,
    pub list: Entity<ListPane>,
    pub preview: Entity<PreviewPane>,
    /// The lower row of previews. It shows only when it has some.
    pub below: Entity<PreviewPane>,
    pub pane: PaneId,
    pub overlay: Option<Overlay>,
    pub toast: Option<Toast>,
    pub visible: bool,
    pub closing: bool,
    /// The preview takes the whole width.
    pub wide: bool,
    /// The user drags a line between two panes.
    sizing: bool,
    /// The actions of what Enter opens, best first.
    pub actions: Vec<Action>,
    /// All selected items, when they are more than one, and what each of them
    /// can do.
    pub many: Vec<Arc<Item>>,
    pub common: Vec<Action>,
    batches: BTreeMap<u64, many::Batch>,
    /// What shells asked to open, until the plugins know what fits.
    opening: BTreeMap<u64, (Arc<Item>, Answer)>,
    /// What starts next goes on with what a shell waits for.
    handed_over: bool,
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
    making: Option<make::Making>,
    /// The app ends as soon as its runs have.
    quitting: bool,
    /// The user had time to read the actions of the selected item. From then
    /// on, new ones go to the end.
    settled: bool,
    counter: u64,
    /// The last width of the window, for the drag of the line.
    page: Pixels,
    pub overlay_scroll: ScrollHandle,
    /// The chosen theme that is not there, as the user knows by now.
    lost_theme: Option<String>,
    _settle: Option<Task<()>>,
    _live: Option<Task<()>>,
    /// The live search goes on when the panel shows.
    live_later: bool,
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
        let agreed = Agreed::default();
        let [preview, below] = [false, true].map(|below| {
            let (host, agreed) = (Arc::clone(&host), Rc::clone(&agreed));
            cx.new(|cx| PreviewPane::new(host, below, agreed, window, cx))
        });
        let this = cx.weak_entity();
        Ui::on_run(cx, move |does, window, cx| {
            // Without the shell, nobody can do anything.
            let _ = this.update(cx, |shell, cx| shell.run(does, window, cx));
        });
        let subscriptions = vec![
            cx.subscribe_in(&list, window, Self::on_list),
            cx.subscribe_in(&preview, window, Self::on_preview),
            cx.subscribe_in(&below, window, Self::on_preview),
            // The numbers of the lower tabs go on where the upper ones end.
            cx.observe(&preview, |this, preview, cx| {
                let first = preview.read(cx).shown().len();
                this.below.update(cx, |below, cx| {
                    if std::mem::replace(&mut below.first, first) != first {
                        cx.notify();
                    }
                });
                if preview.read(cx).dragging {
                    cx.notify();
                }
            }),
            // It comes and goes with what it has to show.
            cx.observe_in(&below, window, |this, _, window, cx| {
                if this.pane == PaneId::Below && !this.has_below(cx) {
                    this.focus(PaneId::Preview, window, cx);
                }
                cx.notify();
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.visible {
                    this.blurred(window, cx);
                }
            }),
            // The end of the session of the user, which asks nobody.
            cx.on_app_quit(|this, cx| {
                this.stop_all();
                // gpui gives this a fifth of a second.
                cx.background_executor().timer(Duration::from_millis(150))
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
            below,
            pane: PaneId::List,
            overlay: None,
            toast: None,
            visible: false,
            closing: false,
            wide: false,
            sizing: false,
            actions: Vec::new(),
            many: Vec::new(),
            common: Vec::new(),
            batches: BTreeMap::new(),
            opening: BTreeMap::new(),
            handed_over: false,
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
            making: None,
            quitting: false,
            settled: false,
            counter: 0,
            page: gpui::px(0.),
            overlay_scroll: ScrollHandle::new(),
            lost_theme: None,
            _settle: None,
            _live: None,
            live_later: false,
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
                        let before = Arc::clone(&this.config);
                        this.use_config(window, cx);
                        if before.actions != this.config.actions {
                            this.end_old_questions(window, cx);
                        }
                    }
                    if changed(&Change::Plugins) {
                        this.ask_plugins_again(window, cx);
                    } else if changed(&Change::Config) {
                        // It can hide an action, or put another one first.
                        this.forget_actions();
                        this.selected(window, cx);
                        this.refresh_action_menu(cx);
                    }
                    if changed(&Change::Actions) {
                        this.more_actions(cx);
                    }
                    if changed(&Change::Catalog) || changed(&Change::Config) {
                        this.list.update(cx, |list, cx| list.refresh(cx));
                    }
                    if let Some(page) = this.settings() {
                        let plugins = changed(&Change::Plugins) || changed(&Change::Actions);
                        let themes = this.themes.clone();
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

    /// The own actions are others now. What is open about one says what it did
    /// before, and a yes would be for something else.
    fn end_old_questions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let own = |action: &Action| action.plugin == user::ID;
        let old = match &self.overlay {
            Some(Overlay::Confirm(action, ..)) => own(action),
            Some(Overlay::Many(jobs)) => jobs.iter().any(|(action, _)| own(action)),
            Some(Overlay::Menu(menu)) => menu
                .choices
                .iter()
                .any(|choice| matches!(&choice.pick, Pick::Run(action, _) if own(action))),
            _ => false,
        };
        if old {
            if let Some(Overlay::Menu(menu)) = &mut self.overlay {
                // Else this only empties its search.
                menu.text.clear();
            }
            self.go_back(window, cx);
            self.say("Your actions changed, so look again", window, cx);
        }
    }

    fn on_news(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        match news {
            News::Changed(Change::Trouble(problem)) => self.trouble(problem, window, cx),
            News::Changed(_) => {}
            News::Learned(id) => self.open_learned(id, window, cx),
            News::Step(run, event) => self.on_step(run, event, window, cx),
            News::Performed(run, result) => self.on_performed(run, result, window, cx),
            News::Suggested(turn, suggestions) => {
                if let Some(form) = self.form() {
                    form.suggested(turn, suggestions);
                }
            }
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
                        SettingsEvent::Go(id) => {
                            this.close(window, cx);
                            this.go(id, window, cx);
                        }
                    }
                }),
            );
            page
        });
        let target = self.target.clone();
        page.update(cx, |page, cx| {
            page.item = target;
            page.open(section, window, cx);
        });
        self.show_overlay(Overlay::Settings(page), window, cx);
    }

    /// Another plugin may do other things with the selected item.
    fn ask_plugins_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_actions();
        for preview in [self.preview.clone(), self.below.clone()] {
            preview.update(cx, |preview, cx| preview.show(None, window, cx));
        }
        self.selected(window, cx);
    }

    /// Ask for the actions of the selection again.
    fn forget_actions(&mut self) {
        self.target = None;
        self.many.clear();
        self.common.clear();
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
            ListEvent::Menu(spot, place) => self.show_context(spot, Some(*place), window, cx),
        }
    }

    fn on_preview(
        &mut self,
        from: &Entity<PreviewPane>,
        event: &PreviewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PreviewEvent::Focus if *from == self.below => self.focus(PaneId::Below, window, cx),
            PreviewEvent::Focus => self.focus(PaneId::Preview, window, cx),
            // The rows are one path: the list, the upper row, the lower row.
            PreviewEvent::Beyond(by) => match (*from == self.below, *by > 0) {
                (false, true) if self.has_below(cx) => self.focus(PaneId::Below, window, cx),
                (false, false) => self.focus(PaneId::List, window, cx),
                (true, false) if self.skips_upper(cx) => self.focus(PaneId::List, window, cx),
                (true, false) => self.focus(PaneId::Preview, window, cx),
                _ => {}
            },
            PreviewEvent::Moved(moved, said) => {
                if let Some(item) = from.read(cx).item.clone() {
                    let lead = Lead::Moved(moved.clone(), item);
                    self.set_toast(format!("{said} for"), lead, window, cx);
                }
            }
            PreviewEvent::Rows => {
                // What it offers is about the rows from before.
                let old =
                    matches!(&self.toast, Some(toast) if matches!(toast.lead, Lead::Moved(..)));
                self.toast.take_if(|_| old);
                let other = match *from == self.below {
                    true => self.preview.clone(),
                    false => self.below.clone(),
                };
                other.update(cx, |other, cx| other.refresh_tabs(cx));
                cx.notify();
            }
            PreviewEvent::Menu(spot, place) => self.show_context(spot, Some(*place), window, cx),
            PreviewEvent::Open => self.open_shown(window, cx),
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

    /// Select an item, also when the search hides it. One that a scan has yet to
    /// bring gets a few seconds.
    fn go(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.set_search("", window, cx);
        self.list.update(cx, |list, cx| list.want(id.clone(), cx));
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(PATIENCE).await;
            let waits = this.update_in(cx, |this, window, cx| {
                let gone = this.list.update(cx, |list, cx| list.give_up(&id, cx));
                if gone {
                    this.say("No source of the list brings it", window, cx);
                }
                let list = this.list.read(cx);
                list.waiting() == Some(&id) && list.item().is_none()
            });
            // It came, the user went on, or the window is gone.
            if !waits.unwrap_or(false) {
                return;
            }
        })
        .detach();
    }

    /// Another item is selected.
    fn selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Its news comes first, because the actions are for what it is now.
        self.below.update(cx, |below, _| below.renew_pinned());
        let list = self.list.read(cx);
        let item = list.item().map(|item| Arc::new(item.clone()));
        let pinned = self.about_pinned(cx);
        let (target, many) = match pinned {
            Some(pinned) => (Some(pinned), Vec::new()),
            None => (
                list.target().map(|item| Arc::new(item.clone())),
                list.targets().into_iter().map(Arc::new).collect::<Vec<_>>(),
            ),
        };
        if many != self.many {
            self.common = self.common_actions(&many);
            for item in &many {
                self.host.learn(item);
            }
            self.many = many;
            self.settle_soon(cx);
        }
        if target != self.target {
            if let Some(item) = &target {
                self.host.learn(item);
            }
            self.settle_soon(cx);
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
        for preview in [self.preview.clone(), self.below.clone()] {
            preview.update(cx, |preview, cx| preview.show(item.clone(), window, cx));
        }
        cx.notify();
    }

    fn pinned<'a>(&self, cx: &'a gpui::App) -> Option<&'a Arc<Item>> {
        self.below.read(cx).pinned()
    }

    /// The pinned item, while the keyboard is in its preview. Commands are for
    /// it then and not for the selected one.
    fn about_pinned(&self, cx: &gpui::App) -> Option<Arc<Item>> {
        let pinned = self.pinned(cx).filter(|_| self.pane == PaneId::Below);
        pinned.cloned()
    }

    /// The item that a command is for.
    fn about(&self, cx: &gpui::App) -> Option<Arc<Item>> {
        let selected = || self.list.read(cx).item().map(|item| Arc::new(item.clone()));
        self.about_pinned(cx).or_else(selected)
    }

    /// All previews of the item are in the lower row.
    fn skips_upper(&self, cx: &gpui::App) -> bool {
        self.has_below(cx) && self.preview.read(cx).is_bare()
    }

    fn settle_soon(&mut self, cx: &mut Context<Self>) {
        self.settled = false;
        self._settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            let _ = this.update(cx, |this, _| this.settled = true);
        }));
    }

    /// A plugin knows more about an item now. Nothing moves away from under the
    /// hand of the user: what they saw already keeps its place.
    fn more_actions(&mut self, cx: &mut Context<Self>) {
        let settled = self.settled;
        let add = |have: &mut Vec<Action>, now: Vec<Action>| {
            if !settled {
                *have = now;
                return;
            }
            for one in now {
                let same = |old: &Action| (&old.plugin, &old.id) == (&one.plugin, &one.id);
                if !have.iter().any(same) {
                    have.push(one);
                }
            }
        };
        let common = self.common_actions(&self.many);
        add(&mut self.common, common);
        if let Some(target) = &self.target {
            let now = self.host.actions(target);
            add(&mut self.actions, now);
            let actions = self.actions.clone();
            self.list.update(cx, |list, cx| {
                list.actions = actions;
                list.find_again(cx);
            });
        }
        self.more_in_action_menu(settled, cx);
    }

    pub fn focus(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if pane == PaneId::List {
            self.wide = false;
        }
        let before = self.about_pinned(cx);
        self.pane = match pane {
            PaneId::Preview if self.skips_upper(cx) => PaneId::Below,
            pane => pane,
        };
        if self.about_pinned(cx) != before {
            self.selected(window, cx);
        }
        self.mark_panes(cx);
        self.apply_focus(window, cx);
        cx.notify();
    }

    /// Each pane shows whether it has the keyboard. The settings lie beside the
    /// list, and then none of them has it.
    fn mark_panes(&self, cx: &mut Context<Self>) {
        let free = !matches!(self.overlay, Some(Overlay::Settings(_)));
        let list = free && self.pane == PaneId::List;
        self.list.update(cx, |view, cx| {
            if view.focused != list {
                view.focused = list;
                cx.notify();
            }
        });
        for (id, preview) in [
            (PaneId::Preview, &self.preview),
            (PaneId::Below, &self.below),
        ] {
            let focused = free && self.pane == id;
            preview.update(cx, |view, cx| view.set_focused(focused, cx));
        }
    }

    /// The row of previews with this name, else the upper one.
    pub(super) fn preview_of(&self, pane: PaneId) -> &Entity<PreviewPane> {
        match pane {
            PaneId::Below => &self.below,
            _ => &self.preview,
        }
    }

    /// The lower row is on the screen.
    pub(super) fn has_below(&self, cx: &gpui::App) -> bool {
        self.below.read(cx).has_tabs()
    }

    /// Give the keyboard to the widget that the current state needs.
    fn apply_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let input = match &self.overlay {
            Some(Overlay::Form(form)) => form.input(),
            Some(Overlay::Create(sheet)) => sheet.input(),
            Some(Overlay::Actions(menu)) => menu.input(cx),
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
                let handle = self.preview_of(self.pane).focus_handle(cx);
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
        self.list
            .update(cx, |list, cx| list.set_search(text, window, cx));
    }

    /// Ask the sources for more when the lists hold little that fits.
    fn search_beyond(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const ENOUGH: usize = 8;
        const SHORTEST: usize = 3;
        let text = self.list.read(cx).ask.text.clone();
        if !self.visible {
            // What was found goes with the search. The rest waits for the user.
            if text.is_empty() {
                self.host.search("");
            }
            self.live_later = !text.is_empty();
            return;
        }
        let query = Query::parse(&text);
        let letters = query.words().collect::<Vec<_>>().join(" ").chars().count();
        // An owner is enough: the sources know what else they have.
        let owner = |term: &Term| !term.not && matches!(term.test, Test::Below(_));
        let asks = letters >= SHORTEST || query.terms.iter().any(owner);
        // Checkouts that nobody used for long get their look when the user asks
        // for changes. Nothing on GitHub has any, so the rest stays out of it.
        let changes = query.terms.into_iter().find(
            |term| matches!(&term.test, Test::Is(flag) if flag.eq_ignore_ascii_case(flag::DIRTY)),
        );
        let changes = changes.map(|term| term.to_string());
        self._live = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |this, cx| {
                let few = this.list.read(cx).found_here() < ENOUGH;
                let text = if let Some(changes) = changes {
                    changes
                } else if few && asks {
                    text
                } else {
                    String::new()
                };
                this.host.search(&text);
                this.list.update(cx, |list, cx| list.refresh(cx));
            });
        }));
    }

    /// Nobody waits for a search while the panel is away. The same one starts
    /// again when it shows.
    fn stop_search(&mut self, cx: &mut Context<Self>) {
        let planned = self._live.take().is_some_and(|live| !live.is_ready());
        let runs = self.host.searching();
        if runs {
            self.host.search("");
            self.list.update(cx, |list, cx| list.refresh(cx));
        }
        self.live_later = planned || runs;
    }

    // --------------------------------------------------- show, hide, toast

    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.closing = false;
        let was_visible = std::mem::replace(&mut self.visible, true);
        cx.set_reduce_motion(platform::reduce_motion());
        platform::bring_up(window, cx);
        self.list.update(cx, |list, cx| list.resume(cx));
        // The hotkey itself holds a modifier; that one shows no keys.
        self.hold.start(window.modifiers());
        self.unhold(cx);
        self.apply_focus(window, cx);
        for preview in [self.preview.clone(), self.below.clone()] {
            preview.update(cx, |preview, cx| preview.visible(true, cx));
        }
        if std::mem::take(&mut self.live_later) {
            self.search_beyond(window, cx);
        }
        // The watcher tells of changes on the disk.
        self.host.due();
        if !was_visible {
            self.end_toast(window, cx);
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
        // The next time is another session, also when it looks the same.
        self.list.update(cx, |list, _| list.deeds += 1);
        self.stop_search(cx);
        self.stop_recording(cx);
        // Without a choice, the shell that waits gets no path.
        self.picking = None;
        self.making = None;
        self.unhold(cx);
        let wait = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            self.closing = true;
            FADE
        };
        for preview in [self.preview.clone(), self.below.clone()] {
            preview.update(cx, |preview, cx| preview.visible(false, cx));
        }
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
        self.unpin(window, cx);
        self.wide = false;
        self.set_search("", window, cx);
        self.list.update(cx, |list, cx| list.to_top(cx));
        self.focus(PaneId::List, window, cx);
    }

    /// Another window took the keyboard. The panel stays while it holds work
    /// that would be lost from sight.
    pub fn blurred(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unhold(cx);
        self.stop_recording(cx);
        // Such as an editor that the user started, and that has the keyboard
        // now. Its run ends when the user closes it.
        let opened = match &self.overlay {
            Some(Overlay::Progress(id)) => self.is_performing(*id),
            _ => false,
        };
        if opened && self.config.app.hide_on_blur {
            self.close(window, cx);
        }
        let work = matches!(
            self.overlay,
            Some(
                Overlay::Form(_)
                    | Overlay::Create(_)
                    | Overlay::Progress(_)
                    | Overlay::Batch(_)
                    | Overlay::Settings(_)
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
        self.set_toast(text.into(), Lead::Nowhere, window, cx);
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
        let lead = Lead::Problem(problem.clone(), about, Again::No);
        self.set_toast(problem.title, lead, window, cx);
    }

    /// Go to what the message is about.
    pub fn read_toast(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Nothing that the user works on goes away for it.
        if self.overlay.is_some() && !matches!(self.overlay, Some(Overlay::Settings(_))) {
            return;
        }
        match self.toast.take().map(|toast| toast.lead) {
            Some(Lead::Problem(problem, about, again)) => {
                self.show_overlay(Overlay::Problem(problem, about, again), window, cx);
            }
            Some(Lead::Item(id)) => {
                if self.overlay.is_some() {
                    self.close(window, cx);
                }
                self.focus(PaneId::List, window, cx);
                self.go(id, window, cx);
            }
            Some(Lead::Start(action, item)) => self.start(action, item, window, cx),
            Some(Lead::Moved(..) | Lead::Nowhere) | None => {}
        }
        cx.notify();
    }

    fn set_toast(&mut self, text: String, lead: Lead, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.next_id();
        self.toast = Some(Toast { text, lead, id });
        cx.notify();
        // Nobody reads it while the panel is away. `show` starts its time.
        if self.visible {
            self.end_toast(window, cx);
        }
    }

    /// The user says for which items the change of the rows is.
    pub fn move_for(
        &mut self,
        level: &Level,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Lead::Moved(moved, item)) = self.toast.take().map(|toast| toast.lead) else {
            return;
        };
        if *level != moved.level {
            if let Err(problem) = instead(&self.host, &item, &moved, level) {
                return self.trouble(problem, window, cx);
            }
        }
        self.say(format!("It holds for: {name}"), window, cx);
        for preview in [self.preview.clone(), self.below.clone()] {
            preview.update(cx, |preview, cx| preview.refresh_tabs(cx));
        }
    }

    fn end_toast(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(toast) = &self.toast else { return };
        let id = toast.id;
        let seconds = match toast.lead {
            Lead::Nowhere => 3,
            _ => 10,
        };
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
