//! Questions of the settings: what a source would bring, what a plugin brings,
//! and why an item does not show.

use super::{lock, Host};
use crate::{
    catalog::Catalog,
    config::Source,
    item::{Item, ItemId},
    list::{self, HiddenReason},
    plugin::{Batch, Cancel, Event, Scan, Sink, Suggestion, Values, SOURCE},
    problem::Problem,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// What a plugin adds, by the names that the user sees.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Brings {
    /// By their key in `preview.off`.
    pub previews: BTreeMap<String, String>,
    /// The names by the ids.
    pub actions: BTreeMap<String, String>,
    pub creators: BTreeMap<String, String>,
}

/// One item of each kind in the list.
fn samples(catalog: &Catalog) -> impl Iterator<Item = &Item> {
    let mut kinds = BTreeSet::new();
    let items = catalog.entries.iter().map(|entry| &entry.item);
    let new = items.filter(move |item| {
        let place = (item.path.is_some(), item.url.is_some(), item.site.is_some());
        kinds.insert((item.kind.clone(), place, item.facts.get("lang").cloned()))
    });
    new.take(40)
}

impl Host {
    /// Ask a source for its items without a change to the list. The items come
    /// in parts, as the plugin finds them.
    pub fn try_source(
        &self,
        source: &Source,
        answer: impl Fn(Event<Vec<Item>>) + Send + Sync + 'static,
    ) -> Cancel {
        let cancel = Cancel::default();
        let sink = Sink::new(cancel.clone(), move |event| match event {
            Event::Item(Batch::Put(items)) => answer(Event::Item(items)),
            Event::Item(_) => {}
            Event::Done(result) => answer(Event::Done(result)),
        });
        let scan = Scan {
            source: source.name().to_string(),
            options: Value::Object(source.options.clone()),
            trial: true,
            ..Scan::default()
        };
        match self.plugin(&source.plugin) {
            Some(plugin) => {
                let job = Box::new(move || plugin.scan(&scan, sink));
                self.world.spawn(true, job);
            }
            None => sink.done(Err(Problem::new("The plugin of this source is gone"))),
        }
        cancel
    }

    /// Values for a field of a source, while the user fills in its form.
    pub fn suggest_source(
        &self,
        plugin: &str,
        field: &str,
        values: &Values,
        answer: impl Fn(Event<Vec<Suggestion>>) + Send + Sync + 'static,
    ) -> Cancel {
        let cancel = Cancel::default();
        let sink = Sink::new(cancel.clone(), answer);
        if let Some(plugin) = self.plugin(plugin) {
            let (field, values) = (field.to_string(), values.clone());
            let job = Box::new(move || plugin.suggest(None, SOURCE, &field, &values, sink));
            self.world.spawn(true, job);
        }
        cancel
    }

    pub fn why_hidden(&self, id: &ItemId) -> Option<HiddenReason> {
        let catalog = self.catalog();
        let id = &catalog.get(id)?.item.id;
        let config = self.config();
        let marks = lock(&self.state).marks.clone();
        list::why_hidden(&catalog, id, &marks, &config.rules, self.world.now())
    }

    /// [`Host::learn`] for the items that [`Self::brings`] asks for.
    pub fn learn_samples(self: &Arc<Self>) {
        for item in samples(&self.catalog()) {
            self.learn(item);
        }
    }

    /// What each plugin brings, by its id. It asks for one item of each kind
    /// in the list, so it knows what the user can meet and not all there is.
    /// Some plugins say more after [`Self::learn_samples`].
    pub fn brings(&self) -> BTreeMap<String, Brings> {
        let catalog = self.catalog();
        let mut all = BTreeMap::<String, Brings>::new();
        for item in samples(&catalog) {
            for tab in self.all_tabs(item) {
                let key = tab.key();
                let brings = all.entry(tab.plugin).or_default();
                let title = brings.previews.entry(key).or_insert(tab.tab.title.clone());
                // A title such as the address of a website is of one item.
                if *title != tab.tab.title {
                    title.clear();
                }
            }
            for action in self.actions(item) {
                let brings = all.entry(action.plugin).or_default();
                brings.actions.insert(action.id, action.label);
            }
            for action in self.creators(Some(item)) {
                let brings = all.entry(action.plugin).or_default();
                brings.creators.insert(action.id, action.label);
            }
        }
        all
    }
}
