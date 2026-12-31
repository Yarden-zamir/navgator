//! Where the items of the list come from: the sources of the config, what they
//! brought last time, and the live search.

// spec: docs/specs/freshness.md

use super::{cache_name, marks::space, Change, Host};
use crate::{
    catalog::{self, Status},
    config::Source,
    doc::{Block, Doc},
    item::{Item, ItemId},
    plugin::{Batch, Cancel, Event, Info, Scan, Sink},
    problem::Problem,
    sync::{Held, Shared},
    world::Place,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::{atomic::Ordering, Arc},
};

/// Seconds until a source that nobody watches is worth another look.
pub(super) const PATIENCE: i64 = 600;
/// The same after a look that failed. After waking, the network needs a moment.
const RETRY: i64 = 30;

#[derive(Default)]
pub struct State {
    pub(super) found: Vec<Found>,
    /// The number of the last source.
    pub(super) next: u64,
    /// The kinds that stay in the list only for what the user said about them.
    pub(super) brief: BTreeSet<String>,
    live: Live,
    /// Items that a preview showed, by the name of the preview, with the plugin
    /// that brought them. The last ones come last.
    seen: Vec<(String, String, Vec<Item>)>,
    pub(super) version: u64,
    /// When the last catalog was built.
    built: i64,
}

/// The folder of the lists in the cache.
const ITEMS: &str = "items";

/// So many previews keep their items in the catalog.
const SEEN: usize = 40;

/// The items of one `[[sources]]` entry.
#[derive(Default)]
pub struct Found {
    /// Never changes and never comes back, also when the config moves the entry.
    pub(super) number: u64,
    pub(super) source: Source,
    /// Stops the looks that run now.
    pub(super) cancel: Cancel,
    /// A good look ended once, now or before the start. It can have found
    /// nothing.
    pub(super) known: bool,
    /// When the last full look began.
    looked: i64,
    /// Shared, so that a new catalog can take them all in a moment.
    pub(super) items: BTreeMap<ItemId, Arc<Item>>,
    /// The spaces of the ids that it brought since the start.
    pub(super) spaces: BTreeSet<String>,
    /// The full look that runs now.
    look: Option<Look>,
    /// The list says that it loads.
    says_so: bool,
    /// The last look failed. The items are those of the last good one.
    problem: Option<Problem>,
    /// The snapshot does not have the last changes.
    unsaved: bool,
}

/// What a full look has said so far. A small one needs none: it cannot know what
/// is gone.
#[derive(Default)]
struct Look {
    seen: HashSet<ItemId>,
    /// What it could not look into.
    unsure: HashSet<ItemId>,
}

impl Look {
    /// It sits below something that the look could not look into.
    fn is_unsure(&self, id: &ItemId, items: &BTreeMap<ItemId, Arc<Item>>) -> bool {
        let parent = |id: &&ItemId| items.get(*id)?.parent.as_ref();
        // A circle of parents ends too.
        let mut above = std::iter::successors(Some(id), parent).take(32);
        above.any(|id| self.unsure.contains(id))
    }
}

/// An item of the live search.
struct Far {
    /// The number of its source, and what the user calls that.
    source: u64,
    name: String,
    /// Of a private plugin.
    private: bool,
    /// The number of the search that brought it.
    turn: u64,
    item: Arc<Item>,
}

/// The live search and what it found. The items of the one before stay until
/// the source has answered the new one, so that a list never empties on a key.
#[derive(Default)]
struct Live {
    /// The number of the search.
    turn: u64,
    cancel: Cancel,
    /// Sources that still look.
    open: usize,
    items: BTreeMap<ItemId, Far>,
}

/// The start of a [`Snapshot`], to see whose it is.
#[derive(Deserialize)]
struct Whose {
    source: Source,
}

/// The items of a source from the last time, in the cache.
#[derive(Serialize, Deserialize)]
struct Snapshot {
    /// The entry that brought them. Another entry must not use them.
    source: Source,
    items: Vec<Arc<Item>>,
}

/// By what the entry says, so that it stays when others come and go.
fn snapshot_name(source: &Source) -> String {
    let options = Value::Object(source.options.clone());
    cache_name(ITEMS, &format!("{} {options} {}", source.plugin, source.name()))
}

impl State {
    pub(super) fn is_listed(&self, id: &ItemId) -> bool {
        self.found.iter().any(|found| found.items.contains_key(id))
    }

