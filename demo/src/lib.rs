//! Made-up projects, for the tests and for the page that shows navgator. It
//! uses the same plugin contract as everything else and touches no disk.

pub mod page;

use navgator_core::{
    doc::{Block, Doc, Fact},
    host::Host,
    item::{Item, ItemId},
    plugin::{Batch, Info, Plugin, Scan, Sink, Tab},
    problem::Problem,
    world::{Job, Place, World},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// The day on which the demo takes place.
pub const NOW: i64 = 1_798_300_000;

/// Files in memory. `spawn` hands each job to `run`, so the place where the
/// demo runs decides when.
pub struct Memory {
    files: Mutex<HashMap<(Place, String), String>>,
    run: Box<dyn Fn(Job) + Send + Sync>,
    clock: Box<dyn Fn() -> i64 + Send + Sync>,
}

impl Memory {
    pub fn new(run: impl Fn(Job) + Send + Sync + 'static) -> Self {
        Self {
            files: Mutex::default(),
            run: Box::new(run),
            clock: Box::new(|| NOW),
        }
    }

    /// Let the time go on, so that what was opened last comes first.
    pub fn clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        self.clock = Box::new(clock);
        self
    }

    pub fn with(self, place: Place, name: &str, text: &str) -> Self {
        self.files
            .lock()
            .expect("the lock is fine")
            .insert((place, name.to_string()), text.to_string());
        self
    }
}

impl World for Memory {
    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn spawn(&self, _urgent: bool, job: Job) {
        (self.run)(job);
    }

    fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
        let files = self.files.lock().expect("the lock is fine");
        Ok(files.get(&(place, name.to_string())).cloned())
    }

    fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
        self.files
            .lock()
            .expect("the lock is fine")
            .insert((place, name.to_string()), text.to_string());
        Ok(())
    }

    /// The made-up home folder is `/`.
    fn show_path(&self, path: &str) -> String {
        match path.starts_with("/code") {
            true => format!("~{path}"),
            false => path.to_string(),
        }
    }

    fn list(&self, place: Place, folder: &str) -> Result<Vec<String>, Problem> {
        let start = format!("{folder}/");
        let files = self.files.lock().expect("the lock is fine");
        let mut names = files
            .keys()
            .filter(|(at, _)| *at == place)
            .filter_map(|(_, name)| name.strip_prefix(&start))
            .filter(|name| !name.contains('/'))
            .map(str::to_string)
            .collect::<Vec<_>>();
        names.sort();
        Ok(names)
    }

    fn path(&self, place: Place, name: &str) -> Option<String> {
        let folder = match place {
            Place::Config => "config",
            Place::User => "state",
            Place::Cache => "cache",
        };
        Some(format!("/demo/{folder}/{name}"))
    }

    fn size(&self, place: Place) -> u64 {
        let files = self.files.lock().expect("the lock is fine");
        let ours = files.iter().filter(|((at, _), _)| *at == place);
        ours.map(|(_, text)| text.len() as u64).sum()
    }

    fn clear_cache(&self) -> Result<(), Problem> {
        let mut files = self.files.lock().expect("the lock is fine");
        files.retain(|(place, _), _| *place != Place::Cache);
        Ok(())
    }
}

pub const CONFIG: &str = include_str!("config.toml");

pub struct Demo {
    items: Vec<Item>,
}

impl Default for Demo {
    fn default() -> Self {
        let items = include_str!("items.json");
        Self {
            items: serde_json::from_str(items).expect("the demo items are valid"),
        }
    }
}

impl Plugin for Demo {
    fn info(&self) -> Info {
        Info {
            id: "demo".to_string(),
            paths: true,
            name: "Demo".to_string(),
            about: "Made-up projects".to_string(),
            source: Some(serde_json::json!({ "type": "object" })),
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_none() {
            sink.put(Batch::Put(self.items.clone()));
            sink.put(Batch::Complete);
        }
        sink.done(Ok(()));
    }

    fn tabs(&self, _item: &Item) -> Vec<Tab> {
        vec![Tab {
            id: "about".to_string(),
            title: "About".to_string(),
            ..Tab::default()
        }]
    }

    fn preview(&self, item: &Item, _tab: &str, sink: Sink<Doc>) {
        let facts = item.facts.iter().map(|(key, value)| Fact {
            icon: None,
            text: format!("{key} {value}"),
        });
        sink.put(Doc::of([
            Block::Title {
                text: item.name.clone(),
            },
            Block::Facts {
                facts: facts.collect(),
            },
            Block::Note {
                text: item.about.clone().unwrap_or_default(),
            },
        ]));
        sink.done(Ok(()));
    }
}

/// A host with the demo projects.
pub fn host(run: impl Fn(Job) + Send + Sync + 'static) -> Arc<Host> {
    let world = Memory::new(run).with(Place::Config, navgator_core::config::FILE, CONFIG);
    Host::start(Arc::new(world), vec![Arc::new(Demo::default())])
}

/// The id of a demo item, such as `tidepool/main`.
pub fn id(name: &str) -> ItemId {
    ItemId::path(&format!("/code/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::list::{Ask, Row, View};

    #[test]
    fn search_a_repo_fold_it_and_go_on() {
        let host = host(|job| job());
        let catalog = host.catalog();
        let mut ask = Ask {
            text: "tide".to_string(),
            now: NOW,
            ..Ask::default()
        };
        let rows = |ask: &Ask| {
            View::of(&catalog, ask)
                .rows
                .into_iter()
                .map(|row| match row {
                    Row::Item(row) => (catalog.entries[row.entry].item.id.clone(), row.depth),
                    other => panic!("only items: {other:?}"),
                })
                .collect::<Vec<_>>()
        };
        let repo = (id("acorn/tidepool"), 0);
        assert!(rows(&ask).contains(&repo));
        // Without a search, a repo is one row and its owner folder is none.
        ask.text.clear();
        let plain = rows(&ask);
        assert!(plain.contains(&repo));
        assert!(plain.iter().all(|(_, depth)| *depth == 0));
        assert!(!plain.iter().any(|(row, _)| *row == id("acorn")));
        ask.open.insert(repo.0.clone(), true);
        assert!(rows(&ask).iter().any(|(_, depth)| *depth == 1));
        ask.group = true;
        assert!(rows(&ask).iter().any(|(row, _)| *row == id("acorn")));
    }
}
