//! The navigator: state and behavior. `view.rs` draws it.
//!
//! The rules match the terminal UI and the web app (see
//! `docs/app-spec.md`). Blocking work runs on the background executor; the
//! caches keep the last value on screen while a fresh one loads.

use crate::{
    keys, platform,
    readme::plain_markdown,
    schema::{self, Seg},
    settings_view::SettingsView,
    theme::Palette,
};
use crossterm::event::KeyEvent;
use gpui::{
    prelude::*, px, AsyncWindowContext, ClipboardItem, Context, Entity, FocusHandle, Keystroke,
    Pixels, ScrollHandle, ScrollStrategy, Subscription, UniformListScrollHandle, WeakEntity,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use navgator::{
    content::{git_summary_for_path, GitSummary},
    create::{
        create_recipe_index, filtered_create_indexes, initial_prompt_values,
        path_suggestions_for_input, refill_dependent_defaults, validate_create_values,
        PathSuggestion,
    },
    engine::{
        github_page, resolve_runnable, run_captured, target_path, tree_view, visible_actions,
        Engine, EntryKind, GithubPage, Preview, PreviewTabView, ResultRow, Results, Settings,
        TreeView,
    },
    model::{
        keybindings::{BindingContext, BindingTarget, CoreAction},
        ActionDefinition, ActionKind, AppTheme, BranchSelectBehavior, CreateDefinition,
        CreatePromptKind, NavigateEntry, NavigateEntryKind, SortMode,
    },
    settings::SettingsUpdate,
    tags::collect_tag_suggestions,
};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

/// Wait this long after the last selection move before git, GitHub and the
/// neighbor rows load, so holding an arrow key starts no process per row.
const SETTLE: Duration = Duration::from_millis(120);
/// Moves that follow each other faster than this come from a held key or from
/// typing. Each preview starts several processes, so those wait for `SETTLE`.
const REPEAT: Duration = Duration::from_millis(200);
/// A task that finishes sooner shows no progress overlay.
const PROGRESS_DELAY: Duration = Duration::from_millis(180);
/// Read the folders and the config again when the panel shows and the last
/// read is older than this.
const RELOAD_AFTER: Duration = Duration::from_secs(10);
pub const FADE: Duration = Duration::from_millis(90);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Search,
    Preview,
    Detail,
    TagEdit,
}

impl Focus {
    fn context(self) -> BindingContext {
        match self {
            Focus::Search => BindingContext::Navigator,
            Focus::Preview => BindingContext::Preview,
            Focus::Detail => BindingContext::Detail,
            Focus::TagEdit => BindingContext::TagEditor,
        }
    }
}

/// What to do once the target path is known.
#[derive(Clone)]
pub enum TargetAction {
    /// Run the first action of the picker.
    Primary,
    Picker,
    Configured(String),
}

pub struct TagEdit {
    pub path: String,
    pub tags: Vec<String>,
    pub input: Entity<InputState>,
    pub suggestions: Vec<String>,
    _subscription: Subscription,
}

pub struct CreateForm {
    /// The recipe as it was when the form opened; a config reload must not
    /// change what the user fills in.
    pub item: CreateDefinition,
    pub index: usize,
    /// The values after the last refill, to tell defaults from typed text.
    settled: Vec<String>,
    pub path: Option<String>,
    pub inputs: Vec<Entity<InputState>>,
    pub active: usize,
    pub error: Option<String>,
    pub suggestions: Vec<PathSuggestion>,
    pub suggestion: usize,
    pub completions: bool,
    _subscriptions: Vec<Subscription>,
}

pub enum Overlay {
    /// Pickers keep the settings they opened with, so a config reload cannot
    /// change which action or recipe a row means.
    Actions {
        settings: Arc<Settings>,
        path: String,
        query: String,
        selected: usize,
        visible: Vec<usize>,
    },
    CreatePicker {
        settings: Arc<Settings>,
        path: Option<String>,
        query: String,
        selected: usize,
    },
    CreateForm(Box<CreateForm>),
    Progress(Progress),
    Keys,
    /// The index of the theme that the page shows as a preview.
    Themes(usize),
    /// The index of the selected sort mode.
    Sort(usize),
}

pub struct Progress {
    task: u64,
    /// The form that started the task. It returns when the user closes the
    /// error, so nothing has to be typed again.
    form: Option<Box<CreateForm>>,
    pub title: String,
    pub messages: Vec<String>,
    pub error: Option<String>,
    /// The task may go on without the overlay.
    pub detachable: bool,
    /// False until `PROGRESS_DELAY` passed.
    pub visible: bool,
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    id: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DetailTab {
    Github,
    Git,
}

/// A cached value that stays visible while a newer one loads.
struct Slot<T> {
    value: Option<Arc<T>>,
    /// The epoch of `value`.
    epoch: Option<u64>,
    /// The epoch of the request in flight. Only its answer counts.
    loading: Option<u64>,
}

type Slots<T> = HashMap<String, Slot<T>>;

/// A request from the command line of a second `navgator-app` process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Toggle,
    Show,
    Actions(Option<String>),
    Create {
        recipe: Option<String>,
        path: Option<String>,
    },
    Settings,
    Quit,
}

pub struct Navigator {
    pub engine: Arc<Engine>,
    pub settings: Arc<Settings>,
    /// The chosen theme. It is ahead of `settings` while a choice is saved.
    theme: AppTheme,
    pub root_focus: FocusHandle,
    pub search: Entity<InputState>,
    pub query: String,
    pub sort: SortMode,
    pub remotes: bool,
    pub remote_note: Option<String>,
    pub results: Results,
    pub selected: usize,
    selected_id: Option<String>,
    stick_to_first: bool,
    pub focus: Focus,
    pub list_scroll: UniformListScrollHandle,
    pub tab_scroll: ScrollHandle,
    pub preview_scroll: ScrollHandle,
    pub detail_scroll: ScrollHandle,
    pub picker_scroll: ScrollHandle,
    previews: Slots<Preview>,
    /// The worktree that each project entry opens.
    targets: Slots<String>,
    trees: Slots<TreeView>,
    gits: Slots<Option<GitSummary>>,
    pages: Slots<Option<GithubPage>>,
    epoch: u64,
    /// The entry that is selected, and when the selection moved to it.
    current: Option<String>,
    moved: Instant,
    /// The entry whose files load.
    looked: Option<String>,
    /// The entry that it stayed on for `SETTLE`: its details load.
    rested: Option<String>,
    /// The path of the active tab, which finds the tab again after a reload.
    tab_path: Option<String>,
    /// The label of the action that Enter runs.
    pub primary: Option<String>,
    /// Errors of tasks that ended while the user did something else.
    waiting_errors: Vec<Progress>,
    /// Tasks that must not stop halfway, and whether the app quits after them.
    busy_tasks: usize,
    /// Counts the lookups of `with_target`; only the last one goes on.
    resolving: u64,
    pub quitting: bool,
    pub completion_scroll: ScrollHandle,
    pub overlay_scroll: ScrollHandle,
    /// The entry whose preferred tab is already selected.
    opened: Option<String>,
    pub tab: usize,
    pub worktree_filter: String,
    detail: usize,
    pub tag_edit: Option<TagEdit>,
    pub overlay: Option<Overlay>,
    pub toast: Option<Toast>,
    pub settings_view: Option<Entity<SettingsView>>,
    pub closing: bool,
    pub visible: bool,
    /// The page has room for the details beside the files.
    pub wide: bool,
    /// The width of the results, in pixels and in rems.
    pub list_width: Pixels,
    pub list_rems: f32,
    pub splits: platform::Splits,
    /// The current day, to shorten the dates of the rows.
    pub today: String,
    last_reload: Instant,
    counter: u64,
    settle: u64,
    _subscriptions: Vec<Subscription>,
}

fn wrap(index: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    (index as isize + delta).rem_euclid(len as isize) as usize
}