    /// An item that only the live search found, with its source.
    pub(super) fn found_live(&self, id: &ItemId) -> Option<(String, Item)> {
        if let Some(far) = self.live.items.get(id) {
            return Some((far.name.clone(), Item::clone(&far.item)));
        }
        let mut seen = self.seen.iter().rev();
        seen.find_map(|(_, plugin, items)| {
            let item = items.iter().find(|item| item.id == *id)?;
            Some((plugin.clone(), item.clone()))
        })
    }
}

impl Found {
    /// Take in what a look said. Gives whether the items changed.
    fn take(&mut self, batch: Batch, partial: bool) -> bool {
        let look = self.look.as_mut().filter(|_| !partial);
        match (batch, look) {
            (Batch::Put(items), mut look) => {
                let mut changed = false;
                for item in items {
                    if let Some(space) = space(&item.id).filter(|one| !self.spaces.contains(*one)) {
                        self.spaces.insert(space.to_string());
                    }
                    if let Some(look) = &mut look {
                        look.seen.insert(item.id.clone());
                    }
                    if self.items.get(&item.id).is_none_or(|have| **have != item) {
                        self.items.insert(item.id.clone(), Arc::new(item));
                        changed = true;
                    }
                }
                changed
            }
            (Batch::Gone(ids), _) => {
                let gone = ids.iter().filter_map(|id| self.items.remove(id));
                gone.count() > 0
            }
            (Batch::Unsure(ids), Some(look)) => {
                look.unsure.extend(ids);
                false
            }
            (Batch::Complete, Some(look)) => {
                let missing = self.items.keys().filter(|id| !look.seen.contains(*id));
                let gone = missing.filter(|id| !look.is_unsure(id, &self.items));
                let gone = gone.cloned().collect::<Vec<_>>();
                gone.iter().for_each(|id| drop(self.items.remove(id)));
                !gone.is_empty()
            }
            // A look at a few paths cannot know that the rest is gone.
            (Batch::Unsure(_) | Batch::Complete, None) => false,
        }
    }
}

impl Host {
    /// A source with the items of the last time.
    pub(super) fn last_known(&self, number: u64, source: &Source) -> Found {
        if self.is_private_plugin(&source.plugin) {
            return Found { number, source: source.clone(), ..Found::default() };
        }
        // A cache that cannot be read is no cache.
        let text = self.world.read(Place::Cache, &snapshot_name(source)).ok().flatten();
        let snapshot = text.and_then(|text| serde_json::from_str::<Snapshot>(&text).ok());
        let snapshot = snapshot.filter(|snapshot| snapshot.source == *source);
        let known = snapshot.is_some();
        let items = snapshot.into_iter().flat_map(|snapshot| snapshot.items);
        let items = items.map(|item| (item.id.clone(), item)).collect::<BTreeMap<_, _>>();
        Found { number, source: source.clone(), known, items, ..Found::default() }
    }

    /// Look at the sources again. With `changed`, only at these paths.
    pub fn refresh(self: &Arc<Self>, changed: &[String]) {
        let all = changed.is_empty();
        // A source without a plugin says so when it is asked.
        self.look(changed, false, |_, info| all || info.is_none_or(|info| info.paths));
        if all {
            // The list says that it loads.
            self.later();
        }
    }

    /// Something changed for the sources of this plugin alone.
    pub fn refresh_plugin(self: &Arc<Self>, id: &str) {
        self.look(&[], false, |found, _| found.source.plugin == id);
    }

    /// Look at everything, also where a plugin thinks that it knows enough.
    pub fn renew(self: &Arc<Self>) {
        self.look(&[], true, |_, _| true);
        self.later();
    }

    /// The user is here: look again where nobody tells us of changes and the
    /// last look is some time ago.
    pub fn due(self: &Arc<Self>) {
        let old = self.world.now() - PATIENCE;
        self.look(&[], false, |found, info| {
            found.looked < old && info.is_none_or(|info| !info.paths)
        });
    }

    /// Throw the cache away and fill it again. The list stays as it is
    /// meanwhile.
    pub fn clear_cache(self: &Arc<Self>) -> Result<(), Problem> {
        self.world.clear_cache()?;
        *self.docs.held() = Default::default();
        for found in &mut self.state.held().found {
            // Without a change nobody would write the list again.
            found.unsaved = true;
        }
        self.renew();
        Ok(())
    }

