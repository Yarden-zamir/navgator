//! Runs the plugins, keeps what they brought, and tells the front end.
//!
//! The front end asks the host and never a plugin. Every question has an answer
//! from memory; the fresh one follows as a [`Change`] or through a callback.

mod files;
mod trial;

pub use trial::Brings;

use crate::{
    catalog::{self, Catalog, Mark, Marks, Status},
    config::{Config, Source, FILE},
    doc::Doc,
    item::{Item, ItemId},
    plugin::{
        Action, Batch, Cancel, Event, Info, Outlook, Plugin, Scan, Sink, Step, Suggestion, Tab,
        Values,
    },
    problem::Problem,
    user::{self, Yours},
    world::{Place, World},
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, MutexGuard, RwLock,
    },
};

const MARKS: &str = "marks.json";
const KEPT: &str = "kept.json";
/// Previews in memory. The rest stays in the cache folder.
const WARM: usize = 300;

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Read [`Host::catalog`] again.
    Catalog,
    /// Read [`Host::config`] again.
    Config,
    /// Read [`Host::plugins`] again, and ask again for actions and tabs.
    Plugins,
    /// A file in the themes folder changed.
    Themes,
    /// Something in the background failed that no other place shows.
    Trouble(Problem),
}

/// A tab with the plugin that draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct TabOf {
    pub plugin: String,
    pub tab: Tab,
}

impl TabOf {
    /// Its name in `preview.off`.
    pub fn key(&self) -> String {
        format!("{}/{}", self.plugin, self.tab.id)
    }
}

pub enum Preview {
    /// `fresh` is false for the last known state, while the new one loads.
    Doc {
        doc: Arc<Doc>,
        fresh: bool,
    },
    Done(Result<(), Problem>),
}

/// The items of one `[[sources]]` entry.
struct Found {
    /// Unique, also when two entries have the same name.
    key: String,
    source: Source,
    items: BTreeMap<ItemId, Item>,
    status: Status,
    /// Stops the scan that runs now.
    cancel: Cancel,
    /// The snapshot does not have the last changes.
    unsaved: bool,
}

/// What one scan told so far.
#[derive(Default)]
struct Seen {
    put: HashSet<ItemId>,
    unsure: HashSet<ItemId>,
}

#[derive(Default)]
struct State {
    found: Vec<Found>,
    marks: Marks,
    /// Items of the live search. They go with the next search.
    live: BTreeMap<ItemId, (String, Item)>,
    /// Those of a live search that the user opened or marked.
    kept: BTreeMap<ItemId, (String, Item)>,
    version: u64,
}

type Listener = Box<dyn Fn(&Change) + Send + Sync>;
type DocKey = (ItemId, String, String);
type PluginOf = (Info, Arc<dyn Plugin>);
type Plugins = Vec<PluginOf>;

pub struct Host {
    world: Arc<dyn World>,
    plugins: RwLock<Arc<Plugins>>,
    yours: Arc<Yours>,
    config: RwLock<Arc<Config>>,
    state: Mutex<State>,
    catalog: RwLock<Arc<Catalog>>,
    docs: Mutex<HashMap<DocKey, (u64, Arc<Doc>)>>,
    listeners: RwLock<Vec<Listener>>,
    /// A rebuild is on its way, so more news needs no other one.
    building: AtomicBool,
    /// The last live search: its cancel, and how many sources still look.
    search: Mutex<(Cancel, Arc<AtomicUsize>)>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    /// The entry that brought them. Another entry must not use them.
    source: Source,
    items: Vec<Item>,
}

impl Found {
    /// The items that a complete scan did not find. What sits below something
    /// that the scan could not look into is not among them.
    fn gone(&self, seen: &Seen) -> Vec<ItemId> {
        let unsure = |id: &ItemId| {
            let mut at = Some(id);
            // A circle of parents ends too.
            for _ in 0..32 {
                let Some(id) = at else { return false };
                if seen.unsure.contains(id) {
                    return true;
                }
                at = self.items.get(id).and_then(|item| item.parent.as_ref());
            }
            false
        };
        let missing = self.items.keys().filter(|id| !seen.put.contains(*id));
        missing.filter(|id| !unsure(id)).cloned().collect()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("no thread panics with the lock")
}

impl Host {
    /// Show the last known state, then look again behind it.
    pub fn start(world: Arc<dyn World>, plugins: Vec<Arc<dyn Plugin>>) -> Arc<Self> {
        let host = Self::open(world, plugins);
        // In this order, the first list already says that more is on its way.
        host.refresh(&[]);
        host.rebuild();
        host
    }

    /// For one short question: look only at what answers fast. A slow source
    /// shows what it brought last, or gets its first look.
    pub fn glance(world: Arc<dyn World>, plugins: Vec<Arc<dyn Plugin>>) -> Arc<Self> {
        let host = Self::open(world, plugins);
        let plugins = host.all_plugins();
        let due = |found: &Found| {
            let slow = |(info, _): &(Info, _)| info.slow && info.id == found.source.plugin;
            found.items.is_empty() || !plugins.iter().any(slow)
        };
        let due = lock(&host.state).found.iter().map(due).collect::<Vec<_>>();
        for (at, _) in due.into_iter().enumerate().filter(|(_, due)| *due) {
            host.scan(at, &[], false);
        }
        host.rebuild();
        host
    }

