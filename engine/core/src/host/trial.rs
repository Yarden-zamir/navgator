//! Questions of the settings: what a source would bring, and what a plugin
//! brings.

use super::Host;
use crate::{
    catalog::Catalog,
    config::Source,
    item::Item,
    plugin::{Action, Batch, Cancel, Event, Scan, Suggestion, Values, SOURCE},
};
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
    /// The actions that it would have if it were not off.
    pub asleep: BTreeMap<String, String>,
}

/// One item of each kind in the list.
fn samples(catalog: &Catalog) -> impl Iterator<Item = &Item> {
    let mut kinds = BTreeSet::new();
    let items = catalog.entries.iter().map(|entry| &entry.item);
    let new = items.filter(move |item| {
        let place = (item.path.is_some(), item.url.is_some(), item.site.is_some());
        kinds.insert((&item.kind, place, item.fact("lang")))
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
        let answer = move |event| match event {
            Event::Item(Batch::Put(items)) => answer(Event::Item(items)),
            Event::Item(_) => {}
            Event::Done(result) => answer(Event::Done(result)),
        };
        let scan = Scan { trial: true, ..source.scan() };
        self.ask(&source.plugin, "source", answer, move |plugin, sink| plugin.scan(&scan, sink))
    }

    /// Values for a field of a source, while the user fills in its form.
    pub fn suggest_source(
        &self,
        plugin: &str,
        field: &str,
        values: &Values,
        answer: impl Fn(Event<Vec<Suggestion>>) + Send + Sync + 'static,
    ) -> Cancel {
        self.suggest(None, &Action::new(SOURCE, "", "").of(plugin), field, values, answer)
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
        let (every, config) = (self.every_plugin(), self.config());
        for item in samples(&catalog) {
            for (info, plugin) in every.iter().filter(|(info, _)| config.off.contains(&info.id)) {
                let asleep = &mut all.entry(info.id.clone()).or_default().asleep;
                asleep.extend(plugin.actions(item).into_iter().map(|one| (one.id, one.label)));
            }
            for tab in self.all_tabs(item) {
                let key = tab.key();
                let previews = &mut all.entry(tab.plugin).or_default().previews;
                let title = previews.entry(key).or_insert(tab.tab.title.clone());
                // A title such as the address of a website is of one item.
                if *title != tab.tab.title {
                    title.clear();
                }
            }
            for Action { plugin, id, label, .. } in self.actions(item) {
                all.entry(plugin).or_default().actions.insert(id, label);
            }
            for Action { plugin, id, label, .. } in self.creators(Some(item)) {
                all.entry(plugin).or_default().creators.insert(id, label);
            }
        }
        all
    }
}
