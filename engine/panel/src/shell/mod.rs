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
mod menu;
mod overlay;
mod panel;
mod panes;
mod presets;
mod runs;
pub mod settings;
mod state;

pub use form::{schema::in_words as schema_in_words, Form};
pub use menu::Menu;
pub use overlay::{Failure, Overlay};
pub use panel::{Lead, Toast};
pub use presets::Presets;
pub use runs::{Question, Run};

pub use settings::{Page, Section};
pub use state::Saved;

use crate::{
    list::ListPane,
    platform,
    preview::{Agreed, PreviewPane},
    theme::{self, Palette},
    ui::{Metrics, Ui},
};
use config::Edits;
use gpui::{
    prelude::*, Context, Entity, FocusHandle, Pixels, ScrollHandle, Subscription, Task, Window,
};
use hold::Hold;
use navgator_core::{
    config::{Config, Doing},
    host::{Change, Host},
    item::{Item, ItemId},
    plugin::{Action, Event, Step, Suggestion},
    problem::Problem,
    remote::{self, Reply},
    theme as core_theme, user,
    world::Place,
};
use runs::TaskId;
use settings::SettingsEvent;
use std::{collections::BTreeMap, rc::Rc, sync::Arc, time::Duration};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// Scans bring many small changes. Draw at most this often for them.
const BREATH: Duration = Duration::from_millis(60);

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
    /// Show the panel with this search, or hide it when it shows that already.
    Search(String),
    /// Run an action, without the panel when it asks nothing.
    Do(Doing),
    /// A key for the app that has the keyboard.
    Press(String),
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
            Remote::Pick { query } => return Self::Pick { text: query, answer },
            Remote::Make { text, path } => return Self::Make { text, near: path, answer },
            Remote::Open { id } => return Self::Open { id, answer },
            Remote::Show => Self::Show,
            Remote::Toggle => Self::Toggle,
            Remote::Search { text } => Self::Search(text),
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
    Step(TaskId, Event<Step>),
    /// An effect came to its end, of this task or of nothing that runs.
    Performed(Option<TaskId>, Result<String, Problem>),
    Suggested(u64, Vec<Suggestion>),
}

/// A shell that waits for the user. Dropping it says that there is nothing.
enum Caller {
    /// For the path of an item.
    Pick(Answer),
    /// For the path of what the jobs with this number make. The shell goes
    /// there itself, so nothing opens in the end.
    Make(u64, Answer),
}

