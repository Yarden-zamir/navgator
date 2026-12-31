//! The tabs of an item and what is in them, now and the last time.

// spec: docs/specs/previews.md

use super::{cache_name, Host};
use crate::{
    doc::Doc,
    item::{Item, ItemId},
    plugin::{Cancel, Event, Tab},
    problem::Problem,
    sync::Held,
    world::Place,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// A tab with the plugin that draws it.
#[derive(Clone, Debug, Default, PartialEq)]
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

    /// Its place in the cache.
    fn name(&self, item: &ItemId) -> String {
        cache_name(TABS, &format!("{} {} {item}", self.plugin, self.tab.id))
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

/// The folder in the cache.
const TABS: &str = "tabs";
/// The one of older versions. It also had previews of what is private, under
/// names that do not tell which.
pub(super) const OLD_TABS: &str = "previews";

/// So many previews stay in memory. The rest is only in the cache.
const WARM: usize = 300;

/// The previews in memory, by their name in the cache.
#[derive(Default)]
pub struct Docs {
    all: HashMap<String, (u64, Arc<Doc>)>,
    /// Counts each use, so the lowest number is the longest unused.
    turn: u64,
}

impl Docs {
    fn get(&mut self, name: &str) -> Option<Arc<Doc>> {
        self.turn += 1;
        let (used, doc) = self.all.get_mut(name)?;
        *used = self.turn;
        Some(Arc::clone(doc))
    }

    fn put(&mut self, name: &str, doc: &Arc<Doc>) {
        self.turn += 1;
        self.all.insert(name.to_string(), (self.turn, Arc::clone(doc)));
        if self.all.len() > WARM {
            let oldest = self.all.iter().min_by_key(|(_, (used, _))| *used);
            let oldest = oldest.map(|(name, _)| name.clone());
            self.all.remove(&oldest.unwrap_or_default());
        }
    }
}

impl Host {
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
        let mut tabs = Vec::new();
        for (info, plugin) in self.all_plugins().iter() {
            tabs.extend(plugin.tabs(item).into_iter().map(|tab| {
                let mut tab = TabOf { plugin: info.id.clone(), tab, fixed: false };
                tab.fixed = rows.place(&tab.key()).is_some();
                tab
            }));
        }
        tabs.sort_by_cached_key(|tab| {
            let key = tab.key();
            (rows.is_below(&key), rows.place(&key).unwrap_or(usize::MAX), -tab.tab.rank)
        });
        tabs
    }

    /// The last known state of a tab, for the moment before [`Self::preview`].
    pub fn known_preview(&self, item: &Item, tab: &TabOf) -> Option<Arc<Doc>> {
        self.known_doc(&tab.name(&item.id))
    }

    /// The last known state comes at once, the fresh one follows. Cancel it
    /// when the user moves on.
    pub fn preview(
        self: &Arc<Self>,
        item: &Item,
        tab: &TabOf,
        answer: impl Fn(Preview) + Send + Sync + 'static,
    ) -> Cancel {
        let name = tab.name(&item.id);
        if let Some(doc) = self.known_doc(&name) {
            self.saw(&name, &tab.plugin, &doc);
            answer(Preview::Doc { doc, fresh: false });
        }
        // A plugin can also show what another one keeps for itself.
        let private = self.is_private_plugin(&tab.plugin) || self.is_private(&item.id);
        let (host, from) = (Arc::clone(self), tab.plugin.clone());
        let last = Mutex::new(None);
        let answer = move |event| match event {
            Event::Item(doc) => {
                let doc = Arc::new(doc);
                host.saw(&name, &from, &doc);
                *last.held() = Some(Arc::clone(&doc));
                answer(Preview::Doc { doc, fresh: true });
            }
            Event::Done(result) => {
                // Keep only what came to a good end.
                if result.is_ok() {
                    host.keep_doc(&name, last.held().take(), private);
                }
                answer(Preview::Done(result));
            }
        };
        let (item, id) = (item.clone(), tab.tab.id.clone());
        self.ask(&tab.plugin, "preview", answer, move |plugin, sink| {
            plugin.preview(&item, &id, sink);
        })
    }

    fn known_doc(&self, name: &str) -> Option<Arc<Doc>> {
        if let Some(doc) = self.docs.held().get(name) {
            return Some(doc);
        }
        // Other tabs do not wait for the disk.
        let text = self.world.read(Place::Cache, name).ok()??;
        let doc = Arc::new(serde_json::from_str::<Option<Doc>>(&text).ok()??);
        self.docs.held().put(name, &doc);
        Some(doc)
    }

    /// `None` when there is nothing to see any more, such as a website that is
    /// gone.
    fn keep_doc(&self, name: &str, doc: Option<Arc<Doc>>, private: bool) {
        if self.known_doc(name) == doc {
            return;
        }
        match &doc {
            Some(doc) => self.docs.held().put(name, doc),
            None => drop(self.docs.held().all.remove(name)),
        }
        // The world has no way to delete, so nothing is a document too.
        if !private {
            self.cache(name, &doc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_warm_ones_stay() {
        let name = |at: usize| at.to_string();
        let mut docs = Docs::default();
        for at in 0..WARM {
            docs.put(&name(at), &Arc::default());
        }
        assert!(docs.get(&name(0)).is_some(), "used just now");
        docs.put(&name(WARM), &Arc::default());
        assert_eq!(docs.all.len(), WARM);
        assert!(docs.get(&name(0)).is_some());
        assert!(docs.get(&name(1)).is_none());
    }
}