    fn open(world: Arc<dyn World>, plugins: Vec<Arc<dyn Plugin>>) -> Arc<Self> {
        let yours = Arc::new(Yours::default());
        let mut all: Vec<Arc<dyn Plugin>> = vec![Arc::clone(&yours) as _];
        all.extend(plugins);
        let host = Arc::new(Self {
            world,
            plugins: RwLock::new(Arc::new(
                all.into_iter()
                    .map(|plugin| (plugin.info(), plugin))
                    .collect(),
            )),
            yours,
            config: RwLock::new(Arc::new(Config::default())),
            state: Mutex::default(),
            catalog: RwLock::default(),
            docs: Mutex::default(),
            listeners: RwLock::default(),
            building: AtomicBool::new(false),
            search: Mutex::default(),
        });
        host.yours.serve(&host);
        match host.read_user(MARKS) {
            Ok(marks) => lock(&host.state).marks = marks,
            Err(problem) => host.tell(&Change::Trouble(problem)),
        }
        match host.read_user(KEPT) {
            Ok(kept) => lock(&host.state).kept = kept,
            Err(problem) => host.tell(&Change::Trouble(problem)),
        }
        let config = host
            .world
            .read(Place::Config, FILE)
            .and_then(|text| Config::parse(text.as_deref().unwrap_or_default()));
        let config = config.unwrap_or_else(|problem| {
            // Work with the defaults, but say so: the user wrote something else.
            host.tell(&Change::Trouble(problem));
            Config::default()
        });
        host.use_config(config);
        host
    }

    pub fn on_change(&self, listener: impl Fn(&Change) + Send + Sync + 'static) {
        self.listeners
            .write()
            .expect("the lock is fine")
            .push(Box::new(listener));
    }

    /// Pass on what the place where the host runs noticed.
    pub fn tell(&self, change: &Change) {
        for listener in self.listeners.read().expect("the lock is fine").iter() {
            listener(change);
        }
    }

    pub fn world(&self) -> &Arc<dyn World> {
        &self.world
    }

    pub fn config(&self) -> Arc<Config> {
        Arc::clone(&self.config.read().expect("the lock is fine"))
    }

    pub fn catalog(&self) -> Arc<Catalog> {
        Arc::clone(&self.catalog.read().expect("the lock is fine"))
    }

    fn all_plugins(&self) -> Arc<Plugins> {
        Arc::clone(&self.plugins.read().expect("the lock is fine"))
    }

    pub fn plugins(&self) -> impl Iterator<Item = Info> {
        let all = self.all_plugins();
        (0..all.len()).map(move |at| all[at].0.clone())
    }

    fn plugin(&self, id: &str) -> Option<Arc<dyn Plugin>> {
        self.all_plugins()
            .iter()
            .find(|(info, _)| info.id == id)
            .map(|(_, plugin)| Arc::clone(plugin))
    }

    // ------------------------------------------------------------- config

    /// Check, save and use a new config text.
    pub fn write_config(self: &Arc<Self>, text: &str) -> Result<(), Problem> {
        let config = Config::parse(text)?;
        self.world.write(Place::Config, FILE, text)?;
        self.change_config(config);
        Ok(())
    }

    /// Look again only where the change counts: another theme brings no items.
    fn change_config(self: &Arc<Self>, config: Config) {
        for at in self.use_config(config) {
            self.scan(at, &[], false);
        }
        self.later();
    }

    /// Change one value of the config, such as `look.theme`. The rest of the
    /// file stays as the user wrote it.
    pub fn set_config(self: &Arc<Self>, path: &str, value: &Value) -> Result<(), Problem> {
        let text = self.world.read(Place::Config, FILE)?.unwrap_or_default();
        self.write_config(&crate::edit::set_path(&text, path, value)?)
    }

    /// Read the file again after another program changed it.
    pub fn reload_config(self: &Arc<Self>) -> Result<(), Problem> {
        let text = self.world.read(Place::Config, FILE)?;
        let config = Config::parse(text.as_deref().unwrap_or_default())?;
        // Our own change comes back as news of the disk.
        if config != *self.config() {
            self.change_config(config);
        }
        Ok(())
    }

    fn configure<'a>(&self, config: &Config, plugins: impl IntoIterator<Item = &'a PluginOf>) {
        for (info, plugin) in plugins {
            let settings = config.plugins.get(&info.id).cloned().unwrap_or_default();
            if let Err(problem) = plugin.configure(&settings) {
                self.tell(&Change::Trouble(problem));
            }
        }
    }

    /// Gives the places in `State::found` that need a look.
    fn use_config(self: &Arc<Self>, config: Config) -> Vec<usize> {
        let config = Arc::new(config);
        let before = self.config();
        let mut due = Vec::new();
        self.yours.set(Arc::clone(&config));
        self.configure(&config, &*self.all_plugins());
        let mut state = lock(&self.state);
        let mut old = std::mem::take(&mut state.found);
        let mut names = HashMap::<&str, usize>::new();
        for source in config.sources.iter().filter(|source| !source.off) {
            let count = names.entry(source.name()).or_default();
            *count += 1;
            let key = match count {
                1 => source.name().to_string(),
                count => format!("{}-{count}", source.name()),
            };
            let known = old.iter().position(|found| found.source == *source);
            let settings = |config: &Config| config.plugins.get(&source.plugin).cloned();
            if known.is_none() || settings(&before) != settings(&config) {
                due.push(state.found.len());
            }
            let found = match known {
                Some(at) => Found {
                    key,
                    ..old.swap_remove(at)
                },
                None => {
                    let items = self.read_snapshot(&key, source);
                    Found {
                        status: Status {
                            source: source.name().to_string(),
                            plugin: source.plugin.clone(),
                            items: items.len(),
                            ..Status::default()
                        },
                        items,
                        key,
                        source: source.clone(),
                        cancel: Cancel::default(),
                        unsaved: false,
                    }
                }
            };
            state.found.push(found);
        }
        for gone in old {
            gone.cancel.cancel();
        }
        drop(state);
        *self.config.write().expect("the lock is fine") = config;
        self.tell(&Change::Config);
        due
    }

    // -------------------------------------------------------------- items

    fn snapshot_name(key: &str) -> String {
        format!("items/{}.json", file_name(key))
    }