    /// Look again at the sources that `wants` picks, with their plugin.
    pub(super) fn look(
        self: &Arc<Self>,
        changed: &[String],
        fresh: bool,
        wants: impl Fn(&Found, Option<&Info>) -> bool,
    ) {
        let plugins = self.all_plugins();
        let infos = || plugins.iter().map(|(info, _)| info);
        let wants =
            |found: &&Found| wants(found, infos().find(|info| info.id == found.source.plugin));
        let state = self.state.held();
        let numbers = state.found.iter().filter(wants).map(|found| found.number);
        let numbers = numbers.collect::<Vec<_>>();
        drop(state);
        for number in numbers {
            self.scan(number, changed, fresh);
        }
    }

    fn scan(self: &Arc<Self>, number: u64, changed: &[String], fresh: bool) {
        let mut state = self.state.held();
        // Another thread may have used a config without it meanwhile.
        let Some(found) = state.found.iter_mut().find(|found| found.number == number) else {
            return;
        };
        let partial = !changed.is_empty();
        // A full look replaces the one before; a small one runs beside it.
        if !partial {
            found.cancel.cancel();
            found.cancel = Cancel::default();
            found.look = Some(Look::default());
            found.looked = self.world.now();
        }
        let scan = Scan { changed: changed.to_vec(), fresh, ..found.source.scan() };
        let (plugin, cancel) = (found.source.plugin.clone(), found.cancel.clone());
        drop(state);
        let (host, stopped) = (Arc::clone(self), cancel.clone());
        let sink = Sink::new(cancel, move |event| host.scanned(number, partial, &stopped, event));
        let missing = format!("There is no plugin {plugin:?} for this source");
        self.send(&plugin, &missing, false, sink, move |plugin, sink| plugin.scan(&scan, sink));
    }

    pub(super) fn scanned(
        self: &Arc<Self>,
        number: u64,
        partial: bool,
        stopped: &Cancel,
        event: Event<Batch>,
    ) {
        let mut state = self.state.held();
        // Rules such as `changed:>30d` hide and show with the time alone.
        let aged = self.world.now() - state.built >= PATIENCE && self.config().asks_time();
        // Only now nobody else can stop it. What a stopped look says late must
        // not count for the one that took its place.
        if stopped.is_cancelled() {
            return;
        }
        let Some(found) = state.found.iter_mut().find(|found| found.number == number) else {
            return;
        };
        // Something to show, or to take away. A look that finds what was there
        // builds no new list: the user opened the panel and types already.
        let mut news = false;
        let done = matches!(event, Event::Done(_));
        match event {
            Event::Item(batch) => {
                let changed = found.take(batch, partial);
                found.unsaved |= changed;
                news |= changed;
            }
            // A good look at one path does not undo what went wrong with the
            // whole list, but a bad one counts.
            Event::Done(Err(problem)) if partial => {
                news = found.problem.as_ref() != Some(&problem);
                found.problem = Some(problem);
            }
            Event::Done(_) if partial => {}
            Event::Done(result) => {
                found.look = None;
                let problem = result.err();
                news = found.says_so || found.problem != problem || aged;
                found.problem = problem;
                if found.problem.is_some() {
                    found.looked = self.world.now() - PATIENCE + RETRY;
                } else {
                    // Also save that there is nothing.
                    found.unsaved |= !found.known;
                    found.known = true;
                }
            }
        }
        // What a failed look did find is true all the same.
        let private = self.is_private_plugin(&found.source.plugin);
        let complete = done && !partial && found.problem.is_none();
        let save = done && std::mem::take(&mut found.unsaved) && !private;
        let snapshot = save.then(|| Snapshot {
            source: found.source.clone(),
            items: found.items.values().cloned().collect(),
        });
        drop(state);
        if news {
            self.later();
        }
        if let Some(snapshot) = snapshot {
            self.cache(&snapshot_name(&snapshot.source), &snapshot);
        }
        if private && complete {
            self.or_tell(self.forget_uses(number));
        }
    }

    /// Whether a private plugin brought this item. What nobody knows counts as
    /// private.
    pub(super) fn is_private(&self, id: &ItemId) -> bool {
        self.catalog().get(id).is_none_or(|entry| entry.private)
    }

