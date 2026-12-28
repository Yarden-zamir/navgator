//! Questions of the settings: what a source would bring, what a plugin brings,
//! and why an item does not show.

use super::Host;
use crate::{
    catalog::Catalog,
    config::Source,
    item::{Item, ItemId},
    list::{self, HiddenReason},
    plugin::{Action, Batch, Cancel, Event, Scan, Sink, Suggestion, Values, SOURCE},
    sync::Held,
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
        let cancel = Cancel::default();
        let sink = Sink::new(cancel.clone(), move |event| match event {
            Event::Item(Batch::Put(items)) => answer(Event::Item(items)),
            Event::Item(_) => {}
            Event::Done(result) => answer(Event::Done(result)),
        });
        let scan = Scan { trial: true, ..source.scan() };
        let missing = "The plugin of this source is gone";
        self.ask(&source.plugin, missing, true, sink, move |plugin, sink| plugin.scan(&scan, sink));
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
        self.suggest(None, &Action::new(SOURCE, "", "").of(plugin), field, values, answer)
    }

    pub fn why_hidden(&self, id: &ItemId) -> Option<HiddenReason> {
        let catalog = self.catalog();
        let id = &catalog.get(id)?.item.id;
        let marks = self.state.held().marks.clone();
        list::why_hidden(&catalog, id, &marks, &self.config().rules, self.world.now())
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