/// Indexes of the tabs whose label or path contains the filter; all tabs
/// when none match.
pub fn visible_tab_indexes(tabs: &[PreviewTabView], filter: &str) -> Vec<usize> {
    let needle = filter.trim().to_lowercase();
    let matches = tabs
        .iter()
        .enumerate()
        .filter(|(_, tab)| {
            tab.label.to_lowercase().contains(&needle) || tab.path.to_lowercase().contains(&needle)
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if matches.is_empty() {
        (0..tabs.len()).collect()
    } else {
        matches
    }
}

/// Add `#tag` to the query, or remove it when the query has it.
pub fn toggle_tag_filter(query: &str, tag: &str) -> String {
    let token = format!("#{tag}");
    let words = query.split_whitespace().collect::<Vec<_>>();
    let mut kept = words
        .iter()
        .copied()
        .filter(|word| *word != token)
        .collect::<Vec<_>>();
    if kept.len() == words.len() {
        kept.push(&token);
    }
    kept.join(" ")
}

pub fn row_text(row: &ResultRow) -> String {
    row.display.iter().map(|run| run.text.as_str()).collect()
}

impl Navigator {
    pub fn new(engine: Arc<Engine>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = engine.settings();
        let search = cx
            .new(|cx| InputState::new(window, cx).placeholder("Search projects  ·  @folder  #tag"));
        let subscriptions = vec![
            cx.subscribe_in(&search, window, |this, input, event, window, cx| {
                match event {
                    InputEvent::Change => {
                        let query = input.read(cx).value().to_string();
                        if query != this.query {
                            this.query = query;
                            this.stick_to_first = true;
                            this.refresh(cx);
                        }
                    }
                    // A click into the input moves the navigator focus there.
                    InputEvent::Focus if this.overlay.is_none() && this.focus != Focus::Search => {
                        this.set_focus(Focus::Search, window, cx);
                    }
                    _ => {}
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.visible && this.settings.app.hide_on_blur {
                    this.blur(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.reload(window, cx);
            }),
        ];

        let mut changes = engine.subscribe();
        cx.spawn_in(window, async move |this, cx| {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                match changes.recv().await {
                    Ok(()) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return,
                }
                // Scans flood in; read at most about eight times a second.
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                while changes.try_recv().is_ok() {}
                if this
                    .update_in(cx, |this, window, cx| this.engine_changed(window, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();

        let mut this = Self {
            sort: settings.default_sort,
            remotes: settings.remote.enabled_by_default,
            theme: settings.app.theme,
            settings,
            root_focus: cx.focus_handle(),
            search,
            query: String::new(),
            remote_note: None,
            results: engine.results("", SortMode::Recents, false),
            engine,
            selected: 0,
            selected_id: None,
            stick_to_first: true,
            focus: Focus::Search,
            list_scroll: UniformListScrollHandle::new(),
            tab_scroll: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            picker_scroll: ScrollHandle::new(),
            previews: HashMap::new(),
            targets: HashMap::new(),
            trees: HashMap::new(),
            gits: HashMap::new(),
            pages: HashMap::new(),
            epoch: 0,
            current: None,
            moved: Instant::now(),
            looked: None,
            rested: None,
            tab_path: None,
            primary: None,
            waiting_errors: Vec::new(),
            busy_tasks: 0,
            resolving: 0,
            quitting: false,
            completion_scroll: ScrollHandle::new(),
            overlay_scroll: ScrollHandle::new(),
            opened: None,
            tab: 0,
            worktree_filter: String::new(),
            detail: 0,
            tag_edit: None,
            overlay: None,
            toast: None,
            settings_view: None,
            closing: false,
            visible: false,
            wide: false,
            list_width: px(0.),
            list_rems: 0.,
            splits: platform::Splits::load(),
            today: String::new(),
            last_reload: Instant::now(),
            counter: 0,
            settle: 0,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        if this.remotes {
            if let Some(entry) = this.row().and_then(|row| this.engine.entry(&row.id)) {
                this.engine.load_remote_branches(entry);
            }
        }
        this
    }

    fn next_id(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    // ------------------------------------------------------------ results

    fn engine_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.engine.settings();
        if !Arc::ptr_eq(&settings, &self.settings) {
            self.settings = settings;
            self.theme = self.settings.app.theme;
            self.apply_theme(cx);
            if let Err(error) = platform::set_hotkey(self.settings.app.hotkey) {
                self.show_toast(error, true, window, cx);
            }
        }
        self.refresh(cx);
    }

    // ------------------------------------------------------------- themes

    /// Install the previewed theme, else the chosen one.
    fn apply_theme(&self, cx: &mut Context<Self>) {
        let theme = match self.overlay {
            Some(Overlay::Themes(selected)) => AppTheme::ALL[selected],
            _ => self.theme,
        };
        let palette = Palette::for_settings(theme, &self.settings);
        if palette != Palette::get(cx) {
            palette.install(cx);
        }
    }

    pub fn show_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = AppTheme::ALL.iter().position(|theme| *theme == self.theme);
        self.set_overlay(Some(Overlay::Themes(selected.unwrap_or(0))), window, cx);
    }

    /// Use a theme and write it to the config, as the settings do.
    pub fn use_theme(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let theme = AppTheme::ALL[index];
        let changed = theme != self.theme;
        self.theme = theme;
        self.set_overlay(None, window, cx);
        if !changed {
            return;
        }
        let engine = Arc::clone(&self.engine);
        cx.spawn_in(window, async move |this, cx| {
            let saved = cx
                .background_spawn(async move {
                    let base = navgator::settings::view(&engine)?.values;
                    let mut values = base.clone();
                    let path = [Seg::key("app"), Seg::key("theme")];
                    schema::set(&mut values, &path, Some(theme.as_str().into()));
                    let base = Some(base);
                    navgator::settings::update(&engine, SettingsUpdate::Values { values, base })
                })
                .await;
            if let Err(error) = saved {
                this.update_in(cx, |this, window, cx| {
                    this.theme = this.settings.app.theme;
                    this.apply_theme(cx);
                    this.show_toast(error, true, window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// Read the rows again and keep the selection on its entry.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.results = self.engine.results(&self.query, self.sort, self.remotes);
        self.today = today();
        let rows = &self.results.rows;
        self.selected = if self.stick_to_first {
            0
        } else {
            rows.iter()
                .position(|row| Some(&row.id) == self.selected_id.as_ref())
                .unwrap_or(self.selected)
                .min(rows.len().saturating_sub(1))
        };
        if self.stick_to_first {
            self.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.selection_changed(cx);
        cx.notify();
    }

    pub fn row(&self) -> Option<&ResultRow> {
        self.results.rows.get(self.selected)
    }

    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.results.rows.get(index) else {
            return;
        };
        self.stick_to_first = false;
        self.selected_id = Some(row.id.clone());
        self.selected = index;
        self.list_scroll
            .scroll_to_item(index, ScrollStrategy::Nearest);
        self.selection_changed(cx);
        cx.notify();
    }

    /// Keep the current row selected while the list changes around it.
    fn pin_selection(&mut self) {
        self.stick_to_first = false;
        self.selected_id = self.row().map(|row| row.id.clone());
    }

    pub fn set_query(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| {
            input.set_value(query.clone(), window, cx);
        });
        self.query = query;
        self.stick_to_first = true;
        self.refresh(cx);
    }

    // ------------------------------------------------------------ preview

    fn load<T: Send + Sync + 'static>(
        &mut self,
        slots: fn(&mut Self) -> &mut Slots<T>,
        key: String,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Option<T> + Send + 'static,
    ) {
        let epoch = self.epoch;
        let slot = slots(self).entry(key.clone()).or_insert(Slot {
            value: None,
            epoch: None,
            loading: None,
        });
        if slot.loading == Some(epoch) || slot.epoch == Some(epoch) {
            return;
        }
        slot.loading = Some(epoch);
        cx.spawn(async move |this, cx| {
            let value = cx.background_spawn(async move { work() }).await;
            this.update(cx, |this, cx| {
                // A newer request replaced this one, or the cache was dropped.
                if slots(this).get(&key).and_then(|slot| slot.loading) != Some(epoch) {
                    return;
                }
                match value {
                    Some(value) => {
                        slots(this).insert(
                            key,
                            Slot {
                                value: Some(Arc::new(value)),
                                epoch: Some(epoch),
                                loading: None,
                            },
                        );
                    }
                    None => {
                        slots(this).remove(&key);
                    }
                }
                this.preview_arrived(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn load_preview(&mut self, id: String, cx: &mut Context<Self>) {
        let engine = Arc::clone(&self.engine);
        let entry = id.clone();
        self.load(
            |this| &mut this.previews,
            id,
            cx,
            move || Some(engine.preview(&engine.entry(&entry)?)),
        );
    }

    fn load_tree(&mut self, path: String, cx: &mut Context<Self>) {
        let target = path.clone();
        self.load(
            |this| &mut this.trees,
            path,
            cx,
            move || Some(tree_view(&target)),
        );
    }

    fn selection_changed(&mut self, cx: &mut Context<Self>) {
        let id = self.row().map(|row| row.id.clone());
        let moved = self.current != id;
        if moved {
            self.current.clone_from(&id);
            self.resolving += 1;
            self.opened = None;
            self.looked = None;
            self.rested = None;
            self.tab_path = None;
            self.worktree_filter.clear();
            self.tab = 0;
            self.detail = 0;
            self.scroll_panels_to_top();
        }
        // The tag editor belongs to one project.
        let path = self.row().map(|row| row.metadata_path.as_str());
        if self
            .tag_edit
            .as_ref()
            .is_some_and(|edit| Some(edit.path.as_str()) != path)
        {
            self.tag_edit = None;
            if self.focus == Focus::TagEdit {
                self.focus = Focus::Preview;
            }
        }
        if !moved {
            // The same row after a reload or a scan. A pending timer stays.
            if self.looked == id {
                self.look(cx);
            }
            self.preview_arrived(cx);
            if self.rested == id {
                self.settled(cx);
            }
            return;
        }
        // The first move loads at once.
        if self.moved.elapsed() > REPEAT {
            self.look(cx);
        }
        self.moved = Instant::now();
        self.preview_arrived(cx);

        self.settle += 1;
        let settle = self.settle;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update(cx, |this, cx| {
                if this.settle == settle {
                    this.look(cx);
                    this.rested = this.row().map(|row| row.id.clone());
                    this.settled(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// The files of the selected row load or are there.
    pub fn has_looked(&self) -> bool {
        self.looked.is_some() && self.looked == self.current
    }

    /// Load the files of the selected row, and the worktree that Enter opens.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some((id, kind)) = self.row().map(|row| (row.id.clone(), row.kind)) else {
            return;
        };
        self.looked = Some(id.clone());
        self.load_preview(id.clone(), cx);
        if matches!(kind, EntryKind::Project) {
            let engine = Arc::clone(&self.engine);
            let entry = id.clone();
            self.load(
                |this| &mut this.targets,
                id,
                cx,
                move || Some(target_path(&engine.entry(&entry)?, None)),
            );
        }
        self.preview_arrived(cx);
    }

    /// Bring the tab and its panels in line with the preview that is there.
    fn preview_arrived(&mut self, cx: &mut Context<Self>) {
        let id = self.row().map(|row| row.id.clone());
        if self.preview().is_some() {
            if self.opened != id {
                self.tab = match self.preview().as_deref() {
                    Some(Preview::Local(local)) => preferred_tab(local),
                    _ => 0,
                };
                self.opened.clone_from(&id);
            } else if let Some(path) = &self.tab_path {
                // A reload can add or remove worktrees before this one.
                if let Some(index) = self.visible_tabs().iter().position(|tab| &tab.path == path) {
                    self.tab = index;
                }
            }
        }
        self.tab = self.tab.min(self.visible_tabs().len().saturating_sub(1));
        self.tab_path = self.active_tab().map(|tab| tab.path);
        self.primary = self.primary_label();
        if self.looked.is_none() || self.looked != id {
            return;
        }
        if let Some(path) = self.tab_path.clone() {
            self.load_tree(path, cx);
            // A slow preview arrives after the selection came to rest.
            if self.rested.is_some() && self.rested == id {
                self.load_details(cx);
            }
        }
    }

    /// The selection rests on a row: load its details and its neighbors.
    fn settled(&mut self, cx: &mut Context<Self>) {
        self.load_details(cx);
        let first = self.selected.saturating_sub(1);
        let neighbors = self
            .results
            .rows
            .iter()
            .skip(first)
            .take(4)
            .map(|row| row.id.clone())
            .collect::<Vec<_>>();
        for id in neighbors {
            let tree = match self
                .previews
                .get(&id)
                .and_then(|slot| slot.value.as_deref())
            {
                Some(Preview::Local(local)) => local
                    .tabs
                    .get(preferred_tab(local))
                    .map(|tab| tab.path.clone()),
                _ => None,
            };
            self.load_preview(id, cx);
            if let Some(path) = tree {
                self.load_tree(path, cx);
            }
        }
    }

    fn load_details(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.active_tab().map(|tab| tab.path) else {
            return;
        };
        let bare = matches!(self.preview().as_deref(), Some(Preview::Local(local)) if local.selected_repo_is_bare);
        let target = path.clone();
        let Some(key) = self.git_key() else { return };
        self.load(
            |this| &mut this.gits,
            key,
            cx,
            move || Some(git_summary_for_path(&target, bare)),
        );
        let target = path.clone();
        self.load(
            |this| &mut this.pages,
            path,
            cx,
            move || {
                Some(github_page(&target).map(|mut page| {
                    page.readme = page.readme.map(|text| plain_markdown(&text));
                    page
                }))
            },
        );
    }

    pub fn preview(&self) -> Option<Arc<Preview>> {
        self.previews.get(&self.row()?.id)?.value.clone()
    }

    pub fn tabs(&self) -> Vec<PreviewTabView> {
        match self.preview().as_deref() {
            Some(Preview::Local(local)) => local.tabs.clone(),
            _ => Vec::new(),
        }
    }

    pub fn visible_tabs(&self) -> Vec<PreviewTabView> {
        let tabs = self.tabs();
        visible_tab_indexes(&tabs, &self.worktree_filter)
            .into_iter()
            .map(|index| tabs[index].clone())
            .collect()
    }

    pub fn active_tab(&self) -> Option<PreviewTabView> {
        let mut tabs = self.visible_tabs();
        if tabs.is_empty() {
            return None;
        }
        let index = self.tab.min(tabs.len() - 1);
        Some(tabs.swap_remove(index))
    }

    pub fn tree(&self) -> Option<Arc<TreeView>> {
        self.trees.get(&self.active_tab()?.path)?.value.clone()
    }

    pub fn git(&self) -> Option<Arc<Option<GitSummary>>> {
        self.gits.get(&self.git_key()?)?.value.clone()
    }

    /// The summary depends on whether the selected repo is bare.
    fn git_key(&self) -> Option<String> {
        let bare = matches!(self.preview().as_deref(), Some(Preview::Local(local)) if local.selected_repo_is_bare);
        Some(format!("{}:{}", u8::from(bare), self.active_tab()?.path))
    }

    pub fn page(&self) -> Option<Arc<Option<GithubPage>>> {
        self.pages.get(&self.active_tab()?.path)?.value.clone()
    }

    pub fn detail_tabs(&self) -> Vec<DetailTab> {
        let mut tabs = Vec::new();
        if self.page().is_some_and(|page| page.is_some()) {
            tabs.push(DetailTab::Github);
        }
        if self.git().is_some_and(|git| git.is_some()) {
            tabs.push(DetailTab::Git);
        }
        tabs
    }

    pub fn detail_index(&self) -> usize {
        self.detail.min(self.detail_tabs().len().saturating_sub(1))
    }

    /// True while the visible panels wait for data.
    pub fn busy(&self) -> bool {
        self.results.remote.fetching
            || matches!(&self.overlay, Some(Overlay::Progress(progress)) if progress.error.is_none())
            || (self.row().is_some() && self.preview().is_none())
            || (self.active_tab().is_some() && self.tree().is_none())
    }

    fn scroll_panels_to_top(&self) {
        let top = gpui::point(px(0.), px(0.));
        self.preview_scroll.set_offset(top);
        self.detail_scroll.set_offset(top);
    }

    pub fn select_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        self.tab = index;
        self.tab_path = self.active_tab().map(|tab| tab.path);
        self.detail = 0;
        self.tab_scroll.scroll_to_item(index);
        self.scroll_panels_to_top();
        self.preview_arrived(cx);
        self.load_details(cx);
        cx.notify();
    }

    pub fn select_detail(&mut self, index: usize, cx: &mut Context<Self>) {
        self.detail = index;
        self.detail_scroll.set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
    }

    fn move_tab(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let next = self.tab as isize + delta;
        if next < 0 || next >= self.visible_tabs().len() as isize {
            return false;
        }
        self.select_tab(next as usize, cx);
        true
    }

    // -------------------------------------------------------------- focus

    pub fn set_focus(&mut self, focus: Focus, window: &mut Window, cx: &mut Context<Self>) {
        self.focus = if focus == Focus::Detail && self.detail_tabs().is_empty() {
            Focus::Preview
        } else {
            focus
        };
        if self.focus != Focus::TagEdit && self.tag_edit.take().is_some() && self.is_free() {
            self.overlay = self.waiting_errors.pop().map(Overlay::Progress);
            self.overlay_scroll.set_offset(gpui::point(px(0.), px(0.)));
        }
        if matches!(self.focus, Focus::Preview | Focus::Detail) {
            self.pin_selection();
        }
        self.resolving += 1;
        self.primary = self.primary_label();
        self.apply_focus(window, cx);
        cx.notify();
    }

    /// Give the keyboard to the widget that the current state needs.
    pub fn apply_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let input = match &self.overlay {
            Some(Overlay::CreateForm(form)) => form.inputs.get(form.active).cloned(),
            Some(_) => None,
            None => match self.focus {
                Focus::Search => Some(self.search.clone()),
                Focus::TagEdit => self.tag_edit.as_ref().map(|edit| edit.input.clone()),
                Focus::Preview | Focus::Detail => None,
            },
        };
        match input {
            Some(input) => input.update(cx, |input, cx| input.focus(window, cx)),
            None => self.root_focus.focus(window, cx),
        }
    }

    fn set_overlay(
        &mut self,
        overlay: Option<Overlay>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlay = overlay;
        if self.is_free() {
            self.overlay = self.waiting_errors.pop().map(Overlay::Progress);
        }
        self.apply_theme(cx);
        // Each dialog opens at its start.
        self.overlay_scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.apply_focus(window, cx);
        cx.notify();
    }

    /// Nothing is open that a new overlay would replace.
    fn is_free(&self) -> bool {
        self.overlay.is_none() && self.settings_view.is_none() && self.tag_edit.is_none()
    }

    // --------------------------------------------------- show, hide, toast

    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.closing = false;
        self.visible = true;
        cx.set_reduce_motion(platform::reduce_motion());
        platform::bring_up(window, cx);
        self.apply_focus(window, cx);
        // Show what is there at once, then bring everything up to date.
        self.epoch += 1;
        self.selection_changed(cx);
        if self.last_reload.elapsed() > RELOAD_AFTER {
            self.reload(window, cx);
        }
        cx.notify();
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.last_reload = Instant::now();
        let engine = Arc::clone(&self.engine);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async move { engine.reload() }).await;
            if let Err(error) = result {
                this.update_in(cx, |this, window, cx| {
                    this.show_toast(error, true, window, cx)
                })
                .ok();
            }
        })
        .detach();
    }

    /// Fade out, then hide the panel. `reset` starts the next session
    /// with an empty search.
    pub fn dismiss(&mut self, reset: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible || self.closing {
            return;
        }
        self.visible = false;
        // An Enter that waits for git does not outlive this session.
        self.resolving += 1;
        let wait = if cx.reduce_motion() {
            Duration::ZERO
        } else {
            self.closing = true;
            FADE
        };
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update_in(cx, |this, window, cx| {
                // A hotkey press during the fade shows the panel again.
                if this.visible {
                    return;
                }
                platform::hide(window);
                this.closing = false;
                if reset {
                    this.reset(window, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tag_edit = None;
        self.toast = None;
        self.focus = Focus::Search;
        self.set_query(String::new(), window, cx);
    }

    /// Another window took the keyboard. Keep the panel while it holds work
    /// that a hide would hide from the user.
    fn blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keep = self.settings_view.is_some()
            || matches!(
                self.overlay,
                Some(Overlay::Progress(_) | Overlay::CreateForm(_))
            );
        if !keep {
            self.dismiss(false, window, cx);
        }
    }

    pub fn show_toast(
        &mut self,
        text: impl Into<String>,
        error: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_id();
        self.toast = Some(Toast {
            text: text.into(),
            error,
            id,
        });
        cx.notify();
        let visible = Duration::from_secs(if error { 8 } else { 3 });
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(visible).await;
            this.update(cx, |this, cx| {
                if this.toast.as_ref().is_some_and(|toast| toast.id == id) {
                    this.toast = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn request(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        // macOS ends the app a moment after the quit; start nothing until then.
        if self.quitting {
            return;
        }
        match request {
            // A create or git task must not stop halfway.
            Request::Quit => {
                self.quitting = true;
                if self.busy_tasks == 0 {
                    cx.quit();
                }
                return;
            }
            Request::Toggle if self.visible && window.is_window_active() => {
                return self.dismiss(false, window, cx);
            }
            _ => self.show(window, cx),
        }
        if matches!(request, Request::Toggle | Request::Show) {
            return;
        }
        // The panel still holds work: show it instead of replacing it.
        let replaceable = match &self.overlay {
            None => self.settings_view.is_none() && self.tag_edit.is_none(),
            Some(Overlay::CreateForm(_)) => false,
            Some(Overlay::Progress(progress)) => progress.error.is_none() && progress.detachable,
            Some(_) => true,
        };
        if !replaceable {
            if request != Request::Settings || self.settings_view.is_none() {
                self.show_toast("Finish this first, then try again.", true, window, cx);
            }
            return;
        }
        match request {
            Request::Actions(Some(path)) => self.open_actions(path, window, cx),
            Request::Actions(None) if self.row().is_none() => {
                self.show_toast("No project is selected.", true, window, cx);
            }
            Request::Actions(None) => {
                self.overlay = None;
                self.apply_theme(cx);
                self.apply_focus(window, cx);
                self.start_target(TargetAction::Picker, None, window, cx);
            }
            Request::Create { recipe: None, path } => {
                self.open_create_picker(path, window, cx);
            }
            Request::Create {
                recipe: Some(recipe),
                path,
            } => {
                let items = &self.settings.create.items;
                match create_recipe_index(items, &recipe) {
                    Some(index) => {
                        let item = items[index].clone();
                        self.open_create_form(index, item, path, window, cx);
                    }
                    None => {
                        self.show_toast(format!("No create recipe {recipe:?}"), true, window, cx);
                    }
                }
            }
            Request::Settings => self.open_settings(window, cx),
            Request::Toggle | Request::Show | Request::Quit => {}
        }
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let working = matches!(
            &self.overlay,
            Some(Overlay::Progress(progress)) if progress.error.is_none() && !progress.detachable
        );
        if self.settings_view.is_some() || working {
            return;
        }
        let engine = Arc::clone(&self.engine);
        match navgator::settings::view(&engine) {
            Ok(view) => {
                let navigator = cx.weak_entity();
                self.overlay = None;
                self.apply_theme(cx);
                self.settings_view =
                    Some(cx.new(|cx| SettingsView::new(engine, navigator, view, window, cx)));
                cx.notify();
            }
            Err(error) => self.show_toast(error, true, window, cx),
        }
    }

    pub fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_view = None;
        self.set_overlay(None, window, cx);
        self.reload(window, cx);
        cx.notify();
    }

    // -------------------------------------------------------------- tasks

    /// Run `work` off the UI thread. A progress overlay appears when it takes
    /// a moment; an error stays on screen until the user closes it.
    #[allow(clippy::too_many_arguments)]
    fn run_task(
        &mut self,
        title: String,
        first: String,
        detachable: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&mut dyn FnMut(String)) -> Result<String, String> + Send + 'static,
        done: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let task = self.next_id();
        if !detachable {
            self.busy_tasks += 1;
        }
        self.set_overlay(
            Some(Overlay::Progress(Progress {
                task,
                form: None,
                title: title.clone(),
                messages: vec![first],
                error: None,
                detachable,
                visible: false,
            })),
            window,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PROGRESS_DELAY).await;
            this.update(cx, |this, cx| {
                if let Some(progress) = this.progress(task) {
                    progress.visible = true;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();

        let (messages, mut incoming) = tokio::sync::mpsc::unbounded_channel::<String>();
        let work = cx.background_spawn(async move {
            // A closed channel means the app quits; the work still finishes.
            work(&mut |text| {
                let _ = messages.send(text);
            })
        });
        cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
            while let Some(text) = incoming.recv().await {
                this.update(cx, |this, cx| {
                    if let Some(progress) = this.progress(task) {
                        progress.messages.push(text);
                        cx.notify();
                    }
                })
                .ok();
            }
            let result = work.await;
            this.update(cx, |this, cx| {
                if !detachable {
                    this.busy_tasks -= 1;
                }
                if this.quitting && this.busy_tasks == 0 {
                    cx.quit();
                }
            })
            .ok();
            // A quitting app starts nothing new.
            let quits = this.read_with(cx, |this, _| this.quitting && this.busy_tasks == 0);
            if quits.unwrap_or(true) {
                return;
            }
            this.update_in(cx, |this, window, cx| match result {
                Ok(value) => {
                    if this.progress(task).is_some() {
                        this.overlay = None;
                        this.apply_focus(window, cx);
                        done(this, value, window, cx);
                        // Now a waiting error replaces nothing.
                        if this.is_free() {
                            this.set_overlay(None, window, cx);
                        }
                    }
                    // Otherwise the user let the task go on and does something
                    // else now; its success needs no attention.
                }
                Err(error) => {
                    if let Some(progress) = this.progress(task) {
                        progress.error = Some(error);
                        progress.visible = true;
                    } else {
                        // The user does something else now. Show the error
                        // when that is done, so it replaces nothing.
                        let text = format!("{title}: {error}");
                        this.waiting_errors.push(Progress {
                            task,
                            form: None,
                            title,
                            messages: Vec::new(),
                            error: Some(error),
                            detachable,
                            visible: true,
                        });
                        if this.is_free() {
                            this.set_overlay(None, window, cx);
                        } else {
                            this.show_toast(text, true, window, cx);
                        }
                    }
                    if !this.visible {
                        this.show(window, cx);
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn copy_error(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Overlay::Progress(Progress {
            error: Some(error), ..
        })) = &self.overlay
        {
            cx.write_to_clipboard(ClipboardItem::new_string(error.clone()));
            self.show_toast("Copied the error", false, window, cx);
        }
    }

    fn progress(&mut self, task: u64) -> Option<&mut Progress> {
        match &mut self.overlay {
            Some(Overlay::Progress(progress)) if progress.task == task => Some(progress),
            _ => None,
        }
    }

    // ------------------------------------------------------------ actions

    /// Resolve the path of `row` (default: the selection), then act on it. A
    /// remote branch becomes a checkout first.
    pub fn start_target(
        &mut self,
        action: TargetAction,
        row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An action ends with an empty navigator, which would drop the tags.
        if self.tag_edit.is_some() {
            self.show_toast("Save or cancel the tags first.", true, window, cx);
            return;
        }
        let uses_tab = row.is_none_or(|row| row == self.selected)
            && matches!(self.focus, Focus::Preview | Focus::Detail);
        if let Some(row) = row {
            self.select(row, cx);
        }
        self.pin_selection();
        let Some(row) = self.row() else { return };
        let (kind, name) = (row.kind, row_text(row));
        let Some(entry) = self.engine.entry(&row.id) else {
            return;
        };
        if matches!(kind, EntryKind::RemoteBranch) {
            let behavior = self.settings.branch.on_select;
            let verb = match behavior {
                BranchSelectBehavior::Worktree => "Creating",
                BranchSelectBehavior::Checkout => "Checking out",
            };
            let engine = Arc::clone(&self.engine);
            self.run_task(
                format!("{verb} {name}"),
                "Starting".to_string(),
                false,
                window,
                cx,
                move |progress| engine.select_branch(&entry, behavior, progress),
                move |this, path, window, cx| {
                    this.forget_previews(cx);
                    this.dispatch(action, path, window, cx);
                },
            );
            return;
        }
        let tab = uses_tab.then(|| self.active_tab()).flatten();
        let tab = tab.map(|tab| tab.path);
        self.with_target(entry, tab, window, cx, move |this, path, window, cx| {
            this.dispatch(action, path, window, cx);
        });
    }

    /// Find the path that actions run on, then go on with it. Only a project
    /// whose worktree is not known yet has to wait for git.
    fn with_target(
        &mut self,
        entry: NavigateEntry,
        tab: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if tab.is_some() || !matches!(entry.kind, NavigateEntryKind::Project) {
            return then(self, target_path(&entry, tab), window, cx);
        }
        let known = self
            .targets
            .get(&entry.id)
            .filter(|slot| slot.epoch == Some(self.epoch))
            .and_then(|slot| slot.value.clone());
        if let Some(path) = known {
            return then(self, path.to_string(), window, cx);
        }
        self.resolving += 1;
        let resolving = self.resolving;
        cx.spawn_in(window, async move |this, cx| {
            let path = cx
                .background_spawn(async move { target_path(&entry, None) })
                .await;
            this.update_in(cx, |this, window, cx| {
                // The user went on to something else meanwhile.
                let busy = this.overlay.is_some() || this.settings_view.is_some();
                if this.resolving == resolving && this.visible && !busy {
                    then(this, path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn dispatch(
        &mut self,
        action: TargetAction,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = &self.settings.actions.items;
        let definition = match &action {
            TargetAction::Picker => None,
            TargetAction::Primary => visible_actions(&self.settings.actions, &path, "", true)
                .first()
                .map(|&index| items[index].clone()),
            TargetAction::Configured(id) => items
                .iter()
                .find(|item| item.id.as_ref() == Some(id))
                .cloned(),
        };
        match definition {
            Some(definition) => self.run_action(definition, path, window, cx),
            None => self.open_actions(path, window, cx),
        }
    }

    /// The label of the action that Enter runs, for the footer.
    fn primary_label(&self) -> Option<String> {
        // From the search, Enter opens the default worktree, not the tab.
        let row = self.row()?;
        let tab = || self.active_tab().map(|tab| tab.path);
        let path = match (self.focus, row.kind) {
            (Focus::Search, EntryKind::Project) => self
                .targets
                .get(&row.id)
                .and_then(|slot| slot.value.as_deref().cloned())
                .or_else(tab),
            (Focus::Search, _) => None,
            _ => tab(),
        }
        .unwrap_or_else(|| row.metadata_path.clone());
        let actions = &self.settings.actions;
        let index = *visible_actions(actions, &path, "", true).first()?;
        Some(actions.items[index].label.clone())
    }

    pub fn open_actions(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let settings = Arc::clone(&self.settings);
        let visible = visible_actions(&settings.actions, &path, "", true);
        self.picker_scroll.scroll_to_item(0);
        self.set_overlay(
            Some(Overlay::Actions {
                settings,
                path,
                query: String::new(),
                selected: 0,
                visible,
            }),
            window,
            cx,
        );
    }

    pub fn run_action(
        &mut self,
        action: ActionDefinition,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An open picker keeps its own settings.
        let settings = match &self.overlay {
            Some(Overlay::Actions { settings, .. }) => settings,
            _ => &self.settings,
        };
        let terminal = settings.app.terminal.clone();
        let engine = Arc::clone(&self.engine);
        self.run_task(
            format!("Running {}", action.label),
            path.clone(),
            true,
            window,
            cx,
            move |_| {
                let runnable = if matches!(action.kind, ActionKind::Navigate) {
                    platform::shell_in(&path, terminal.as_deref())?
                } else if action.terminal {
                    let runnable = resolve_runnable(&action, &path)?;
                    platform::in_terminal(runnable, terminal.as_deref())?
                } else {
                    resolve_runnable(&action, &path)?
                };
                let output = run_captured(runnable)?;
                engine.record_run(&path)?;
                Ok(output)
            },
            // Running an action is a deliberate choice: the user is done with
            // the navigator.
            |this, _output, window, cx| this.dismiss(true, window, cx),
        );
    }

    pub fn delete_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pin_selection();
        let Some(row) = self.row() else { return };
        if !matches!(row.kind, EntryKind::Worktree) {
            return;
        }
        let name = row_text(row);
        let Some(entry) = self.engine.entry(&row.id) else {
            return;
        };
        let engine = Arc::clone(&self.engine);
        self.run_task(
            format!("Delete {name}"),
            "Starting safety checks".to_string(),
            false,
            window,
            cx,
            move |progress| engine.delete_worktree(&entry, progress),
            |this, path, window, cx| {
                this.forget_previews(cx);
                this.show_toast(format!("Deleted {path}"), false, window, cx);
            },
        );
    }

    /// The checkouts on disk changed; load every preview again.
    fn forget_previews(&mut self, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.previews.clear();
        self.opened = None;
        self.selection_changed(cx);
    }

    pub fn toggle_remotes(&mut self, cx: &mut Context<Self>) {
        self.pin_selection();
        self.remotes = !self.remotes;
        self.remote_note = None;
        if self.remotes {
            match self.row().and_then(|row| self.engine.entry(&row.id)) {
                Some(entry) => self.engine.load_remote_branches(entry),
                None => self.remote_note = Some("No repo selected".to_string()),
            }
        }
        self.refresh(cx);
    }

    /// Every sort mode at once. The key goes through them one by one.
    pub fn show_sort(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Another order moves the selection off the project of the editor.
        if self.tag_edit.is_some() {
            self.show_toast("Save or cancel the tags first.", true, window, cx);
            return;
        }
        let selected = SortMode::ALL.iter().position(|mode| *mode == self.sort);
        self.set_overlay(Some(Overlay::Sort(selected.unwrap_or(0))), window, cx);
    }

    pub fn choose_sort(&mut self, sort: SortMode, window: &mut Window, cx: &mut Context<Self>) {
        self.set_overlay(None, window, cx);
        self.set_sort(sort, cx);
    }

    /// Read everything again now, not only when the panel shows.
    pub fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.selection_changed(cx);
        self.reload(window, cx);
        self.show_toast("Reading the projects again", false, window, cx);
    }

    pub fn set_sort(&mut self, sort: SortMode, cx: &mut Context<Self>) {
        self.sort = sort;
        self.stick_to_first = true;
        self.refresh(cx);
    }

    pub fn copy_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = matches!(self.focus, Focus::Preview | Focus::Detail)
            .then(|| self.active_tab())
            .flatten()
            .map(|tab| tab.path);
        let Some(entry) = self.row().and_then(|row| self.engine.entry(&row.id)) else {
            return;
        };
        self.with_target(entry, tab, window, cx, |this, path, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
            this.show_toast(format!("Copied {path}"), false, window, cx);
        });
    }

    // --------------------------------------------------------------- tags

    pub fn filter_by_tag(&mut self, tag: &str, window: &mut Window, cx: &mut Context<Self>) {
        let query = toggle_tag_filter(&self.query, tag);
        self.set_query(query, window, cx);
        self.set_focus(Focus::Search, window, cx);
    }

    pub fn edit_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pin_selection();
        let Some(row) = self.row() else { return };
        let path = row.metadata_path.clone();
        let tags = row.tags.iter().map(|tag| tag.name.clone()).collect();
        let suggestions = collect_tag_suggestions(&self.engine.store().tags);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("new tag"));
        // The known tags below follow the typed text.
        let subscription = cx.subscribe(&input, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.tag_edit = Some(TagEdit {
            path,
            tags,
            input,
            suggestions,
            _subscription: subscription,
        });
        self.set_focus(Focus::TagEdit, window, cx);
    }

    /// Known tags that contain the typed text and are not set yet.
    pub fn tag_suggestions(&self, cx: &gpui::App) -> Vec<String> {
        let Some(edit) = &self.tag_edit else {
            return Vec::new();
        };
        let typed = edit.input.read(cx).value().trim().to_lowercase();
        edit.suggestions
            .iter()
            .filter(|tag| !edit.tags.contains(tag) && tag.to_lowercase().contains(&typed))
            .cloned()
            .collect()
    }

    pub fn add_tag(&mut self, tag: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.tag_edit {
            if !edit.tags.contains(&tag) {
                edit.tags.push(tag);
            }
            let input = edit.input.clone();
            input.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
            cx.notify();
        }
    }

    pub fn remove_last_tag(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.tag_edit {
            edit.tags.pop();
            cx.notify();
        }
    }

    pub fn remove_tag(&mut self, tag: &str, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.tag_edit {
            edit.tags.retain(|kept| kept != tag);
            cx.notify();
        }
    }

    /// Turn the typed text into a tag; a known tag that starts with it wins.
    pub fn commit_tag_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.tag_edit else { return };
        let raw = edit.input.read(cx).value().trim().to_string();
        if raw.is_empty() {
            return;
        }
        let lower = raw.to_lowercase();
        let chosen = edit
            .suggestions
            .iter()
            .find(|tag| tag.to_lowercase().starts_with(&lower))
            .cloned()
            .unwrap_or(raw);
        self.add_tag(chosen, window, cx);
    }

    pub fn save_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_tag_input(window, cx);
        let Some(edit) = &self.tag_edit else { return };
        // Keep the editor open when the write fails, so no tag gets lost.
        match self.engine.save_tags(edit.path.clone(), edit.tags.clone()) {
            Ok(()) => self.close_tags(window, cx),
            Err(error) => self.show_toast(error, true, window, cx),
        }
    }

    pub fn close_tags(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // This drops the editor and shows an error that waited for it.
        self.set_focus(Focus::Preview, window, cx);
    }

    // ------------------------------------------------------------- create

    pub fn open_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.create.items.is_empty() {
            return;
        }
        self.pin_selection();
        let tab = matches!(self.focus, Focus::Preview | Focus::Detail)
            .then(|| self.active_tab())
            .flatten()
            .map(|tab| tab.path);
        match self.row().and_then(|row| self.engine.entry(&row.id)) {
            None => self.open_create_picker(None, window, cx),
            Some(entry) => self.with_target(entry, tab, window, cx, |this, path, window, cx| {
                this.open_create_picker(Some(path), window, cx);
            }),
        }
    }

    fn open_create_picker(
        &mut self,
        path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.picker_scroll.scroll_to_item(0);
        self.set_overlay(
            Some(Overlay::CreatePicker {
                settings: Arc::clone(&self.settings),
                path,
                query: String::new(),
                selected: 0,
            }),
            window,
            cx,
        );
    }

    pub fn open_create_form(
        &mut self,
        index: usize,
        item: CreateDefinition,
        path: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if item.prompts.is_empty() {
            self.start_create(item, path, Vec::new(), window, cx);
            return;
        }
        let settled = initial_prompt_values(&item, path.as_deref());
        let inputs = settled
            .iter()
            .map(|value| cx.new(|cx| InputState::new(window, cx).default_value(value.clone())))
            .collect::<Vec<Entity<InputState>>>();
        let subscriptions = inputs
            .iter()
            .enumerate()
            .map(|(prompt, input)| {
                cx.subscribe_in(
                    input,
                    window,
                    move |this, _, event, window, cx| match event {
                        InputEvent::Change => this.create_input_changed(prompt, window, cx),
                        InputEvent::Focus => this.activate_prompt(prompt, cx),
                        _ => {}
                    },
                )
            })
            .collect();
        self.set_overlay(
            Some(Overlay::CreateForm(Box::new(CreateForm {
                item,
                index,
                path,
                settled,
                inputs,
                active: 0,
                error: None,
                suggestions: Vec::new(),
                suggestion: 0,
                completions: false,
                _subscriptions: subscriptions,
            }))),
            window,
            cx,
        );
        self.load_suggestions(cx);
    }

    fn form(&mut self) -> Option<&mut CreateForm> {
        match &mut self.overlay {
            Some(Overlay::CreateForm(form)) => Some(form),
            _ => None,
        }
    }

    fn form_values(&self, cx: &gpui::App) -> Vec<String> {
        match &self.overlay {
            Some(Overlay::CreateForm(form)) => form
                .inputs
                .iter()
                .map(|input| input.read(cx).value().to_string())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Move to another prompt. The completions of the old one go.
    fn activate_prompt(&mut self, prompt: usize, cx: &mut Context<Self>) {
        let Some(form) = self.form() else { return };
        if form.active != prompt {
            form.active = prompt;
            form.completions = false;
            form.suggestion = 0;
            form.suggestions.clear();
            self.load_suggestions(cx);
            cx.notify();
        }
    }

    /// Later prompts can take their default from earlier values.
    fn create_input_changed(&mut self, prompt: usize, window: &mut Window, cx: &mut Context<Self>) {
        let values = self.form_values(cx);
        let Some(form) = self.form() else { return };
        form.error = None;
        let filled = refill_dependent_defaults(
            &form.item,
            form.path.as_deref(),
            &form.settled,
            &values,
            prompt,
        );
        form.settled.clone_from(&filled);
        let changed = form
            .inputs
            .iter()
            .zip(filled)
            .zip(&values)
            .filter(|((_, new), old)| new != *old)
            .map(|((input, new), _)| (input.clone(), new))
            .collect::<Vec<_>>();
        for (input, value) in changed {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.load_suggestions(cx);
        cx.notify();
    }

    /// Look up completions for the active path prompt. The old ones stay on
    /// screen meanwhile, but only an answer for the current text counts.
    fn load_suggestions(&mut self, cx: &mut Context<Self>) {
        let values = self.form_values(cx);
        let Some(form) = self.form() else { return };
        let active = form.active;
        let is_path = form
            .item
            .prompts
            .get(active)
            .is_some_and(|prompt| prompt.kind == CreatePromptKind::Path);
        if !is_path {
            form.suggestions.clear();
            form.completions = false;
            return;
        }
        let value = values.get(active).cloned().unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let input = value.clone();
            let suggestions = cx
                .background_spawn(async move { path_suggestions_for_input(&input) })
                .await;
            this.update(cx, |this, cx| {
                if this.form_values(cx).get(active) != Some(&value) {
                    return;
                }
                if let Some(form) = this.form().filter(|form| form.active == active) {
                    form.suggestion = form.suggestion.min(suggestions.len().saturating_sub(1));
                    form.completions &= !suggestions.is_empty();
                    form.suggestions = suggestions;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn accept_suggestion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form() else { return };
        let Some(value) = form.suggestions.get(index).map(|item| item.value.clone()) else {
            return;
        };
        form.completions = false;
        let (input, active) = (form.inputs[form.active].clone(), form.active);
        input.update(cx, |input, cx| {
            input.set_value(value, window, cx);
            input.focus(window, cx);
        });
        self.create_input_changed(active, window, cx);
    }

    pub fn submit_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let values = self.form_values(cx);
        if let Some(form) = self.form() {
            let (item, path) = (form.item.clone(), form.path.clone());
            self.start_create(item, path, values, window, cx);
        }
    }

    fn start_create(
        &mut self,
        item: CreateDefinition,
        path: Option<String>,
        raw: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let values = match validate_create_values(&item, &raw) {
            Ok(values) => values,
            Err(missing) => {
                self.activate_prompt(missing.prompt_index, cx);
                if let Some(form) = self.form() {
                    form.error = Some(missing.message);
                    self.apply_focus(window, cx);
                    cx.notify();
                }
                return;
            }
        };
        let form = match self.overlay.take() {
            Some(Overlay::CreateForm(form)) => Some(form),
            _ => None,
        };
        let engine = Arc::clone(&self.engine);
        self.run_task(
            format!("Creating {}", item.label),
            "Starting create recipe".to_string(),
            false,
            window,
            cx,
            move |progress| engine.create(&item, path.as_deref(), &values, progress),
            |this, path, window, cx| {
                this.forget_previews(cx);
                this.show_toast(format!("Created {path}"), false, window, cx);
                this.open_actions(path, window, cx);
            },
        );
        if let Some(Overlay::Progress(progress)) = &mut self.overlay {
            progress.form = form;
        }
    }

    // --------------------------------------------------------------- keys

    pub fn context(&self) -> BindingContext {
        match &self.overlay {
            None => self.focus.context(),
            Some(Overlay::Actions { .. }) => BindingContext::ActionPicker,
            Some(Overlay::CreatePicker { .. } | Overlay::Themes(_) | Overlay::Sort(_)) => {
                BindingContext::CreatePicker
            }
            Some(Overlay::CreateForm(form)) if form.completions => {
                BindingContext::CreateCompletions
            }
            Some(Overlay::CreateForm(_)) => BindingContext::CreateForm,
            Some(Overlay::Progress(progress)) if progress.error.is_none() => {
                BindingContext::ProgressOverlay
            }
            Some(Overlay::Progress(_) | Overlay::Keys) => BindingContext::ErrorOverlay,
        }
    }

    /// Handle a key before any widget sees it. Returns false to let the
    /// focused text input have it.
    pub fn on_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(settings) = self.settings_view.clone() {
            return settings.update(cx, |settings, cx| settings.on_key(keystroke, window, cx));
        }
        // A key press replaces an Enter that still waits for git.
        self.resolving += 1;
        let Some(event) = keys::key_event(keystroke) else {
            return false;
        };
        if keystroke.key == "f1" {
            let next = match self.overlay {
                None => Some(Overlay::Keys),
                Some(Overlay::Keys) => None,
                Some(_) => return true,
            };
            self.set_overlay(next, window, cx);
            return true;
        }
        // The usual macOS keys work next to the configured ones.
        if keystroke.modifiers.platform && keystroke.key == "w" {
            self.dismiss(false, window, cx);
            return true;
        }
        if keystroke.modifiers.platform && self.overlay.is_none() {
            match keystroke.key.as_str() {
                "," => {
                    self.open_settings(window, cx);
                    return true;
                }
                "r" => {
                    self.read_again(window, cx);
                    return true;
                }
                "t" => {
                    self.show_themes(window, cx);
                    return true;
                }
                "k" => {
                    self.start_target(TargetAction::Picker, None, window, cx);
                    return true;
                }

                _ => {}
            }
        }
        let target = self
            .settings
            .keymap
            .resolve(self.context(), &event)
            .cloned();
        if self.overlay.is_some() {
            return self.on_overlay_key(keystroke, target, window, cx);
        }
        self.on_navigator_key(keystroke, &event, target, window, cx)
    }

    fn on_overlay_key(
        &mut self,
        keystroke: &Keystroke,
        target: Option<BindingTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let action = match &target {
            Some(BindingTarget::Core(action)) => Some(*action),
            _ => None,
        };
        let edit = || -> Option<Option<String>> {
            if target.is_some() {
                None
            } else if keystroke.key == "backspace" {
                Some(None)
            } else {
                keys::typed(keystroke).map(|text| Some(text.to_string()))
            }
        };
        let apply = |query: &mut String, edit: Option<String>| match edit {
            Some(text) => query.push_str(&text),
            None => {
                query.pop();
            }
        };
        match &mut self.overlay {
            None => return false,
            // Copy the error, as every other text on the Mac.
            Some(Overlay::Progress(progress))
                if progress.error.is_some()
                    && keystroke.modifiers.platform
                    && keystroke.key == "c" =>
            {
                self.copy_error(window, cx);
            }
            Some(Overlay::Sort(selected)) => {
                let count = SortMode::ALL.len();
                match action {
                    Some(CoreAction::Cancel) => self.set_overlay(None, window, cx),
                    Some(CoreAction::Confirm) => {
                        let mode = SortMode::ALL[*selected];
                        self.choose_sort(mode, window, cx);
                    }
                    Some(CoreAction::MoveUp | CoreAction::MoveDown) => {
                        let up = action == Some(CoreAction::MoveUp);
                        *selected = wrap(*selected, if up { -1 } else { 1 }, count);
                        self.picker_scroll.scroll_to_item(*selected);
                    }
                    _ => {}
                }
            }
            Some(Overlay::Themes(selected)) => {
                let count = AppTheme::ALL.len();
                match (action, keystroke.key.as_str()) {
                    (Some(CoreAction::Cancel), _) => self.set_overlay(None, window, cx),
                    (Some(CoreAction::Confirm), _) => {
                        let index = *selected;
                        self.use_theme(index, window, cx);
                    }
                    (Some(CoreAction::MoveUp), _) | (_, "left") => {
                        *selected = wrap(*selected, -1, count);
                        self.apply_theme(cx);
                    }
                    (Some(CoreAction::MoveDown), _) | (_, "right" | "tab" | "t") => {
                        *selected = wrap(*selected, 1, count);
                        self.apply_theme(cx);
                    }
                    _ => {}
                }
            }
            Some(Overlay::Keys) => {
                if matches!(
                    action,
                    Some(CoreAction::Cancel | CoreAction::Back | CoreAction::DismissOverlay)
                ) {
                    self.set_overlay(None, window, cx);
                } else {
                    self.scroll_overlay(keystroke, window);
                }
            }
            Some(Overlay::Progress(progress)) => {
                // A git or create task cannot stop; an action can go on alone.
                let closable = progress.error.is_some() || progress.detachable;
                let close = matches!(
                    action,
                    Some(CoreAction::Cancel | CoreAction::Back | CoreAction::DismissOverlay)
                ) || (progress.detachable && keystroke.key == "escape");
                if closable && close {
                    self.close_overlay(window, cx);
                } else {
                    self.scroll_overlay(keystroke, window);
                }
            }
            Some(Overlay::Actions {
                settings,
                path,
                query,
                selected,
                visible,
            }) => match action {
                Some(CoreAction::Cancel) => self.set_overlay(None, window, cx),
                Some(CoreAction::MoveUp | CoreAction::MoveDown) => {
                    let delta = if action == Some(CoreAction::MoveUp) {
                        -1
                    } else {
                        1
                    };
                    *selected = wrap(*selected, delta, visible.len());
                    self.picker_scroll.scroll_to_item(*selected);
                }
                Some(CoreAction::Run | CoreAction::RunAndClose) => {
                    if let Some(&index) = visible.get(*selected) {
                        let action = settings.actions.items[index].clone();
                        let path = path.clone();
                        self.run_action(action, path, window, cx);
                    }
                }
                _ => {
                    if let Some(edit) = edit() {
                        apply(query, edit);
                        *visible = visible_actions(&settings.actions, path, query, true);
                        *selected = (*selected).min(visible.len().saturating_sub(1));
                    }
                }
            },
            Some(Overlay::CreatePicker {
                settings,
                path,
                query,
                selected,
            }) => {
                let items = &settings.create.items;
                let visible = filtered_create_indexes(items, query);
                match action {
                    Some(CoreAction::Cancel) => self.set_overlay(None, window, cx),
                    Some(CoreAction::MoveUp | CoreAction::MoveDown) => {
                        let delta = if action == Some(CoreAction::MoveUp) {
                            -1
                        } else {
                            1
                        };
                        *selected = wrap(*selected, delta, visible.len());
                        self.picker_scroll.scroll_to_item(*selected);
                    }
                    Some(CoreAction::Confirm) => {
                        if let Some(&index) = visible.get(*selected) {
                            let (item, path) = (items[index].clone(), path.clone());
                            self.open_create_form(index, item, path, window, cx);
                        }
                    }
                    _ => {
                        if let Some(edit) = edit() {
                            apply(query, edit);
                            let count = filtered_create_indexes(items, query).len();
                            *selected = (*selected).min(count.saturating_sub(1));
                        }
                    }
                }
            }
            Some(Overlay::CreateForm(form)) => {
                let count = form.inputs.len();
                match action {
                    Some(CoreAction::Back) => {
                        let settings = Arc::clone(&self.settings);
                        let last = settings.create.items.len().saturating_sub(1);
                        let (path, selected) = (form.path.clone(), form.index.min(last));
                        self.set_overlay(
                            Some(Overlay::CreatePicker {
                                settings,
                                path,
                                query: String::new(),
                                selected,
                            }),
                            window,
                            cx,
                        );
                    }
                    Some(CoreAction::Cancel) => self.set_overlay(None, window, cx),
                    Some(CoreAction::Confirm) => self.submit_create(window, cx),
                    Some(CoreAction::Accept) => {
                        let index = form.suggestion;
                        self.accept_suggestion(index, window, cx);
                    }
                    Some(CoreAction::MoveRight) => {
                        // Inside the text, Right moves the cursor.
                        let input = form.inputs[form.active].read(cx);
                        if input.cursor() < input.value().len() || form.suggestions.is_empty() {
                            return false;
                        }
                        form.completions = true;
                    }
                    Some(CoreAction::MoveLeft) => {
                        if !form.completions {
                            return false;
                        }
                        form.completions = false;
                    }
                    Some(CoreAction::MoveUp | CoreAction::MoveDown) => {
                        let delta = if action == Some(CoreAction::MoveUp) {
                            -1
                        } else {
                            1
                        };
                        if form.completions {
                            form.suggestion = wrap(form.suggestion, delta, form.suggestions.len());
                            self.completion_scroll.scroll_to_item(form.suggestion);
                        } else {
                            let next = wrap(form.active, delta, count);
                            form.error = None;
                            self.activate_prompt(next, cx);
                            self.apply_focus(window, cx);
                        }
                    }
                    Some(CoreAction::ClearInput) => {
                        let (input, active) = (form.inputs[form.active].clone(), form.active);
                        input.update(cx, |input, cx| input.set_value("", window, cx));
                        self.create_input_changed(active, window, cx);
                    }
                    // Other keys type into the active input.
                    _ => return target.is_some(),
                }
            }
        }
        cx.notify();
        true
    }

    fn on_navigator_key(
        &mut self,
        keystroke: &Keystroke,
        event: &KeyEvent,
        target: Option<BindingTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let action = match &target {
            Some(BindingTarget::Disabled) => return true,
            Some(BindingTarget::Core(action)) => Some(*action),
            Some(BindingTarget::Configured(id)) => {
                self.start_target(TargetAction::Configured(id.clone()), None, window, cx);
                return true;
            }
            None => None,
        };
        if self.focus == Focus::TagEdit {
            return self.on_tag_key(action, window, cx);
        }
        match action {
            Some(CoreAction::Navigate) => {
                self.start_target(TargetAction::Primary, None, window, cx);
            }
            Some(CoreAction::Actions) => {
                self.start_target(TargetAction::Picker, None, window, cx);
            }
            Some(CoreAction::Create) => self.open_create(window, cx),
            Some(CoreAction::CopyPath) => self.copy_path(window, cx),
            Some(CoreAction::DeleteWorktree) => self.delete_worktree(window, cx),
            Some(CoreAction::ToggleRemotes) => self.toggle_remotes(cx),
            Some(CoreAction::EditTags) => self.edit_tags(window, cx),
            Some(CoreAction::CycleSort) => self.set_sort(self.sort.next(), cx),
            Some(CoreAction::Cancel) => {
                if self.focus != Focus::Search {
                    self.set_focus(Focus::Search, window, cx);
                } else if !self.query.is_empty() {
                    self.set_query(String::new(), window, cx);
                } else {
                    self.dismiss(true, window, cx);
                }
            }
            _ => {
                return match self.focus {
                    Focus::Search => self.on_search_key(keystroke, action, window, cx),
                    Focus::Preview => self.on_preview_key(keystroke, event, action, window, cx),
                    _ => self.on_detail_key(action, window, cx),
                }
            }
        }
        true
    }

    fn on_search_key(
        &mut self,
        keystroke: &Keystroke,
        action: Option<CoreAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            Some(CoreAction::MoveUp) => self.select(self.selected.saturating_sub(1), cx),
            Some(CoreAction::MoveDown) => self.select(self.selected + 1, cx),

            Some(CoreAction::MoveRight) => {
                let input = self.search.read(cx);
                if input.cursor() < input.value().len() {
                    return false;
                }
                self.pin_selection();
                self.set_focus(Focus::Preview, window, cx);
            }
            Some(CoreAction::ClearInput) => self.set_query(String::new(), window, cx),
            Some(action @ (CoreAction::MoveHome | CoreAction::MoveEnd)) => {
                self.search.update(cx, |input, cx| {
                    let at = match action {
                        CoreAction::MoveHome => 0,
                        _ => input.value().len(),
                    };
                    input.set_selected_range(at..at, cx);
                });
            }
            // Keys that the config leaves free move through a long list.
            None => {
                let last = self.results.rows.len().saturating_sub(1);
                let page = self.page_rows();
                let next = match (keystroke.key.as_str(), keystroke.modifiers.platform) {
                    ("pageup", false) => self.selected.saturating_sub(page),
                    ("pagedown", false) => (self.selected + page).min(last),
                    ("up", true) => 0,
                    ("down", true) => last,
                    _ => return false,
                };
                self.select(next, cx);
            }
            _ => return false,
        }
        true
    }

    /// The rows that fit in the list, less one, so the eye keeps a landmark.
    fn page_rows(&self) -> usize {
        let list = self.list_scroll.0.borrow();
        let rows = list.last_item_size.map_or(10., |size| {
            let count = self.results.rows.len().max(1) as f32;
            size.item.height / (size.contents.height / count)
        });
        (rows as usize).saturating_sub(1).max(1)
    }

    /// Scroll a panel. Returns false when it is already at that end.
    fn scroll(handle: &ScrollHandle, action: CoreAction, line: Pixels) -> bool {
        let (offset, max) = (handle.offset().y, handle.max_offset().y.abs());
        let page = handle.bounds().size.height * 0.9;
        let next = match action {
            CoreAction::MoveUp => offset + line * 3.,
            CoreAction::MoveDown => offset - line * 3.,
            CoreAction::PageUp => offset + page,
            CoreAction::PageDown => offset - page,
            CoreAction::MoveHome => px(0.),
            CoreAction::MoveEnd => -max,
            _ => return false,
        }
        .clamp(-max, px(0.));
        let moved = (next - offset).abs() > px(0.5);
        handle.set_offset(gpui::point(px(0.), next));
        moved
    }

    fn on_preview_key(
        &mut self,
        keystroke: &Keystroke,
        event: &KeyEvent,
        action: Option<CoreAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let line = window.rem_size() * 1.3;
        match action {
            Some(CoreAction::ClearInput) => {
                if !self.worktree_filter.is_empty() {
                    self.worktree_filter.clear();
                    self.select_tab(0, cx);
                }
            }
            Some(CoreAction::MoveLeft) => {
                if !self.move_tab(-1, cx) {
                    self.set_focus(Focus::Search, window, cx);
                }
            }
            Some(CoreAction::MoveRight) => {
                if !self.move_tab(1, cx) && !self.detail_tabs().is_empty() {
                    self.set_focus(Focus::Detail, window, cx);
                }
            }
            Some(CoreAction::MoveUp) => {
                if !Self::scroll(&self.preview_scroll, CoreAction::MoveUp, line)
                    && !self.move_tab(-1, cx)
                {
                    self.set_focus(Focus::Search, window, cx);
                }
            }
            Some(CoreAction::MoveDown) => {
                if !Self::scroll(&self.preview_scroll, CoreAction::MoveDown, line)
                    && !self.move_tab(1, cx)
                    && !self.detail_tabs().is_empty()
                {
                    self.set_focus(Focus::Detail, window, cx);
                }
            }
            Some(action) => {
                Self::scroll(&self.preview_scroll, action, line);
            }
            // Typing filters the worktree tabs by label or path.
            None => {
                if event.code == crossterm::event::KeyCode::Backspace {
                    // Without a filter, the worktree stays.
                    if self.worktree_filter.pop().is_none() {
                        return true;
                    }
                } else if let Some(text) = keys::typed(keystroke) {
                    self.worktree_filter.push_str(text);
                } else {
                    return false;
                }
                self.select_tab(0, cx);
            }
        }
        cx.notify();
        true
    }

    fn on_detail_key(
        &mut self,
        action: Option<CoreAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let line = window.rem_size() * 1.3;
        match action {
            Some(CoreAction::MoveLeft) => match self.detail_index() {
                0 => self.set_focus(Focus::Preview, window, cx),
                index => self.select_detail(index - 1, cx),
            },
            Some(CoreAction::MoveRight) => {
                let next = self.detail_index() + 1;
                if next < self.detail_tabs().len() {
                    self.select_detail(next, cx);
                } else {
                    self.set_focus(Focus::Preview, window, cx);
                }
            }
            Some(CoreAction::MoveUp) => {
                if !Self::scroll(&self.detail_scroll, CoreAction::MoveUp, line) {
                    self.set_focus(Focus::Preview, window, cx);
                }
            }
            Some(action) => {
                Self::scroll(&self.detail_scroll, action, line);
            }
            None => return false,
        }
        cx.notify();
        true
    }

    fn on_tag_key(
        &mut self,
        action: Option<CoreAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = &mut self.tag_edit else {
            return false;
        };
        match action {
            Some(CoreAction::Confirm) => self.save_tags(window, cx),
            Some(CoreAction::Accept) => self.commit_tag_input(window, cx),
            Some(CoreAction::RemoveLastTag) => {
                // With text in the input, Backspace edits the text instead.
                if !edit.input.read(cx).value().is_empty() {
                    return false;
                }
                self.remove_last_tag(cx);
            }
            Some(CoreAction::ClearInput) => {
                let input = edit.input.clone();
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
            Some(CoreAction::Cancel) => self.close_tags(window, cx),
            Some(CoreAction::CopyPath) => self.copy_path(window, cx),
            // Sorting would move the selection off the edited project.
            Some(CoreAction::CycleSort) => {}
            _ => return false,
        }
        true
    }

    /// Route every keystroke of the window through `on_key`.
    pub fn intercept_keys(this: &WeakEntity<Self>, cx: &mut gpui::App) -> Subscription {
        let this = this.clone();
        cx.intercept_keystrokes(move |event, window, cx| {
            let handled = this
                .update(cx, |this, cx| this.on_key(&event.keystroke, window, cx))
                .unwrap_or(false);
            if handled {
                cx.stop_propagation();
            }
        })
    }

    pub fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let running = matches!(
            &self.overlay,
            Some(Overlay::Progress(progress)) if progress.error.is_none() && !progress.detachable
        );
        if !running {
            let form = match &mut self.overlay {
                Some(Overlay::Progress(progress)) => progress.form.take(),
                _ => None,
            };
            let form = form.map(|mut form| {
                // They may belong to an older text.
                form.suggestions.clear();
                form.completions = false;
                Overlay::CreateForm(form)
            });
            self.set_overlay(form, window, cx);
            self.load_suggestions(cx);
        }
    }

    /// Scroll the keys list or a long error.
    fn scroll_overlay(&self, keystroke: &Keystroke, window: &Window) {
        let action = match keystroke.key.as_str() {
            "up" => CoreAction::MoveUp,
            "down" => CoreAction::MoveDown,
            "pageup" => CoreAction::PageUp,
            "pagedown" => CoreAction::PageDown,
            "home" => CoreAction::MoveHome,
            "end" => CoreAction::MoveEnd,
            _ => return,
        };
        Self::scroll(&self.overlay_scroll, action, window.rem_size() * 1.3);
    }

    /// A click on the page itself or on a button takes the keyboard from the
    /// input that should have it. Give it back once the click is done.
    pub fn keep_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            this.update(cx, |this, cx| {
                if this.settings_view.is_none() && this.root_focus.is_focused(window) {
                    this.apply_focus(window, cx);
                }
            })
            .ok();
        });
    }

    /// The details of the active worktree still load. The panel keeps its
    /// place meanwhile, so the files do not jump.
    pub fn details_pending(&self) -> bool {
        match self.active_tab() {
            Some(tab) => self
                .pages
                .get(&tab.path)
                .is_none_or(|slot| slot.value.is_none()),
            None => self.preview().is_none() && self.row().is_some(),
        }
    }

    pub fn show_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_overlay(Some(Overlay::Keys), window, cx);
    }
}

fn today() -> String {
    let now = navgator::metadata::format_epoch_minutes(gator::xdg::unix_timestamp() as i64);
    now.split_whitespace()
        .next()
        .unwrap_or_default()
        .to_string()
}

/// The tab a result opens on: its preferred worktree, else the first tab.
fn preferred_tab(local: &navgator::engine::LocalPreview) -> usize {
    local
        .preferred_path
        .as_ref()
        .and_then(|path| local.tabs.iter().position(|tab| &tab.path == path))
        .unwrap_or(0)
}
