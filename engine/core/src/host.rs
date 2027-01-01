//! Runs the plugins, keeps what they brought, and tells the front end.
//!
//! The front end asks the host and never a plugin. Every question has an answer
//! from memory; the fresh one follows as a [`Change`] or through a callback.

mod actions;
mod beyond;
mod config;
mod items;
pub mod layout;
mod marks;
mod past;
mod previews;
mod trial;

pub use config::start_over;
pub use marks::{KEPT, MARKS};
pub use previews::{Preview, TabOf};
pub use trial::Brings;

use crate::{
    catalog::{Catalog, Marks},
    config::{Config, Source},
    plugin::{Base, Cancel, Event, Info, Kind, Plugin, Reading, Scan, Sink},
    popup::{Ask, Style},
    presets::{self, Preset},
    problem::Problem,
    sync::{Held, Shared},
    theme::Themes,
    user::Yours,
    world::{hash, Place, World},
};
use items::State;
use marks::{Kept, Said};
use past::Past;
use previews::Docs;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, RwLock, Weak,
    },
};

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
    /// The user looks at the list now. What rested meanwhile is due.
    Awake,
    /// Something in the background failed that no other place shows.
    Trouble(Problem),
}

type Listener = Box<dyn Fn(&Change) + Send + Sync>;
/// Hears which plugin says what, and how that should look.
type Shower = Box<dyn Fn(&str, Ask, Style) + Send + Sync>;
type Plugins = Vec<(Info, Arc<dyn Plugin>)>;

pub struct Host {
    world: Arc<dyn World>,
    plugins: RwLock<Arc<Plugins>>,
    config: RwLock<Arc<Config>>,
    state: Mutex<State>,
    marks: Said<Marks>,
    /// Items of a live search that the user opened or marked.
    kept: Said<Kept>,
    catalog: RwLock<Arc<Catalog>>,
    docs: Mutex<Docs>,
    past: Mutex<Past>,
    /// None until somebody asks, and again after news of a file.
    themes: Mutex<Option<Arc<Themes>>>,
    listeners: RwLock<Vec<Listener>>,
    shower: RwLock<Option<Shower>>,
    /// How the popup of each plugin looks.
    styles: RwLock<BTreeMap<String, Style>>,
    /// The plugin whose popup the user tried last, and its own settings.
    sampled: Mutex<Option<(String, serde_json::Value)>>,
    /// A rebuild is on its way, so more news needs no other one.
    building: AtomicBool,
    /// Held while a catalog is built, so that the last one is the newest.
    builds: Mutex<()>,
    /// What went wrong before anyone listened.
    early: Mutex<Vec<Change>>,
    /// The config was made just now, so nobody said yet what they want.
    new: AtomicBool,
    /// Nobody looks at the list, so nothing has to be new.
    rests: AtomicBool,
}

impl Host {
    /// Show the last known state, then look again behind it.
    pub fn start(world: Arc<dyn World>, plugins: Vec<Arc<dyn Plugin>>) -> Arc<Self> {
        let host = Self::open(world, plugins);
        // In this order, the first list already says that more is on its way.
        host.refresh(&[]);
        host.rebuild();
        let quiet = Arc::clone(&host);
        host.world.spawn(
            false,
            Box::new(move || {
                quiet.or_tell(quiet.forget_private());
            }),
        );
        host
    }

    /// For one short question: look only at what answers fast. A slow source
    /// shows what it brought last, or gets its first look.
    pub fn glance(world: Arc<dyn World>, plugins: Vec<Arc<dyn Plugin>>) -> Arc<Self> {
        let host = Self::open(world, plugins);
        host.look(&[], false, |found, info| !found.known || info.is_none_or(|info| !info.slow));
        host.rebuild();
        host
    }

    fn open(world: Arc<dyn World>, plugins: Vec<Arc<dyn Plugin>>) -> Arc<Self> {
        let host = Arc::new_cyclic(|host| {
            let yours = Arc::new(Yours(Weak::clone(host))) as Arc<dyn Plugin>;
            let all = std::iter::once(yours).chain(plugins);
            let all = all.map(known).collect();
            Self {
                world,
                plugins: RwLock::new(Arc::new(all)),
                config: RwLock::default(),
                state: Mutex::default(),
                marks: Said::new(MARKS),
                kept: Said::new(KEPT),
                catalog: RwLock::default(),
                docs: Mutex::default(),
                past: Mutex::default(),
                themes: Mutex::default(),
                listeners: RwLock::default(),
                shower: RwLock::default(),
                styles: RwLock::default(),
                sampled: Mutex::default(),
                building: AtomicBool::default(),
                builds: Mutex::default(),
                early: Mutex::default(),
                new: AtomicBool::default(),
                rests: AtomicBool::default(),
            }
        });
        let plugins = host.every_plugin();
        let kinds = plugins.iter().flat_map(|(info, _)| &info.kinds);
        let brief = kinds.filter(|kind| kind.brief).map(|kind| kind.id.clone());
        host.state.held().brief = brief.collect();
        host.or_tell(host.marks.read(&*host.world));
        host.or_tell(host.kept.read(&*host.world));
        // Work with the defaults when it has a mistake, but say so: the user
        // wrote something else.
        match host.or_tell(host.read_config()) {
            Some(config) => host.use_config(config),
            None => host.use_sources(Config::default()),
        };
        host
    }