    fn read_snapshot(&self, key: &str, source: &Source) -> BTreeMap<ItemId, Item> {
        // A cache that cannot be read is no cache.
        self.world
            .read(Place::Cache, &Self::snapshot_name(key))
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str::<Snapshot>(&text).ok())
            .filter(|snapshot| snapshot.source == *source)
            .map(|snapshot| {
                let items = snapshot.items.into_iter();
                items.map(|item| (item.id.clone(), item)).collect()
            })
            .unwrap_or_default()
    }

    fn write_snapshot(&self, at: usize) {
        let state = lock(&self.state);
        let Some(found) = state.found.get(at) else {
            return;
        };
        let snapshot = Snapshot {
            source: found.source.clone(),
            items: found.items.values().cloned().collect(),
        };
        let name = Self::snapshot_name(&found.key);
        drop(state);
        let saved = serde_json::to_string(&snapshot)
            .map_err(|error| Problem::new("Cannot save the list").because(error))
            .and_then(|text| self.world.write(Place::Cache, &name, &text));
        if let Err(problem) = saved {
            self.tell(&Change::Trouble(problem));
        }
    }

    /// Look at the sources again. With `changed`, only at these paths.
    pub fn refresh(self: &Arc<Self>, changed: &[String]) {
        self.look(changed, false);
    }

    /// Look at everything, also where a plugin thinks that it knows enough.
    pub fn renew(self: &Arc<Self>) {
        self.look(&[], true);
    }

    fn look(self: &Arc<Self>, changed: &[String], fresh: bool) {
        let count = lock(&self.state).found.len();
        for at in 0..count {
            self.scan(at, changed, fresh);
        }
        if changed.is_empty() {
            // The list says that it loads.
            self.later();
        }
    }

    fn scan(self: &Arc<Self>, at: usize, changed: &[String], fresh: bool) {
        let (key, plugin, scan, cancel) = {
            let mut state = lock(&self.state);
            // Another thread may have used a shorter config meanwhile.
            let Some(found) = state.found.get_mut(at) else {
                return;
            };
            // A full look replaces the one before; a small one runs beside it.
            if changed.is_empty() {
                found.cancel.cancel();
                found.cancel = Cancel::default();
                found.status.loading = true;
            }
            let scan = Scan {
                source: found.source.name().to_string(),
                options: Value::Object(found.source.options.clone()),
                changed: changed.to_vec(),
                search: None,
                fresh,
                trial: false,
            };
            let key = found.key.clone();
            (key, found.source.plugin.clone(), scan, found.cancel.clone())
        };
        let host = Arc::clone(self);
        let seen = Mutex::new(Seen::default());
        let partial = !changed.is_empty();
        let sink = Sink::new(cancel.clone(), move |event| {
            // A look at a few paths cannot know that the rest is gone.
            if partial && matches!(event, Event::Item(Batch::Complete)) {
                return;
            }
            host.scanned(&key, partial, &cancel, &seen, event);
        });
        match self.plugin(&plugin) {
            Some(plugin) => {
                let job = Box::new(move || plugin.scan(&scan, sink));
                self.world.spawn(false, job);
            }
            None => sink.done(Err(Problem::new(format!(
                "There is no plugin {plugin:?} for this source"
            )))),
        }
    }

    fn scanned(
        self: &Arc<Self>,
        key: &str,
        partial: bool,
        cancel: &Cancel,
        seen: &Mutex<Seen>,
        event: Event<Batch>,
    ) {
        let mut state = lock(&self.state);
        let Some(at) = state.found.iter().position(|found| found.key == key) else {
            return;
        };
        if cancel.is_cancelled() {
            return;
        }
        let found = &mut state.found[at];
        let mut finished = false;
        // Now it says what this event alone changes.
        let before = std::mem::take(&mut found.unsaved);
        // Something to show, or to take away.
        let mut news = !partial;
        match event {
            Event::Item(Batch::Put(items)) => {
                let mut seen = lock(seen);
                for item in items {
                    seen.put.insert(item.id.clone());
                    found.unsaved |= found.items.get(&item.id) != Some(&item);
                    found.items.insert(item.id.clone(), item);
                }
            }
            Event::Item(Batch::Gone(ids)) => {
                for id in ids {
                    found.unsaved |= found.items.remove(&id).is_some();
                }
            }
            Event::Item(Batch::Unsure(ids)) => lock(seen).unsure.extend(ids),
            Event::Item(Batch::Complete) => {
                let gone = found.gone(&lock(seen));
                found.unsaved |= !gone.is_empty();
                for id in gone {
                    found.items.remove(&id);
                }
            }
            Event::Done(result) => {
                if !partial {
                    found.status.loading = false;
                    found.status.problem = result.err();
                } else if let Err(problem) = result {
                    // A good look at one path does not undo what went wrong
                    // with the whole list, but a bad one counts.
                    news |= found.status.problem.as_ref() != Some(&problem);
                    found.status.problem = Some(problem);
                }
                // What a failed scan did find is true all the same.
                finished = before;
            }
        }
        news |= found.unsaved;
        found.unsaved |= before && !finished;
        found.status.items = found.items.len();
        drop(state);
        if news {
            self.later();
        }
        if finished {
            self.write_snapshot(at);
        }
    }

    /// Search beyond the lists, for example on GitHub. What it finds joins the
    /// catalog until the next search. An empty text ends the search.
    pub fn search(self: &Arc<Self>, text: &str) {
        let cancel = Cancel::default();
        let open = Arc::new(AtomicUsize::new(0));
        let new = (cancel.clone(), Arc::clone(&open));
        std::mem::replace(&mut *lock(&self.search), new).0.cancel();
        let sources = {
            let mut state = lock(&self.state);
            let had = !state.live.is_empty();
            state.live.clear();
            if text.is_empty() {
                drop(state);
                if had {
                    self.later();
                }
                return;
            }
            let found = state.found.iter();
            found.map(|found| found.source.clone()).collect::<Vec<_>>()
        };
        let sources = sources
            .into_iter()
            .filter_map(|source| Some((self.plugin(&source.plugin)?, source)))
            .collect::<Vec<_>>();
        open.store(sources.len(), Ordering::SeqCst);
        for (plugin, source) in sources {
            let name = source.name().to_string();
            let scan = Scan {
                source: name.clone(),
                options: Value::Object(source.options),
                changed: Vec::new(),
                search: Some(text.to_string()),
                fresh: false,
                trial: false,
            };
            let host = Arc::clone(self);
            let (open, stopped) = (Arc::clone(&open), cancel.clone());
            let sink = Sink::new(cancel.clone(), move |event| match event {
                Event::Item(Batch::Put(items)) => {
                    let mut state = lock(&host.state);
                    for item in items {
                        state.live.insert(item.id.clone(), (name.clone(), item));
                    }
                    drop(state);
                    host.later();
                }
                Event::Done(result) => {
                    let last = open.fetch_sub(1, Ordering::SeqCst) == 1;
                    // Nobody waits for a search that was replaced.
                    if stopped.is_cancelled() {
                        return;
                    }
                    if let Err(problem) = result {
                        host.tell(&Change::Trouble(problem));
                    }
                    if last {
                        // The front end stops to say that it searches.
                        host.later();
                    }
                }
                Event::Item(_) => {}
            });
            self.world
                .spawn(true, Box::new(move || plugin.scan(&scan, sink)));
        }
    }

    /// A live search still runs. A change of the catalog follows its end.
    pub fn searching(&self) -> bool {
        lock(&self.search).1.load(Ordering::SeqCst) > 0
    }

    /// Build the catalog soon. Many calls in a row build it once.
    fn later(self: &Arc<Self>) {
        if !self.building.swap(true, Ordering::SeqCst) {
            let host = Arc::clone(self);
            self.world.spawn(true, Box::new(move || host.rebuild()));
        }
    }

    fn rebuild(&self) {
        self.building.store(false, Ordering::SeqCst);
        let config = self.config();
        let mut state = lock(&self.state);
        state.version += 1;
        let listed = state.found.iter().flat_map(|found| {
            let name = found.source.name();
            found.items.values().map(move |item| (name, item))
        });
        let live = state
            .live
            .values()
            .chain(state.kept.values())
            .map(|(name, item)| (name.as_str(), item));
        let mut catalog = catalog::build(
            listed.chain(live),
            &state.marks,
            &config.rules,
            self.world.now(),
        );
        catalog.version = state.version;
        catalog.sources = state
            .found
            .iter()
            .map(|found| found.status.clone())
            .collect();
        // Inside the lock, so an older build never replaces a newer one.
        *self.catalog.write().expect("the lock is fine") = Arc::new(catalog);
        drop(state);
        self.tell(&Change::Catalog);
    }

    // -------------------------------------------------------------- marks

    fn read_user<T: Default + DeserializeOwned>(&self, name: &str) -> Result<T, Problem> {
        let Some(text) = self.world.read(Place::User, name)? else {
            return Ok(T::default());
        };
        serde_json::from_str(&text)
            .map_err(|error| Problem::new("Cannot read your tags and notes").because(error))
    }

    /// Change what the user said about an item. Nothing changes when it cannot
    /// be saved.
    pub fn mark(
        self: &Arc<Self>,
        id: &ItemId,
        change: impl FnOnce(&mut Mark),
    ) -> Result<(), Problem> {
        // An item that merged into another one keeps one mark.
        let id = self
            .catalog()
            .get(id)
            .map_or_else(|| id.clone(), |entry| entry.item.id.clone());
        let mut state = lock(&self.state);
        self.keep(&mut state, &id)?;
        let mut marks = state.marks.clone();
        let mark = marks.entry(id.clone()).or_default();
        change(mark);
        if *mark == Mark::default() {
            marks.remove(&id);
        }
        let text = serde_json::to_string_pretty(&marks)
            .map_err(|error| Problem::new("Cannot save your change").because(error))?;
        self.world.write(Place::User, MARKS, &text)?;
        state.marks = marks;
        drop(state);
        self.later();
        Ok(())
    }

    /// An item of the live search that the user cared for stays in the list.
    fn keep(&self, state: &mut State, id: &ItemId) -> Result<(), Problem> {
        let Some(item) = state.live.get(id).cloned() else {
            return Ok(());
        };
        let mut kept = state.kept.clone();
        kept.insert(id.clone(), item);
        let text = serde_json::to_string_pretty(&kept)
            .map_err(|error| Problem::new("Cannot save your change").because(error))?;
        self.world.write(Place::User, KEPT, &text)?;
        state.kept = kept;
        Ok(())
    }

    pub fn marked(&self, id: &ItemId) -> Mark {
        lock(&self.state).marks.get(id).cloned().unwrap_or_default()
    }

    /// The user opened the item now.
    pub fn opened(self: &Arc<Self>, id: &ItemId) -> Result<(), Problem> {
        let now = self.world.now();
        self.mark(id, |mark| mark.opened = Some(now))
    }

    // ----------------------------------------------------------- previews

    /// The tabs that the user wants to see.
    pub fn tabs(&self, item: &Item) -> Vec<TabOf> {
        let config = self.config();
        let mut tabs = self.all_tabs(item);
        tabs.retain(|tab| !config.preview.off.contains(&tab.key()));
        tabs
    }

    /// Also those that the user turned off.
    pub fn all_tabs(&self, item: &Item) -> Vec<TabOf> {
        let mut tabs = self
            .all_plugins()
            .iter()
            .flat_map(|(info, plugin)| {
                plugin.tabs(item).into_iter().map(|tab| TabOf {
                    plugin: info.id.clone(),
                    tab,
                })
            })
            .collect::<Vec<_>>();
        tabs.sort_by_key(|tab| -tab.tab.rank);
        tabs
    }

    /// The last known state of a tab, for the moment before [`Self::preview`].
    pub fn known_preview(&self, item: &Item, tab: &TabOf) -> Option<Arc<Doc>> {
        self.known_doc(&(item.id.clone(), tab.plugin.clone(), tab.tab.id.clone()))
    }

    /// The last known state comes at once, the fresh one follows. Cancel it
    /// when the user moves on.
    pub fn preview(
        self: &Arc<Self>,
        item: &Item,
        tab: &TabOf,
        answer: impl Fn(Preview) + Send + Sync + 'static,
    ) -> Cancel {
        let cancel = Cancel::default();
        let key = (item.id.clone(), tab.plugin.clone(), tab.tab.id.clone());
        if let Some(doc) = self.known_doc(&key) {
            answer(Preview::Doc { doc, fresh: false });
        }
        let host = Arc::clone(self);
        let last = Mutex::new(None);
        let sink = Sink::new(cancel.clone(), move |event| match event {
            Event::Item(doc) => {
                let doc = Arc::new(doc);
                *lock(&last) = Some(Arc::clone(&doc));
                answer(Preview::Doc { doc, fresh: true });
            }
            Event::Done(result) => {
                // Keep only what came to a good end.
                if result.is_ok() {
                    match lock(&last).take() {
                        Some(doc) => host.keep_doc(&key, doc),
                        None => host.forget_doc(&key),
                    }
                }
                answer(Preview::Done(result));
            }
        });
        match self.plugin(&tab.plugin) {
            Some(plugin) => {
                let (item, tab) = (item.clone(), tab.tab.id.clone());
                let job = Box::new(move || plugin.preview(&item, &tab, sink));
                self.world.spawn(true, job);
            }
            None => sink.done(Err(Problem::new("The plugin of this preview is gone"))),
        }
        cancel
    }

    fn doc_name((item, plugin, tab): &DocKey) -> String {
        format!(
            "previews/{}.json",
            file_name(&format!("{plugin} {tab} {item}"))
        )
    }

    fn known_doc(&self, key: &DocKey) -> Option<Arc<Doc>> {
        let mut docs = lock(&self.docs);
        let turn = docs.values().map(|(turn, _)| *turn).max().unwrap_or(0) + 1;
        if let Some((used, doc)) = docs.get_mut(key) {
            *used = turn;
            return Some(Arc::clone(doc));
        }
        let text = self.world.read(Place::Cache, &Self::doc_name(key)).ok()??;
        let doc = Arc::new(serde_json::from_str::<Doc>(&text).ok()?);
        docs.insert(key.clone(), (turn, Arc::clone(&doc)));
        Some(doc)
    }

    /// There is nothing to see any more, such as a website that is gone.
    fn forget_doc(&self, key: &DocKey) {
        if self.known_doc(key).is_some() {
            lock(&self.docs).remove(key);
            // The world has no way to delete, and an empty file is no document.
            if let Err(problem) = self.world.write(Place::Cache, &Self::doc_name(key), "") {
                self.tell(&Change::Trouble(problem));
            }
        }
    }

    fn keep_doc(&self, key: &DocKey, doc: Arc<Doc>) {
        let mut docs = lock(&self.docs);
        if docs.get(key).is_some_and(|(_, known)| *known == doc) {
            return;
        }
        let turn = docs.values().map(|(turn, _)| *turn).max().unwrap_or(0) + 1;
        docs.insert(key.clone(), (turn, Arc::clone(&doc)));
        if docs.len() > WARM {
            let oldest = docs.iter().min_by_key(|(_, (turn, _))| *turn);
            if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                docs.remove(&oldest);
            }
        }
        drop(docs);
        let saved = serde_json::to_string(&*doc)
            .map_err(|error| Problem::new("Cannot save a preview").because(error))
            .and_then(|text| self.world.write(Place::Cache, &Self::doc_name(key), &text));
        if let Err(problem) = saved {
            self.tell(&Change::Trouble(problem));
        }
    }

    // ------------------------------------------------------------ actions

    pub fn actions(&self, item: &Item) -> Vec<Action> {
        self.all_actions(item)
            .into_iter()
            .filter_map(|(action, hidden)| (!hidden).then_some(action))
            .collect()
    }

    /// All actions for an item, with whether the user hid each plugin action.
    pub fn all_actions(&self, item: &Item) -> Vec<(Action, bool)> {
        let config = self.config();
        let mut actions = self
            .gather(|plugin| plugin.actions(item))
            .into_iter()
            .map(|mut action| {
                let ov = config.action_override(&action.plugin, &action.id);
                let hidden = ov.is_some_and(|ov| ov.hide);
                if let Some(rank) = ov.and_then(|ov| ov.rank) {
                    action.rank = rank;
                }
                (action, hidden)
            })
            .collect::<Vec<_>>();
        actions.sort_by_key(|(action, hidden)| (*hidden, -action.rank));
        actions
    }

    pub fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        self.gather(|plugin| plugin.creators(near))
    }

    /// The whole action behind one that only names its plugin, its id and some
    /// values, as in [`crate::plugin::Effect::Action`]. `None` when no plugin
    /// offers it here.
    pub fn complete(&self, item: Option<&Item>, short: &Action) -> Option<Action> {
        let here = item.map(|item| self.actions(item)).unwrap_or_default();
        let mut action = here
            .into_iter()
            .chain(self.creators(item))
            .find(|action| action.plugin == short.plugin && action.id == short.id)?;
        for (key, value) in &short.values {
            match action.fields.iter_mut().find(|field| field.id == *key) {
                Some(field) => field.value.clone_from(value),
                None => {
                    action.values.insert(key.clone(), value.clone());
                }
            }
        }
        Some(action)
    }

    fn gather(&self, ask: impl Fn(&dyn Plugin) -> Vec<Action>) -> Vec<Action> {
        let mut actions = self
            .all_plugins()
            .iter()
            .flat_map(|(info, plugin)| {
                ask(plugin.as_ref()).into_iter().map(|mut action| {
                    action.plugin.clone_from(&info.id);
                    action
                })
            })
            .collect::<Vec<_>>();
        actions.sort_by_key(|action| -action.rank);
        actions
    }

    /// Run an action. The front end performs the effect of its outcome.
    pub fn run(
        self: &Arc<Self>,
        item: Option<&Item>,
        action: &Action,
        values: &Values,
        news: impl Fn(Event<Step>) + Send + Sync + 'static,
    ) -> Cancel {
        let cancel = Cancel::default();
        let host = Arc::clone(self);
        let sink = Sink::new(cancel.clone(), move |event| {
            if let Event::Item(Step::Finished(outcome)) = &event {
                if !outcome.changed.is_empty() {
                    host.refresh(&outcome.changed);
                }
            }
            news(event);
        });
        let mut all = action.values.clone();
        all.extend(values.clone());
        // An action of the host itself has no plugin.
        let plugin = if action.plugin.is_empty() {
            user::ID
        } else {
            &action.plugin
        };
        match self.plugin(plugin) {
            Some(plugin) => {
                let (item, id) = (item.cloned(), action.id.clone());
                let job = Box::new(move || plugin.run(item.as_ref(), &id, &all, sink));
                self.world.spawn(true, job);
            }
            None => sink.done(Err(Problem::new("The plugin of this action is gone"))),
        }
        cancel
    }

    pub fn suggest(
        &self,
        item: Option<&Item>,
        action: &Action,
        field: &str,
        values: &Values,
        answer: impl Fn(Event<Vec<Suggestion>>) + Send + Sync + 'static,
    ) -> Cancel {
        let cancel = Cancel::default();
        let sink = Sink::new(cancel.clone(), answer);
        if let Some(plugin) = self.plugin(&action.plugin) {
            let (item, id) = (item.cloned(), action.id.clone());
            let (field, values) = (field.to_string(), values.clone());
            let job = Box::new(move || {
                plugin.suggest(item.as_ref(), &id, &field, &values, sink);
            });
            self.world.spawn(true, job);
        }
        cancel
    }

    pub fn outlook(&self, item: Option<&Item>, action: &Action, values: &Values) -> Outlook {
        self.plugin(&action.plugin)
            .map(|plugin| plugin.outlook(item, &action.id, values))
            .unwrap_or_default()
    }
}