    /// The same for an item of a file, which has only a name for its source. It
    /// can be that of two sources, or of a plugin whose preview brought it, and
    /// one of them is enough.
    pub(super) fn can_be_private(&self, state: &State, name: &str) -> bool {
        let mut named = state.found.iter().filter(|found| found.source.name() == name);
        named.any(|found| self.is_private_plugin(&found.source.plugin))
            || self.is_private_plugin(name)
    }

    /// Clean up what older versions wrote, and what is of a plugin that is
    /// private now.
    pub(super) fn forget_private(self: &Arc<Self>) {
        let host = Arc::clone(self);
        let work = move || {
            let world = &host.world;
            host.or_tell(world.remove(Place::Cache, super::previews::OLD_TABS));
            for file in host.or_tell(world.list(Place::Cache, ITEMS)).unwrap_or_default() {
                let name = format!("{ITEMS}/{file}");
                let text = world.read(Place::Cache, &name).ok().flatten().unwrap_or_default();
                let whose = serde_json::from_str::<Whose>(&text);
                if whose.is_ok_and(|whose| host.is_private_plugin(&whose.source.plugin)) {
                    host.or_tell(world.remove(Place::Cache, &name));
                }
            }
            host.or_tell(host.let_go_of_private());
        };
        self.world.spawn(false, Box::new(work));
    }

    /// Search beyond the lists, for example on GitHub. What it finds joins the
    /// catalog until the next search. An empty text ends the search.
    pub fn search(self: &Arc<Self>, text: &str) {
        self.search_in(text, true);
    }

    /// Without `far`, only the plugins that answer in a moment look.
    pub(super) fn search_in(self: &Arc<Self>, text: &str, far: bool) {
        let plugins = self.all_plugins();
        let asks = |source: &Source| {
            let mut infos = plugins.iter().map(|(info, _)| info);
            infos.any(|info| info.id == source.plugin && (far || info.near))
        };
        let mut state = self.state.held();
        let sources = state.found.iter().map(|found| (found.number, found.source.clone()));
        let mut sources = sources.collect::<Vec<_>>();
        sources.retain(|(_, source)| !text.is_empty() && asks(source));
        let live = &mut state.live;
        live.cancel.cancel();
        live.cancel = Cancel::default();
        live.turn += 1;
        live.open = sources.len();
        let (turn, cancel) = (live.turn, live.cancel.clone());
        // Nobody replaces what a source brought that is not asked now.
        let had = live.items.len();
        live.items.retain(|_, far| sources.iter().any(|(number, _)| *number == far.source));
        let had = live.items.len() < had;
        drop(state);
        if had {
            self.later();
        }
        for (number, source) in sources {
            let private = self.is_private_plugin(&source.plugin);
            let (scan, text) = (source.scan(), text.to_string());
            let (host, name) = (Arc::clone(self), scan.source.clone());
            let sink = Sink::new(cancel.clone(), move |event| {
                let far = |item| {
                    let (name, item) = (name.clone(), Arc::new(item));
                    Far { source: number, name, private, turn, item }
                };
                host.found_live(turn, number, event, far);
            });
            self.send(&source.plugin, "", true, sink, move |plugin, sink| {
                plugin.search(&scan, &text, sink);
            });
        }
    }

    fn found_live(
        self: &Arc<Self>,
        turn: u64,
        source: u64,
        event: Event<Batch>,
        far: impl Fn(Item) -> Far,
    ) {
        let mut state = self.state.held();
        let live = &mut state.live;
        // Nobody waits for a search that was replaced.
        if live.turn != turn {
            return;
        }
        let result = match event {
            Event::Item(Batch::Put(items)) => {
                live.items.extend(items.into_iter().map(|item| (item.id.clone(), far(item))));
                Ok(())
            }
            Event::Item(_) => return,
            Event::Done(result) => {
                live.open -= 1;
                if result.is_ok() {
                    live.items.retain(|_, far| far.source != source || far.turn == turn);
                }
                result
            }
        };
        let ended = live.open == 0;
        // A world may run the next job at once.
        drop(state);
        // At the end, the front end stops to say that it searches.
        if self.or_tell(result).is_some() || ended {
            self.later();
        }
    }