    pub fn on_change(&self, listener: impl Fn(&Change) + Send + Sync + 'static) {
        let mut listeners = self.listeners.changed();
        for change in self.early.held().drain(..) {
            listener(&change);
        }
        listeners.push(Box::new(listener));
    }

    /// Who shows the popup. It has a way of its own: it must not wait for the
    /// list, and the list does not draw for it.
    pub fn on_popup(&self, show: impl Fn(&str, Ask, Style) + Send + Sync + 'static) {
        *self.shower.changed() = Some(Box::new(show));
    }

    pub(crate) fn popup(&self, plugin: &str, ask: Ask) {
        if ask == Ask::Done || self.wants(plugin) {
            let style = self.styles.seen().get(plugin).cloned().unwrap_or_default();
            self.show_popup(plugin, ask, style);
        }
    }

    fn show_popup(&self, plugin: &str, ask: Ask, style: Style) {
        if let Some(show) = &*self.shower.seen() {
            show(plugin, ask, style);
        }
    }

    /// Pass on what the place where the host runs noticed.
    pub fn tell(&self, change: &Change) {
        if *change == Change::Themes {
            *self.themes.held() = None;
        }
        let listeners = self.listeners.seen();
        if listeners.is_empty() && matches!(change, Change::Trouble(_)) {
            self.early.held().push(change.clone());
        }
        for listener in listeners.iter() {
            listener(change);
        }
        if matches!(change, Change::Config | Change::Catalog) {
            self.every_plugin().iter().for_each(|(_, plugin)| plugin.listed());
        }
    }

    /// Nobody waits for this result, so tell when it is a problem.
    fn or_tell<T>(&self, result: Result<T, Problem>) -> Option<T> {
        result.map_err(|problem| self.tell(&Change::Trouble(problem))).ok()
    }

    /// The panel shows or hides. While it is hidden, a change on the disk can
    /// wait: agents and builds write all day.
    pub fn show(&self, shows: bool) {
        if self.rests.swap(!shows, Ordering::SeqCst) && shows {
            self.tell(&Change::Awake);
            let config = self.config();
            for (info, plugin) in self.every_plugin().iter() {
                if !config.off.contains(&info.id) {
                    plugin.shown();
                }
            }
        }
    }

    pub fn is_awake(&self) -> bool {
        !self.rests.load(Ordering::SeqCst)
    }

    /// Say that this is the first start.
    pub fn welcome(&self) {
        self.new.store(true, Ordering::SeqCst);
    }

    /// Whether to ask the user what this is for. Only once.
    pub fn asks_for_preset(&self) -> bool {
        self.new.swap(false, Ordering::SeqCst)
    }

    pub fn presets(&self) -> Result<Vec<Preset>, Problem> {
        presets::all(&*self.world)
    }

    pub fn themes(&self) -> Arc<Themes> {
        let mut themes = self.themes.held();
        Arc::clone(themes.get_or_insert_with(|| Arc::new(Themes::read(&*self.world))))
    }

    pub fn world(&self) -> &Arc<dyn World> {
        &self.world
    }

    pub fn config(&self) -> Arc<Config> {
        Arc::clone(&self.config.seen())
    }

    pub fn catalog(&self) -> Arc<Catalog> {
        Arc::clone(&self.catalog.seen())
    }

    fn every_plugin(&self) -> Arc<Plugins> {
        Arc::clone(&self.plugins.seen())
    }

    /// Those that the user did not turn off.
    fn all_plugins(&self) -> Arc<Plugins> {
        let (all, config) = (self.every_plugin(), self.config());
        if config.off.is_empty() {
            return all;
        }
        let on = all.iter().filter(|(info, _)| !config.off.contains(&info.id));
        Arc::new(on.cloned().collect())
    }

    /// What a kind of item is called, as the plugins say.
    pub fn kind(&self, id: &str) -> Kind {
        let plugins = self.all_plugins();
        let mut kinds = plugins.iter().flat_map(|(info, _)| &info.kinds);
        kinds.find(|kind| kind.id == id).cloned().unwrap_or_else(|| {
            let mut letters = id.chars();
            let first = letters.next().map(|first| first.to_uppercase().to_string());
            Kind::new(id, &format!("{}{}", first.unwrap_or_default(), letters.as_str()), "")
        })
    }