/// What to do with an item once the plugins looked at it.
enum Opens {
    /// What Enter does, for a shell that waits.
    First(Answer),
    Named(Doing),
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
    /// The preview takes the whole width.
    pub wide: bool,
    /// The user drags a line between two panes.
    sizing: bool,
    /// What Enter opens, and what can be done with it, best first.
    pub target: Option<Arc<Item>>,
    pub actions: Vec<Action>,
    /// All selected items, when they are more than one, and what each of them
    /// can do.
    pub many: Vec<Arc<Item>>,
    pub common: Vec<Action>,
    /// Ends when the user had time to read the actions of the selected item.
    /// From then on, new ones go to the end.
    settle: Option<Task<()>>,
    pub saved: Saved,
    pub themes: settings::Themes,
    /// The chosen theme that is not there, as the user knows by now.
    lost_theme: Option<String>,
    /// Every change of a setting, to take it back.
    edits: Edits,
    /// What the settings page knew last.
    known: settings::Shared,
    /// The settings, while a dialog that they opened is above them.
    behind: Option<Entity<Page>>,
    root: FocusHandle,
    news: UnboundedSender<News>,
    hold: Hold,
    runs: BTreeMap<u64, Run>,
    caller: Option<Caller>,
    /// The next key is a shortcut for this.
    records: Option<Doing>,
    /// What waits until the plugins know what they can do with an item.
    opening: BTreeMap<u64, (Arc<Item>, Opens)>,
    /// The app ends as soon as its runs have.
    quitting: bool,
    counter: u64,
    /// The last width of the window, for the drag of the line.
    page: Pixels,
    pub overlay_scroll: ScrollHandle,
    live: Option<Task<()>>,
    /// The live search goes on when the panel shows.
    live_later: bool,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(host: Arc<Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (news, incoming) = unbounded_channel();
        let send = news.clone();
        // A closed channel means that the window is gone.
        host.on_change(move |change| {
            // The popup has a way of its own: it must not wait for the list, nor
            // draw it.
            if !matches!(change, Change::Popup(..)) {
                let _ = send.send(News::Changed(change.clone()));
            }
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
                if !window.is_window_active() && this.visible && !platform::is_coming() {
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
            wide: false,
            sizing: false,
            target: None,
            actions: Vec::new(),
            many: Vec::new(),
            common: Vec::new(),
            settle: None,
            saved,
            themes: settings::Themes::default(),
            lost_theme: None,
            edits: Edits::new(Arc::clone(&host)),
            known: settings::Shared::default(),
            behind: None,
            root: cx.focus_handle(),
            news,
            hold: Hold::default(),
            runs: BTreeMap::new(),
            caller: None,
            records: None,
            opening: BTreeMap::new(),
            quitting: false,
            counter: 0,
            page: gpui::px(0.),
            overlay_scroll: ScrollHandle::new(),
            live: None,
            live_later: false,
            _subscriptions: subscriptions,
            host,
        };
        // It starts behind the other windows.
        this.host.show(false);
        this.check(trouble.map_or(Ok(()), Err), cx);
        this.use_config(cx);
        this.list.update(cx, |list, cx| list.refresh(cx));
        this
    }

    fn next_id(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    /// Do it after a while, if the app is still there. Dropping the task stops
    /// it.
    fn later(
        &self,
        wait: Duration,
        window: &Window,
        cx: &Context<Self>,
        work: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update_in(cx, work);
        })
    }

    /// Say what went wrong. `false` when something did.
    fn check(&mut self, result: Result<(), Problem>, cx: &mut Context<Self>) -> bool {
        result.map_err(|problem| self.trouble(problem, cx)).is_ok()
    }

    /// Bring what happened elsewhere to the main thread.
    fn listen(mut incoming: UnboundedReceiver<News>, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = incoming.recv().await {
                let more = std::iter::from_fn(|| incoming.try_recv().ok());
                let all = std::iter::once(first).chain(more).collect::<Vec<_>>();
                let quiet = all.iter().all(|news| matches!(news, News::Changed(Change::Catalog)));
                let updated = this.update_in(cx, |this, window, cx| {
                    this.changed(&all, window, cx);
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

    /// Read again what the news are about, once for all of them.
    fn changed(&mut self, all: &[News], window: &mut Window, cx: &mut Context<Self>) {
        let has =
            |change| all.iter().any(|news| matches!(news, News::Changed(one) if *one == change));
        let (config, plugins) = (has(Change::Config), has(Change::Plugins));
        if config || has(Change::Themes) {
            let before = Arc::clone(&self.config);
            self.use_config(cx);
            if before.actions != self.config.actions {
                self.end_old_questions(window, cx);
            }
        }
        if config || plugins {
            // It can hide an action, put another one first, or do other things.
            self.target = None;
            self.many.clear();
            self.common.clear();
            if plugins {
                for preview in self.previews() {
                    preview.update(cx, |preview, cx| preview.show(None, window, cx));
                }
            }
            self.selected(window, cx);
            self.refresh_action_menu(false, cx);
        }
        if has(Change::Actions) {
            self.more_actions(cx);
        }
        if config || has(Change::Catalog) {
            self.list.update(cx, |list, cx| list.refresh(cx));
        }
        if let Some(page) = self.settings() {
            let themes = self.themes.clone();
            page.update(cx, |page, cx| page.news(themes, plugins || has(Change::Actions), cx));
        }
    }

    /// The own actions are others now. What is open about one says what it did
    /// before, and a yes would be for something else.
    fn end_old_questions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let old = match &self.overlay {
            Some(Overlay::Confirm(question)) => {
                question.flows.iter().any(|flow| flow.job().action.plugin == user::ID)
            }
            Some(Overlay::Menu(menu)) => menu.has_old_actions(),
            _ => false,
        };
        if old {
            self.close(window, cx);
            self.stop_making(window, cx);
            self.say("Your actions changed, so look again", cx);
        }
    }

    fn on_news(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        match news {
            News::Changed(Change::Trouble(problem)) => self.trouble(problem, cx),
            News::Changed(_) => {}
            News::Learned(id) => self.open_learned(id, window, cx),
            News::Step(id, event) => self.on_step(id, event, window, cx),
            News::Performed(id, result) => self.on_performed(id, result, window, cx),
            News::Suggested(turn, suggestions) => {
                if let Some(form) = self.form() {
                    form.fields.suggestions.hear(turn, suggestions);
                }
            }
        }
    }

    // ---------------------------------------------------------------- look

    fn use_config(&mut self, cx: &mut Context<Self>) {
        self.config = self.host.config();
        self.read_themes(cx);
        let list = self.config.list;
        let views = self.config.searches();
        self.list.update(cx, |view, _| {
            view.ask.sort = list.sort;
            view.ask.group = list.group;
            view.ask.split = list.split;
            view.ask.views = views;
        });
        self.check(platform::set_hotkey(&self.config.app.hotkey), cx);
        self.check(platform::set_shortcuts(&self.config.shortcuts), cx);
        self.apply_look(cx);
    }

    /// The built-in themes and those of the user, which are files in the config
    /// folder. The name of the file is the id.
    fn read_themes(&mut self, cx: &mut Context<Self>) {
        let mut themes = settings::Themes { all: core_theme::builtin(), broken: Vec::new() };
        let world = self.host.world();
        let names = world.list(Place::Config, "themes").unwrap_or_else(|problem| {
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
        self.list.update(cx, |list, _| list.themes.clone_from(&themes.all));
        let id = &self.config.look.theme;
        let there = themes.all.iter().any(|theme| theme.id.eq_ignore_ascii_case(id));
        let lost = (!there).then(|| id.clone());
        // Say it once, not with each change of another setting.
        let known = std::mem::replace(&mut self.lost_theme, lost.clone()) == lost;
        if let Some(id) = lost.filter(|_| !known) {
            let broken = themes.broken.iter().find(|(broken, _)| *broken == id);
            let why =
                format!("It is not built in, and themes/{id}.toml is not in the config folder.");
            let none = || Problem::new(format!("There is no theme {id:?}")).because(why);
            let problem = broken.map_or_else(none, |(_, problem)| problem.clone());
            self.trouble(problem, cx);
        }
        self.themes = themes;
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
                page.stop_recording(cx);
                cx.notify();
            });
        }
    }

    pub fn open_settings(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.settings().unwrap_or_else(|| {
            let (host, edits) = (Arc::clone(&self.host), self.edits.clone());
            let (themes, zoom) = (self.themes.clone(), self.saved.zoom);
            let known = settings::Shared::clone(&self.known);
            let page = cx.new(|cx| Page::new(host, edits, known, themes, zoom, window, cx));
            cx.subscribe_in(&page, window, |this, _, event, window, cx| match event {
                SettingsEvent::Do(effect) => this.perform(effect.clone(), cx),
                SettingsEvent::Say(text) => this.say(text.clone(), cx),
                SettingsEvent::Go(id) => {
                    this.close(window, cx);
                    this.go(id.clone(), window, cx);
                }
            })
            .detach();
            page
        });
        let target = self.target.clone();
        page.update(cx, |page, cx| {
            page.item = target;
            page.open(section, window, cx);
        });
        self.show_overlay(Overlay::Settings(page), window, cx);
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
        if palette != ui.palette {
            palette.install(cx);
        }
        Ui::change(cx, |ui| {
            ui.palette = palette;
            ui.size = size;
            ui.rem = rem;
            ui.keymap = Arc::new(keymap);
        });
    }
}
