//! Made-up projects, for the tests and for the page that shows navgator. It
//! uses the same plugin contract as everything else and touches no disk.

pub mod page;

use navgator_core::{
    doc::{Block, Doc, Fact},
    host::Host,
    item::{Item, ItemId},
    plugin::{Batch, Info, Plugin, Scan, Sink, Tab},
    world::{Job, Place},
};
use std::sync::Arc;

pub use navgator_core::memory::{Memory, NOW};

pub const CONFIG: &str = include_str!("config.toml");

pub struct Demo {
    pub(crate) items: Vec<Item>,
}

impl Default for Demo {
    fn default() -> Self {
        let items = include_str!("items.json");
        Self { items: serde_json::from_str(items).expect("the demo items are valid") }
    }
}

impl Plugin for Demo {
    fn info(&self) -> Info {
        Info {
            id: "demo".to_string(),
            paths: true,
            name: "Demo".to_string(),
            about: "Made-up projects".to_string(),
            kinds: navgator_product::kinds(),
            names: vec!["branch".to_string()],
            on_request: vec!["is:dirty".to_string()],
            source: Some(serde_json::json!({ "type": "object" })),
            ..Info::default()
        }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        sink.list(Ok(self.items.clone()));
    }

    fn tabs(&self, _item: &Item) -> Vec<Tab> {
        vec![Tab { id: "about".to_string(), title: "About".to_string(), ..Tab::default() }]
    }

    fn preview(&self, item: &Item, _tab: &str, sink: Sink<Doc>) {
        let facts = item
            .facts
            .iter()
            .map(|(key, value)| Fact { icon: None, text: format!("{key} {value}") });
        sink.put(Doc::of([
            Block::Title { text: item.name.clone() },
            Block::Facts { facts: facts.collect() },
            Block::Note { text: item.about.clone().unwrap_or_default() },
        ]));
        sink.done(Ok(()));
    }
}

/// A host with the demo projects.
pub fn host(run: impl Fn(Job) + Send + Sync + 'static) -> Arc<Host> {
    let world = Memory::new(run).of(&navgator_product::PRODUCT).with(
        Place::Config,
        navgator_core::config::FILE,
        CONFIG,
    );
    Host::start(Arc::new(world), vec![Arc::new(Demo::default())])
}

/// The id of a demo item, such as `tidepool/main`.
pub fn id(name: &str) -> ItemId {
    ItemId::path(&format!("/code/{name}"))
}