    /// What the kind is called whose items are copies of others, for one that is
    /// not in the list yet.
    pub fn copy_kind(&self) -> Option<String> {
        let plugins = self.all_plugins();
        let mut kinds = plugins.iter().flat_map(|(info, _)| &info.kinds);
        kinds.find(|kind| !kind.copies.is_empty()).map(|kind| kind.id.clone())
    }

    /// What a text is that the user typed or pasted to make something new.
    pub fn read_text(&self, text: &str) -> Reading {
        let plugins = self.all_plugins();
        let read = plugins.iter().find_map(|(_, plugin)| plugin.reads(text));
        read.unwrap_or_else(|| Reading::plain(text))
    }

    /// Let the plugins watch what they bring, for as long as the app runs.
    pub fn follow(self: &Arc<Self>) {
        for (info, plugin) in self.every_plugin().iter() {
            plugin.follow(Base::new(self, &info.id));
        }
    }

    /// The user has a source of this plugin, and neither is off.
    pub(crate) fn wants(&self, plugin: &str) -> bool {
        !self.sources_of(plugin).is_empty()
    }

    pub(crate) fn sources_of(&self, plugin: &str) -> Vec<Scan> {
        let config = self.config();
        let is_on = |source: &&Source| {
            source.plugin == plugin && !source.off && !config.off.contains(&source.plugin)
        };
        config.sources.iter().filter(is_on).map(Source::scan).collect()
    }

    pub fn plugins(&self) -> impl Iterator<Item = Info> {
        let all = self.every_plugin();
        (0..all.len()).map(move |at| all[at].0.clone())
    }

    /// The id and the name of each, without the rest of its description.
    pub fn plugin_names(&self) -> Vec<(String, String)> {
        let all = self.every_plugin();
        all.iter().map(|(info, _)| (info.id.clone(), info.name.clone())).collect()
    }

    /// Where the files of this plugin are, for one in a folder.
    pub fn plugin_folder(&self, id: &str) -> Option<String> {
        let all = self.every_plugin();
        all.iter().find(|(info, _)| info.id == id)?.0.folder.clone()
    }

    /// Whether the plugin with this id wants nothing of its items on the disk.
    fn is_private_plugin(&self, id: &str) -> bool {
        self.every_plugin().iter().any(|(info, _)| info.private && info.id == id)
    }

    fn plugin(&self, id: &str) -> Option<Arc<dyn Plugin>> {
        let plugins = self.all_plugins();
        let (_, plugin) = plugins.iter().find(|(info, _)| info.id == id)?;
        Some(Arc::clone(plugin))
    }

    /// Let a plugin answer a question about `what` in a job that the user waits
    /// for.
    fn ask<T: 'static>(
        &self,
        plugin: &str,
        what: &str,
        answer: impl Fn(Event<T>) + Send + Sync + 'static,
        question: impl FnOnce(&dyn Plugin, Sink<T>) + Send + 'static,
    ) -> Cancel {
        let cancel = Cancel::default();
        let sink = Sink::new(cancel.clone(), answer);
        let missing = format!("The plugin of this {what} is gone");
        self.send(plugin, &missing, true, sink, question);
        cancel
    }

    /// Without the plugin, the answer is that it is `missing`.
    fn send<T: 'static>(
        &self,
        plugin: &str,
        missing: &str,
        urgent: bool,
        sink: Sink<T>,
        question: impl FnOnce(&dyn Plugin, Sink<T>) + Send + 'static,
    ) {
        match self.plugin(plugin) {
            Some(plugin) => {
                self.world.spawn(urgent, Box::new(move || question(plugin.as_ref(), sink)));
            }
            None => sink.done(Err(Problem::new(missing))),
        }
    }

    /// Save something that can be made again.
    fn cache(&self, name: &str, value: &impl Serialize) {
        let text = serde_json::to_string(value)
            .map_err(|error| Problem::new("Cannot fill the cache").because(error));
        self.or_tell(text.and_then(|text| self.world.write(Place::Cache, name, &text)));
    }
}

/// A plugin with what it says about itself, and what the host adds to that.
fn known(plugin: Arc<dyn Plugin>) -> (Info, Arc<dyn Plugin>) {
    let mut info = plugin.info();
    if info.popup {
        info.settings = Some(Style::join(info.settings.unwrap_or_default()));
    }
    (info, plugin)
}

/// A short name for a file in the cache, different for different texts.
fn cache_name(folder: &str, text: &str) -> String {
    let safe = text.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' });
    let safe = safe.collect::<String>();
    let end = &safe[safe.len().saturating_sub(40)..];
    format!("{folder}/{end}-{:016x}.json", hash(text))
}

#[cfg(test)]
pub(crate) mod tests;