    /// A preview has these items. They join the catalog, but not the list.
    pub(super) fn saw(self: &Arc<Self>, name: &str, plugin: &str, doc: &Doc) {
        let items = doc.blocks.iter().filter_map(|block| match block {
            Block::Items { items, .. } => Some(items),
            _ => None,
        });
        let items = items.flatten().map(|item| Item { aside: true, ..item.clone() });
        let items = items.collect::<Vec<_>>();
        let mut state = self.state.held();
        let old = state.seen.iter().position(|(have, ..)| have == name);
        let old = old.map(|at| state.seen.remove(at).2).unwrap_or_default();
        let same = old == items;
        if !items.is_empty() {
            state.seen.push((name.to_string(), plugin.to_string(), items));
        }
        let many = state.seen.len().saturating_sub(SEEN);
        state.seen.drain(..many);
        drop(state);
        if !same {
            self.later();
        }
    }

    /// The items that are only there because of the live search.
    pub fn live(&self) -> HashSet<ItemId> {
        let (kept, marks) = (self.kept.now(), self.marks.now());
        let state = self.state.held();
        let live = state.live.items.keys();
        let only = live.filter(|id| !state.stays(id, &kept, &marks) && !state.is_listed(id));
        only.cloned().collect()
    }

    /// A live search still runs. A change of the catalog follows its end.
    pub fn searching(&self) -> bool {
        self.state.held().live.open > 0
    }

    /// Build the catalog soon. Many calls in a row build it once.
    pub(super) fn later(self: &Arc<Self>) {
        if !self.building.swap(true, Ordering::SeqCst) {
            let host = Arc::clone(self);
            self.world.spawn(true, Box::new(move || host.rebuild()));
        }
    }

    pub(super) fn rebuild(&self) {
        // One after the other. What changes from here on asks for the next one.
        let turn = self.builds.held();
        self.building.store(false, Ordering::SeqCst);
        let (config, now) = (self.config(), self.world.now());
        let (kept, marks) = (self.kept.now(), self.marks.now());
        let mut state = self.state.held();
        state.version += 1;
        state.built = now;
        let version = state.version;
        // Only what a look at the state needs. To build takes long, and each
        // letter that the user types asks for the state too.
        // Each source with what the user calls it, and whether it is private.
        let mut names = Vec::<(String, bool)>::new();
        let mut all = Vec::<(usize, Arc<Item>)>::new();
        for found in &mut state.found {
            found.says_so = found.look.is_some();
            let items = found.items.values().map(|item| (names.len(), Arc::clone(item)));
            all.extend(items);
            let private = self.is_private_plugin(&found.source.plugin);
            names.push((found.source.name().to_string(), private));
        }
        for far in state.live.items.values() {
            all.push((names.len(), Arc::clone(&far.item)));
            names.push((far.name.clone(), far.private));
        }
        for (_, (source, item)) in kept.iter().filter(|(id, _)| state.stays(id, &kept, &marks)) {
            all.push((names.len(), Arc::new(item.clone())));
            names.push((source.clone(), self.can_be_private(&state, source)));
        }
        for (_, plugin, items) in &state.seen {
            all.extend(items.iter().map(|item| (names.len(), Arc::new(item.clone()))));
            names.push((plugin.clone(), self.is_private_plugin(plugin)));
        }
        let sources = state.found.iter().map(|found| Status {
            source: found.source.name().to_string(),
            plugin: found.source.plugin.clone(),
            items: found.items.len(),
            loading: found.look.is_some(),
            problem: found.problem.clone(),
        });
        let sources = sources.collect();
        drop(state);

        let found = all.iter().map(|(name, item)| (names[*name].0.as_str(), &**item));
        let mut catalog = catalog::build(found, &marks, &config.rules, now);
        catalog
            .keep_private(all.iter().filter(|(name, _)| names[*name].1).map(|(_, item)| &item.id));
        (catalog.version, catalog.sources) = (version, sources);
        let plugins = self.every_plugin();
        let facts = plugins.iter().flat_map(|(info, _)| &info.names);
        catalog.names_in = facts.cloned().collect::<BTreeSet<_>>().into_iter().collect();
        // Now, and not while the user types the first letter.
        catalog.index();
        let old = std::mem::replace(&mut *self.catalog.changed(), Arc::new(catalog));
        drop(old);
        // Who hears of it can ask for more at once.
        drop(turn);
        self.tell(&Change::Catalog);
    }
}