/// A short name that is safe for a file and different for different texts.
fn file_name(text: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in text.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    let mut name = text
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>();
    let start = name.len().saturating_sub(40);
    name.drain(..start);
    format!("{name}-{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{doc::Block, world::Job};

    /// Runs every job at once or when told, and keeps files in memory.
    #[derive(Default)]
    struct Desk {
        files: Mutex<HashMap<(Place, String), String>>,
        jobs: Mutex<Vec<Job>>,
        full: AtomicBool,
    }

    impl Desk {
        fn work(&self) {
            loop {
                let jobs = std::mem::take(&mut *lock(&self.jobs));
                if jobs.is_empty() {
                    return;
                }
                for job in jobs {
                    job();
                }
            }
        }
    }

    impl World for Desk {
        fn now(&self) -> i64 {
            1_000
        }
        fn spawn(&self, _: bool, job: Job) {
            lock(&self.jobs).push(job);
        }
        fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
            Ok(lock(&self.files).get(&(place, name.to_string())).cloned())
        }
        fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
            if self.full.load(Ordering::SeqCst) {
                return Err(Problem::new("The disk is full"));
            }
            lock(&self.files).insert((place, name.to_string()), text.to_string());
            Ok(())
        }
    }

    /// Brings the names in `names`, or fails when there are none.
    #[derive(Default)]
    struct Fake {
        names: Mutex<Vec<&'static str>>,
        /// Full looks so far.
        looks: AtomicUsize,
        folder: Option<String>,
    }

    impl Plugin for Fake {
        fn info(&self) -> Info {
            Info {
                id: "fake".to_string(),
                folder: self.folder.clone(),
                ..Info::default()
            }
        }
        fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
            if !scan.trial && scan.search.is_none() && scan.changed.is_empty() {
                self.looks.fetch_add(1, Ordering::SeqCst);
            }
            let item = |name: &str| Item::new(ItemId::new(format!("fake:{name}")), "repo", name);
            if let Some(text) = &scan.search {
                sink.put(Batch::Put(vec![item(text)]));
                return sink.done(Ok(()));
            }
            let names = lock(&self.names).clone();
            if names.is_empty() {
                sink.put(Batch::Put(vec![item("half")]));
                return sink.done(Err(Problem::new("No network")));
            }
            sink.put(Batch::Put(names.into_iter().map(item).collect()));
            sink.put(Batch::Complete);
            sink.done(Ok(()));
        }
        fn tabs(&self, _: &Item) -> Vec<Tab> {
            vec![Tab {
                id: "about".to_string(),
                title: "About".to_string(),
                icon: None,
                rank: 0,
                ..Tab::default()
            }]
        }
        fn creators(&self, _: Option<&Item>) -> Vec<Action> {
            let mut action = Action::new("clone", "Clone", "x");
            action.fields = vec![crate::plugin::Field {
                id: "address".to_string(),
                ..Default::default()
            }];
            vec![action]
        }
        fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
            let count = lock(&self.names).len();
            if count == 0 {
                return sink.done(Ok(()));
            }
            let text = format!("{} {count}", item.name);
            sink.put(Doc::of([Block::Note { text }]));
            sink.done(Ok(()));
        }
    }

    fn host(desk: &Arc<Desk>, fake: &Arc<Fake>) -> Arc<Host> {
        lock(&desk.files)
            .entry((Place::Config, FILE.to_string()))
            .or_insert_with(|| "[[sources]]\nplugin = \"fake\"\n".to_string());
        let host = Host::start(Arc::clone(desk) as _, vec![Arc::clone(fake) as _]);
        desk.work();
        host
    }

    fn names(host: &Host) -> Vec<String> {
        let catalog = host.catalog();
        let entries = catalog.entries.iter();
        entries.map(|entry| entry.item.name.clone()).collect()
    }

    #[test]
    fn a_failed_look_loses_nothing() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef", "tide"];
        let first = host(&desk, &fake);
        assert_eq!(names(&first), ["reef", "tide"]);

        // The next start has no network. It shows the last list and says why.
        lock(&fake.names).clear();
        let second = host(&desk, &fake);
        assert_eq!(names(&second), ["half", "reef", "tide"]);
        let status = &second.catalog().sources[0];
        assert!(!status.loading && status.problem.is_some());

        *lock(&fake.names) = vec!["tide"];
        second.refresh(&[]);
        desk.work();
        assert_eq!(names(&second), ["tide"], "a complete list removes the rest");
        *lock(&fake.names) = vec!["reef"];
        second.refresh(&["/one/path".to_string()]);
        desk.work();
        assert_eq!(
            names(&second),
            ["reef", "tide"],
            "a small look removes nothing"
        );
        assert!(second.catalog().sources[0].problem.is_none());
    }

    #[test]
    fn a_small_look_without_news_is_quiet() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        let host = host(&desk, &fake);
        let version = host.catalog().version;
        let look = || {
            host.refresh(&["/one/path".to_string()]);
            desk.work();
            host.catalog().version
        };
        assert_eq!(look(), version);
        lock(&fake.names).push("tide");
        assert!(look() > version);
        assert_eq!(names(&host), ["reef", "tide"]);
        let again = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&fake) as _]);
        assert_eq!(names(&again), ["reef", "tide"], "it was saved");
    }

    #[test]
    fn what_a_scan_could_not_see_stays() {
        let item = |id: &str, parent: Option<&str>| {
            let mut item = Item::new(ItemId::new(id), "folder", id);
            item.parent = parent.map(ItemId::new);
            (item.id.clone(), item)
        };
        let found = Found {
            key: String::new(),
            source: Config::default().sources[0].clone(),
            items: BTreeMap::from([
                item("a", None),
                item("a/b", Some("a")),
                item("a/b/c", Some("a/b")),
                item("d", None),
            ]),
            status: Status::default(),
            cancel: Cancel::default(),
            unsaved: false,
        };
        let mut seen = Seen::default();
        seen.put.insert(ItemId::new("a"));
        seen.unsure.insert(ItemId::new("a"));
        assert_eq!(found.gone(&seen), [ItemId::new("d")]);
        seen.unsure.clear();
        assert_eq!(found.gone(&seen).len(), 3);
    }

    #[test]
    fn the_last_list_shows_before_any_plugin_ran() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        host(&desk, &fake);
        let again = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&fake) as _]);
        assert_eq!(names(&again), ["reef"]);
        assert_eq!(again.catalog().sources[0].items, 1);
    }

    #[test]
    fn marks_survive_and_need_a_disk() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        let id = ItemId::new("fake:reef");
        let first = host(&desk, &fake);
        first
            .mark(&id, |mark| mark.tags = Some(vec!["sea".to_string()]))
            .expect("it saves");
        first.opened(&id).expect("it saves");
        let second = host(&desk, &fake);
        let catalog = second.catalog();
        let item = &catalog.get(&id).expect("it is there").item;
        assert_eq!(
            (item.tags.as_slice(), item.opened),
            (&["sea".to_string()][..], Some(1_000))
        );

        desk.full.store(true, Ordering::SeqCst);
        assert!(second.mark(&id, |mark| mark.tags = None).is_err());
        assert!(second.marked(&id).tags.is_some(), "nothing changed");
    }

    #[test]
    fn a_live_search_joins_and_leaves() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        let host = host(&desk, &fake);
        host.search("whale");
        host.search("shark");
        assert!(host.searching());
        desk.work();
        assert!(!host.searching());
        assert_eq!(
            names(&host),
            ["reef", "shark"],
            "only the last search counts"
        );
        host.search("");
        desk.work();
        assert_eq!(names(&host), ["reef"]);

        // What the user opened stays, also after a restart.
        host.search("whale");
        desk.work();
        host.opened(&ItemId::new("fake:whale")).expect("it saves");
        host.search("");
        desk.work();
        assert_eq!(names(&host), ["reef", "whale"]);
        let again = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&fake) as _]);
        assert_eq!(names(&again), ["reef", "whale"]);
    }

    #[test]
    fn the_user_turns_a_preview_off() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        let host = host(&desk, &fake);
        let item = host.catalog().entries[0].item.clone();
        assert_eq!(host.tabs(&item).len(), 1);
        let off = serde_json::json!(["fake/about"]);
        host.set_config("preview.off", &off).expect("valid");
        assert!(host.tabs(&item).is_empty());
        assert_eq!(host.all_tabs(&item).len(), 1);
    }

    #[test]
    fn a_preview_shows_what_it_knew_first() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        let host = host(&desk, &fake);
        let item = host.catalog().entries[0].item.clone();
        let tab = host.tabs(&item).remove(0);
        let look = || {
            let seen = Arc::new(Mutex::new(Vec::new()));
            let put = Arc::clone(&seen);
            host.preview(&item, &tab, move |answer| {
                if let Preview::Doc { doc, fresh } = answer {
                    let Block::Note { text } = &doc.blocks[0] else {
                        panic!("a note");
                    };
                    lock(&put).push((text.clone(), fresh));
                }
            });
            desk.work();
            let seen = lock(&seen).clone();
            seen
        };
        assert_eq!(look(), [("reef 1".to_string(), true)]);
        lock(&fake.names).push("tide");
        assert_eq!(
            look(),
            [("reef 1".to_string(), false), ("reef 2".to_string(), true)]
        );
    }

    #[test]
    fn a_preview_that_is_gone_does_not_come_back() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        let host = host(&desk, &fake);
        let item = host.catalog().entries[0].item.clone();
        let tab = host.tabs(&item).remove(0);
        let look = || {
            let count = Arc::new(Mutex::new(0));
            let seen = Arc::clone(&count);
            host.preview(&item, &tab, move |answer| {
                *lock(&seen) += usize::from(matches!(answer, Preview::Doc { .. }));
            });
            desk.work();
            let count = *lock(&count);
            count
        };
        assert_eq!(look(), 1);
        lock(&fake.names).clear();
        assert_eq!(look(), 1, "the last known state");
        assert_eq!(look(), 0);
    }

    #[test]
    fn what_came_before_a_failure_is_kept_and_a_small_look_hides_no_problem() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        let first = host(&desk, &fake);
        assert!(first.catalog().sources[0].problem.is_some());
        let again = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&fake) as _]);
        assert_eq!(names(&again), ["half"], "it shows before any plugin ran");
        assert!(again.catalog().sources[0].loading);
        desk.work();
        *lock(&fake.names) = vec!["reef"];
        again.refresh(&["/one/path".to_string()]);
        desk.work();
        assert_eq!(names(&again), ["half", "reef"]);
        assert!(again.catalog().sources[0].problem.is_some());
    }

    #[test]
    fn a_short_action_gets_its_fields() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        let host = host(&desk, &fake);
        let mut short = Action {
            id: "clone".to_string(),
            plugin: "fake".to_string(),
            ..Action::default()
        };
        short.values = [("address", "x/y"), ("more", "1")]
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .into();
        let whole = host.complete(None, &short).expect("the plugin offers it");
        assert_eq!((whole.label.as_str(), whole.fields.len()), ("Clone", 1));
        assert_eq!(whole.fields[0].value, "x/y");
        assert_eq!(whole.values.len(), 1, "a field is no fixed value");
        short.id = "other".to_string();
        assert!(host.complete(None, &short).is_none());
    }

    #[test]
    fn only_a_new_source_is_looked_at() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        let host = host(&desk, &fake);
        let looks = |change: &str| {
            let text = format!("{change}\n[[sources]]\nplugin = \"fake\"\n");
            host.write_config(&text).expect("valid");
            desk.work();
            fake.looks.swap(0, Ordering::SeqCst)
        };
        looks("");
        assert_eq!(looks("[look]\nsize = 20\n"), 0, "a theme brings no items");
        assert_eq!(looks("[plugins.fake]\ndeep = true\n"), 1);
        assert_eq!(looks("[[sources]]\nplugin = \"fake\"\nname = \"two\"\n"), 2);
        host.reload_config().expect("valid");
        desk.work();
        assert_eq!(fake.looks.load(Ordering::SeqCst), 0, "nothing is new");
    }

    #[test]
    fn a_source_on_trial_changes_nothing() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef", "tide"];
        let host = host(&desk, &fake);
        host.write_config("sources = []\n").expect("valid");
        desk.work();
        let found = Arc::new(Mutex::new((0, false)));
        let seen = Arc::clone(&found);
        let source = Source {
            plugin: "fake".to_string(),
            name: None,
            off: false,
            options: serde_json::Map::new(),
        };
        host.try_source(&source, move |event| match event {
            Event::Item(items) => lock(&seen).0 += items.len(),
            Event::Done(result) => lock(&seen).1 = result.is_ok(),
        });
        desk.work();
        assert_eq!(*lock(&found), (2, true));
        assert!(names(&host).is_empty());
    }

    #[test]
    fn a_plugin_from_a_folder_can_change() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        let at = Some("/plugins/fake".to_string());
        let first = Arc::new(Fake {
            folder: at.clone(),
            ..Fake::default()
        });
        *lock(&first.names) = vec!["reef"];
        let host = host(&desk, &first);
        assert_eq!(names(&host), ["reef"]);
        let news = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&news);
        host.on_change(move |change| lock(&heard).push(change.clone()));
        let next = Arc::new(Fake {
            folder: at,
            ..Fake::default()
        });
        *lock(&next.names) = vec!["tide"];
        host.use_folder_plugins(vec![next]);
        desk.work();
        assert_eq!(names(&host), ["tide"]);
        assert!(lock(&news).contains(&Change::Plugins));
        assert_eq!(host.plugins().filter(|info| info.id == "fake").count(), 1);
        host.use_folder_plugins(Vec::new());
        desk.work();
        assert!(host.catalog().sources[0].problem.is_some());
        assert_eq!(names(&host), ["tide"], "what it brought stays");
    }

    #[test]
    fn a_cleared_cache_fills_again() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        let host = host(&desk, &fake);
        lock(&desk.files).retain(|(place, _), _| *place != Place::Cache);
        host.clear_cache().expect("it clears");
        desk.work();
        let saved =
            |(place, name): &(Place, String)| *place == Place::Cache && name.starts_with("items/");
        assert!(lock(&desk.files).keys().any(saved));
    }

    #[test]
    fn a_bad_config_changes_nothing() {
        let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
        *lock(&fake.names) = vec!["reef"];
        let host = host(&desk, &fake);
        assert!(host.write_config("[look]\nthem = 1\n").is_err());
        assert_eq!(names(&host), ["reef"]);
        host.write_config("sources = []\n").expect("valid");
        desk.work();
        assert!(names(&host).is_empty());
    }

    #[test]
    fn action_overrides_hide_and_reorder_plugin_actions() {
        struct Two;
        impl Plugin for Two {
            fn info(&self) -> Info {
                Info {
                    id: "two".to_string(),
                    ..Info::default()
                }
            }
            fn actions(&self, _: &Item) -> Vec<Action> {
                vec![
                    Action {
                        rank: 20,
                        ..Action::new("first", "First", "")
                    },
                    Action {
                        rank: 10,
                        ..Action::new("second", "Second", "")
                    },
                ]
            }
        }
        let desk = Arc::new(Desk::default());
        let config = r#"
[action_overrides."two:first"]
hide = true

[action_overrides."two:second"]
rank = 50
"#;
        lock(&desk.files).insert((Place::Config, FILE.to_string()), config.to_string());
        let host = Host::start(Arc::clone(&desk) as _, vec![Arc::new(Two)]);
        desk.work();
        let item = Item::new(ItemId::new("x:1"), "repo", "x");
        let visible = host.actions(&item);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, "second");
        assert_eq!(visible[0].rank, 50);
        let all = host.all_actions(&item);
        assert_eq!(all.len(), 2);
        assert!(!all[0].1 && all[0].0.id == "second");
        assert!(all[1].1 && all[1].0.id == "first");
    }
}
