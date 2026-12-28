//! Runs the plugins, keeps what they brought, and tells the front end.
//!
//! The front end asks the host and never a plugin. Every question has an answer
//! from memory; the fresh one follows as a [`Change`] or through a callback.

mod docs;
mod files;
pub mod layout;
mod trial;

pub use trial::Brings;

use crate::{
    catalog::{self, Catalog, Mark, Marks, Status},
    config::{Config, Source, FILE},
    doc::Doc,
    item::{kind, Item, ItemId},
    plugin::{
        Action, Batch, Cancel, Event, Info, Outlook, Plugin, Scan, Sink, Step, Suggestion, Tab,
        Values,
    },
    problem::Problem,
    user::{self, Yours},
    world::{Place, World},
};
use docs::{DocKey, Docs};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, MutexGuard, RwLock,
    },
};

/// Files of the user in [`Place::User`]. After another program changed one,
/// call [`Host::reload_user`].
pub const MARKS: &str = "marks.json";
pub const KEPT: &str = "kept.json";
/// Seconds until a source that nobody watches is worth another look.
const PATIENCE: i64 = 600;
/// The same after a look that failed.
const RETRY: i64 = 30;

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// Read [`Host::catalog`] again.
    Catalog,
    /// Read [`Host::config`] again.
    Config,
    /// Read [`Host::plugins`] again, and ask again for actions and tabs.
    Plugins,
    /// A plugin knows more about an item: ask again for its actions.
    Actions,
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
    /// The user gave it its place, so it does not move by itself.
    pub fixed: bool,
}

impl TabOf {
    /// Its name in the `[preview]` of the config.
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
    /// Never changes and never comes back, also when the config moves the entry.
    number: u64,
    /// When the last full look began.
    looked: i64,
    /// A good look ended once, now or before the start. It can have found
    /// nothing.
    known: bool,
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

/// An item of a live search.
struct Live {
    source: String,
    /// The search that brought it.
    turn: u64,
    item: Item,
}

#[derive(Default)]
struct State {
    found: Vec<Found>,
    marks: Marks,
    /// Items of the live search. Those of the one before stay until the source
    /// has answered the new one, so that a list never empties on a key.
    live: BTreeMap<ItemId, Live>,
    /// The number of the last live search.
    live_turn: u64,
    /// Those of a live search that the user opened or marked.
    kept: Kept,
    version: u64,
    /// The number of the next source.
    next: u64,
}

type Kept = BTreeMap<ItemId, (String, Item)>;

impl State {
    fn listed(&self, id: &ItemId) -> bool {
        self.found.iter().any(|found| found.items.contains_key(id))
    }

    /// A branch that the user opened has a checkout from then on, and a search
    /// finds it for as long as it exists. So it stays in the list only for
    /// what the user said about it, and only while its repo is there.
    fn stays(&self, id: &ItemId) -> bool {
        let Some((_, item)) = self.kept.get(id) else {
            return false;
        };
        let said = self.marks.get(id).is_some_and(|mark| {
            let only_opened = Mark {
                opened: mark.opened,
                ..Mark::default()
            };
            *mark != only_opened
        });
        item.kind != kind::BRANCH
            || said && item.parent.as_ref().is_some_and(|repo| self.listed(repo))
    }
}
type Listener = Box<dyn Fn(&Change) + Send + Sync>;
type PluginOf = (Info, Arc<dyn Plugin>);
type Plugins = Vec<PluginOf>;

pub struct Host {
    world: Arc<dyn World>,
    plugins: RwLock<Arc<Plugins>>,
    yours: Arc<Yours>,
    config: RwLock<Arc<Config>>,
    state: Mutex<State>,
    catalog: RwLock<Arc<Catalog>>,
    docs: Mutex<Docs>,
    listeners: RwLock<Vec<Listener>>,
    /// A rebuild is on its way, so more news needs no other one.
    building: AtomicBool,
    /// The last live search: its cancel, and how many sources still look.
    search: Mutex<(Cancel, Arc<AtomicUsize>)>,
    /// What went wrong before anyone listened.
    early: Mutex<Vec<Change>>,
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
            !found.known || !plugins.iter().any(slow)
        };
        let state = lock(&host.state);
        let due = state.found.iter().filter(|found| due(found));
        let due = due.map(|found| found.number).collect::<Vec<_>>();
        drop(state);
        for number in due {
            host.scan(number, &[], false);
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
            early: Mutex::default(),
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
        let mut listeners = self.listeners.write().expect("the lock is fine");
        for change in lock(&self.early).drain(..) {
            listener(&change);
        }
        listeners.push(Box::new(listener));
    }

    /// Pass on what the place where the host runs noticed.
    pub fn tell(&self, change: &Change) {
        let listeners = self.listeners.read().expect("the lock is fine");
        if listeners.is_empty() && matches!(change, Change::Trouble(_)) {
            lock(&self.early).push(change.clone());
        }
        for listener in listeners.iter() {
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
        for number in self.use_config(config) {
            self.scan(number, &[], false);
        }
        self.later();
    }

    /// Change one value of the config, such as `look.theme`. The rest of the
    /// file stays as the user wrote it.
    pub fn set_config(self: &Arc<Self>, path: &str, value: &Value) -> Result<(), Problem> {
        self.edit_config(&mut |text| crate::edit::set_path(text, path, value))
    }

    /// Change the config from what is in the file now, while no other program
    /// does the same. When `change` fails, or its result is no config, the file
    /// stays as it is.
    pub fn edit_config(
        self: &Arc<Self>,
        change: &mut dyn FnMut(&str) -> Result<String, Problem>,
    ) -> Result<(), Problem> {
        let mut config = None;
        self.world.change(Place::Config, FILE, &mut |text| {
            let text = change(&text.unwrap_or_default())?;
            config = Some(Config::parse(&text)?);
            Ok(text)
        })?;
        if let Some(config) = config {
            self.change_config(config);
        }
        Ok(())
    }

    /// Put the config aside and start with a new one. Gives the name of the old
    /// file.
    pub fn fresh_config(self: &Arc<Self>) -> Result<Option<String>, Problem> {
        let aside = start_over(&*self.world)?;
        let text = self.world.read(Place::Config, FILE)?;
        self.change_config(Config::parse(text.as_deref().unwrap_or_default())?);
        Ok(aside)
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

    /// Gives the numbers of the sources that need a look.
    fn use_config(self: &Arc<Self>, config: Config) -> Vec<u64> {
        let config = Arc::new(config);
        let before = self.config();
        let mut due = Vec::new();
        self.yours.set(Arc::clone(&config));
        self.configure(&config, &*self.all_plugins());
        let mut state = lock(&self.state);
        let mut old = std::mem::take(&mut state.found);
        for source in config.sources.iter().filter(|source| !source.off) {
            let known = old.iter().position(|found| found.source == *source);
            let settings = |config: &Config| config.plugins.get(&source.plugin).cloned();
            let look = known.is_none() || settings(&before) != settings(&config);
            let found = match known {
                Some(at) => old.swap_remove(at),
                None => {
                    let items = self.read_snapshot(source);
                    let known = items.is_some();
                    let items = items.unwrap_or_default();
                    state.next += 1;
                    Found {
                        number: state.next,
                        looked: 0,
                        known,
                        status: Status {
                            source: source.name().to_string(),
                            plugin: source.plugin.clone(),
                            items: items.len(),
                            ..Status::default()
                        },
                        items,
                        source: source.clone(),
                        cancel: Cancel::default(),
                        unsaved: false,
                    }
                }
            };
            if look {
                due.push(found.number);
            }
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

    /// By what the entry says, so that it stays when others come and go.
    fn snapshot_name(source: &Source) -> String {
        let options = Value::Object(source.options.clone());
        let text = format!("{} {options} {}", source.plugin, source.name());
        format!("items/{}.json", file_name(&text))
    }

    fn read_snapshot(&self, source: &Source) -> Option<BTreeMap<ItemId, Item>> {
        // A cache that cannot be read is no cache.
        self.world
            .read(Place::Cache, &Self::snapshot_name(source))
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str::<Snapshot>(&text).ok())
            .filter(|snapshot| snapshot.source == *source)
            .map(|snapshot| {
                let items = snapshot.items.into_iter();
                items.map(|item| (item.id.clone(), item)).collect()
            })
    }

    fn write_snapshot(&self, number: u64) {
        let state = lock(&self.state);
        let Some(found) = state.found.iter().find(|found| found.number == number) else {
            return;
        };
        let snapshot = Snapshot {
            source: found.source.clone(),
            items: found.items.values().cloned().collect(),
        };
        let name = Self::snapshot_name(&found.source);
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
        self.look(changed, false, |info| changed.is_empty() || info.paths);
    }

    /// The user is here: look again where nobody tells us of changes and the
    /// last look is some time ago.
    pub fn due(self: &Arc<Self>) {
        let old = self.world.now() - PATIENCE;
        let plugins = self.all_plugins();
        let state = lock(&self.state);
        let due = state.found.iter().filter(|found| {
            let paths = |(info, _): &PluginOf| info.id == found.source.plugin && info.paths;
            found.looked < old && !plugins.iter().any(paths)
        });
        let due = due.map(|found| found.number).collect::<Vec<_>>();
        drop(state);
        for number in due {
            self.scan(number, &[], false);
        }
    }

    /// Look at everything, also where a plugin thinks that it knows enough.
    pub fn renew(self: &Arc<Self>) {
        self.look(&[], true, |_| true);
    }

    fn look(self: &Arc<Self>, changed: &[String], fresh: bool, wants: impl Fn(&Info) -> bool) {
        let plugins = self.all_plugins();
        let wants = |found: &&Found| {
            let own = |(info, _): &&PluginOf| info.id == found.source.plugin;
            // A source without a plugin says so when it is asked.
            plugins.iter().find(own).is_none_or(|(info, _)| wants(info))
        };
        let state = lock(&self.state);
        let all = state.found.iter().filter(wants).map(|found| found.number);
        let all = all.collect::<Vec<_>>();
        drop(state);
        for number in all {
            self.scan(number, changed, fresh);
        }
        if changed.is_empty() {
            // The list says that it loads.
            self.later();
        }
    }

    fn scan(self: &Arc<Self>, number: u64, changed: &[String], fresh: bool) {
        let (plugin, scan, cancel) = {
            let mut state = lock(&self.state);
            // Another thread may have used a config without it meanwhile.
            let found = &mut state.found;
            let Some(found) = found.iter_mut().find(|found| found.number == number) else {
                return;
            };
            // A full look replaces the one before; a small one runs beside it.
            if changed.is_empty() {
                found.cancel.cancel();
                found.cancel = Cancel::default();
                found.status.loading = true;
                found.looked = self.world.now();
            }
            let scan = Scan {
                source: found.source.name().to_string(),
                options: Value::Object(found.source.options.clone()),
                changed: changed.to_vec(),
                search: None,
                fresh,
                trial: false,
            };
            (found.source.plugin.clone(), scan, found.cancel.clone())
        };
        let host = Arc::clone(self);
        let seen = Mutex::new(Seen::default());
        let partial = !changed.is_empty();
        let sink = Sink::new(cancel.clone(), move |event| {
            // A look at a few paths cannot know that the rest is gone.
            if partial && matches!(event, Event::Item(Batch::Complete)) {
                return;
            }
            host.scanned(number, partial, &cancel, &seen, event);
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
        number: u64,
        partial: bool,
        cancel: &Cancel,
        seen: &Mutex<Seen>,
        event: Event<Batch>,
    ) {
        let mut state = lock(&self.state);
        let Some(at) = state.found.iter().position(|found| found.number == number) else {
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
                    if found.status.problem.is_some() {
                        // After waking, the network needs a moment.
                        found.looked = self.world.now() - PATIENCE + RETRY;
                    } else {
                        // Also save that there is nothing.
                        found.unsaved |= !found.known;
                        found.known = true;
                    }
                } else if let Err(problem) = result {
                    // A good look at one path does not undo what went wrong
                    // with the whole list, but a bad one counts.
                    news |= found.status.problem.as_ref() != Some(&problem);
                    found.status.problem = Some(problem);
                }
                // What a failed scan did find is true all the same.
                finished = before || found.unsaved;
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
            self.write_snapshot(number);
        }
    }

    /// Search beyond the lists, for example on GitHub. What it finds joins the
    /// catalog until the next search. An empty text ends the search.
    pub fn search(self: &Arc<Self>, text: &str) {
        let cancel = Cancel::default();
        let open = Arc::new(AtomicUsize::new(0));
        let new = (cancel.clone(), Arc::clone(&open));
        std::mem::replace(&mut *lock(&self.search), new).0.cancel();
        let (turn, sources) = {
            let mut state = lock(&self.state);
            state.live_turn += 1;
            let turn = state.live_turn;
            if text.is_empty() {
                let had = !state.live.is_empty();
                state.live.clear();
                drop(state);
                if had {
                    self.later();
                }
                return;
            }
            let found = state.found.iter();
            let sources = found.map(|found| found.source.clone());
            (turn, sources.collect::<Vec<_>>())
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
                    // A newer search began while this answer was on its way.
                    if state.live_turn != turn {
                        return;
                    }
                    for item in items {
                        let live = Live {
                            source: name.clone(),
                            turn,
                            item,
                        };
                        state.live.insert(live.item.id.clone(), live);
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
                    match result {
                        Ok(()) => {
                            let old = |live: &Live| live.source == name && live.turn < turn;
                            lock(&host.state).live.retain(|_, live| !old(live));
                            host.later();
                        }
                        Err(problem) => host.tell(&Change::Trouble(problem)),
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

    /// The items that are only there because of the live search.
    pub fn live(&self) -> HashSet<ItemId> {
        let state = lock(&self.state);
        let live = state.live.keys();
        let live = live.filter(|id| !state.stays(id) && !state.listed(id));
        live.cloned().collect()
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
            .map(|live| (live.source.as_str(), &live.item));
        let kept = state
            .kept
            .iter()
            .filter(|(id, _)| state.stays(id))
            .map(|(_, (name, item))| (name.as_str(), item));
        let mut catalog = catalog::build(
            listed.chain(live).chain(kept),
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
        self.parse_user(name, self.world.read(Place::User, name)?)
    }

    fn parse_user<T: Default + DeserializeOwned>(
        &self,
        name: &str,
        text: Option<String>,
    ) -> Result<T, Problem> {
        let Some(text) = text else {
            return Ok(T::default());
        };
        serde_json::from_str(&text).map_err(|error| {
            let path = self.world.path(Place::User, name);
            let path = path.map_or_else(|| name.to_string(), |path| self.world.show_path(&path));
            Problem::new("Cannot read your tags and notes").because(format!(
                "{path}: {error}. Nothing changes until it is right."
            ))
        })
    }

    /// Change a file of the user. Another program, such as the command line,
    /// may have changed it since we read it, so this starts from what is there.
    fn change_user<T: Default + DeserializeOwned + Serialize>(
        &self,
        name: &str,
        change: impl FnOnce(&mut T),
    ) -> Result<T, Problem> {
        let mut result = None;
        let mut change = Some(change);
        self.world.change(Place::User, name, &mut |text| {
            let mut all = self.parse_user::<T>(name, text)?;
            if let Some(change) = change.take() {
                change(&mut all);
            }
            let text = serde_json::to_string_pretty(&all)
                .map_err(|error| Problem::new("Cannot save your change").because(error))?;
            result = Some(all);
            Ok(text)
        })?;
        result.ok_or_else(|| Problem::new("Cannot save your change"))
    }

    /// Another program changed the tags and notes.
    pub fn reload_user(self: &Arc<Self>) -> Result<(), Problem> {
        let (marks, kept) = (self.read_user(MARKS)?, self.read_user(KEPT)?);
        let mut state = lock(&self.state);
        if (&state.marks, &state.kept) != (&marks, &kept) {
            (state.marks, state.kept) = (marks, kept);
            drop(state);
            self.later();
        }
        Ok(())
    }

    /// Change what the user said about an item. Nothing changes when it cannot
    /// be saved.
    pub fn mark(
        self: &Arc<Self>,
        id: &ItemId,
        change: impl FnOnce(&mut Mark),
    ) -> Result<(), Problem> {
        let names = self.catalog().names(id);
        let mut state = lock(&self.state);
        for id in &names {
            self.keep(&mut state, id)?;
        }
        state.marks = self.change_user(MARKS, |marks: &mut Marks| {
            let mut mark = Mark::of(&names, marks);
            change(&mut mark);
            // Every name that has a mark says the same, so that a note on a
            // repo stays when its clone comes and when it goes.
            for (at, id) in names.iter().enumerate() {
                if mark == Mark::default() {
                    marks.remove(id);
                } else if at == 0 || marks.contains_key(id) {
                    marks.insert(id.clone(), mark.clone());
                }
            }
        })?;
        drop(state);
        self.later();
        Ok(())
    }

    /// An item of the live search that the user cared for stays in the list.
    fn keep(&self, state: &mut State, id: &ItemId) -> Result<(), Problem> {
        let Some(live) = state.live.get(id) else {
            return Ok(());
        };
        let item = (live.source.clone(), live.item.clone());
        state.kept = self.change_user(KEPT, |kept: &mut Kept| {
            kept.insert(id.clone(), item);
        })?;
        Ok(())
    }

    pub fn marked(&self, id: &ItemId) -> Mark {
        Mark::of(&self.catalog().names(id), &lock(&self.state).marks)
    }

    /// The user opened the item now.
    pub fn opened(self: &Arc<Self>, id: &ItemId) -> Result<(), Problem> {
        let now = self.world.now();
        self.mark(id, |mark| mark.opened = Some(now))
    }

    // ----------------------------------------------------------- previews

    /// The tabs that the user wants to see.
    pub fn tabs(&self, item: &Item) -> Vec<TabOf> {
        let (_, rows) = self.layout(item);
        let mut tabs = self.all_tabs(item);
        tabs.retain(|tab| !rows.off.contains(&tab.key()));
        tabs
    }

    /// Also those that the user turned off.
    pub fn all_tabs(&self, item: &Item) -> Vec<TabOf> {
        let (_, rows) = self.layout(item);
        let mut tabs = self
            .all_plugins()
            .iter()
            .flat_map(|(info, plugin)| {
                plugin.tabs(item).into_iter().map(|tab| TabOf {
                    plugin: info.id.clone(),
                    tab,
                    fixed: false,
                })
            })
            .collect::<Vec<_>>();
        tabs.sort_by_cached_key(|tab| {
            let key = tab.key();
            let place = rows.place(&key).unwrap_or(usize::MAX);
            (rows.is_below(&key), place, -tab.tab.rank)
        });
        for tab in &mut tabs {
            tab.fixed = rows.place(&tab.key()).is_some();
        }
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
        if let Some(doc) = lock(&self.docs).get(key) {
            return Some(doc);
        }
        // Other tabs do not wait for the disk.
        let text = self.world.read(Place::Cache, &Self::doc_name(key)).ok()??;
        let doc = Arc::new(serde_json::from_str::<Doc>(&text).ok()?);
        Some(lock(&self.docs).put(key, doc))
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
        {
            let mut docs = lock(&self.docs);
            if docs.get(key).is_some_and(|known| known == doc) {
                return;
            }
            docs.put(key, Arc::clone(&doc));
        }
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

    /// Let the plugins look up what they do not know about the actions of this
    /// item. [`Change::Actions`] follows when that makes a difference.
    pub fn learn(self: &Arc<Self>, item: &Item) {
        self.learn_then(item, || {});
    }

    /// The same, and `done` once nobody looks any more.
    pub fn learn_then(self: &Arc<Self>, item: &Item, done: impl FnOnce() + Send + Sync + 'static) {
        // The last job that goes says so, also when it broke.
        struct Done<F: FnOnce()>(Option<F>);
        impl<F: FnOnce()> Drop for Done<F> {
            fn drop(&mut self) {
                if let Some(done) = self.0.take() {
                    done();
                }
            }
        }
        let done = Arc::new(Done(Some(done)));
        for (_, plugin) in self.all_plugins().iter() {
            let Some(look) = plugin.look(item) else {
                continue;
            };
            let (host, done) = (Arc::clone(self), Arc::clone(&done));
            let job = move || {
                if look() {
                    host.tell(&Change::Actions);
                }
                drop(done);
            };
            self.world.spawn(true, Box::new(job));
        }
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
        let own = action.plugin.clone();
        let sink = Sink::new(cancel.clone(), move |event| {
            if let Event::Item(Step::Finished(outcome)) = &event {
                if !outcome.changed.is_empty() {
                    host.look(&outcome.changed, false, |info| info.paths || info.id == own);
                }
            }
            news(event);
        })
        .counting(|step| matches!(step, Step::Finished(_)));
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

/// Put the config aside and write the first one again, while no other program
/// changes it. Gives the name of the old file. It works also when the old one
/// cannot be read.
pub fn start_over(world: &dyn World) -> Result<Option<String>, Problem> {
    let new = world.first_config()?;
    let mut aside = None;
    if world.read(Place::Config, FILE).is_err() {
        // Nobody can be in the middle of a change of it.
        aside = put_aside(world)?;
        world.write(Place::Config, FILE, &new)?;
    } else {
        world.change(Place::Config, FILE, &mut |_| {
            aside = put_aside(world)?;
            Ok(new.clone())
        })?;
    }
    Ok(aside)
}

/// Copy the config to a file of its own, also one that nobody can read. Gives
/// its name, `None` without one.
fn put_aside(world: &dyn World) -> Result<Option<String>, Problem> {
    if matches!(world.read(Place::Config, FILE), Ok(None)) {
        return Ok(None);
    }
    let mut name = "config.old.toml".to_string();
    let mut at = 1;
    while !world.copy(Place::Config, FILE, &name)? {
        at += 1;
        name = format!("config.old-{at}.toml");
    }
    Ok(Some(name))
}

#[cfg(test)]
mod tests;
