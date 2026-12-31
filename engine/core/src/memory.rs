//! A world without a disk, for the demo and the tests, and an ear for what a
//! plugin says.

use crate::{
    plugin::{Cancel, Event, Sink},
    problem::Problem,
    product::Product,
    sync::Held,
    world::{Job, Place, World},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// The day on which the demo and the tests take place.
pub const NOW: i64 = 1_798_300_000;

/// Files in memory. `spawn` hands each job to `run`, so the place where the
/// demo runs decides when.
pub struct Memory {
    files: Mutex<HashMap<(Place, String), String>>,
    run: Box<dyn Fn(Job) + Send + Sync>,
    clock: Box<dyn Fn() -> i64 + Send + Sync>,
    product: &'static Product,
}

impl Memory {
    pub fn new(run: impl Fn(Job) + Send + Sync + 'static) -> Self {
        let (files, clock) = (Mutex::default(), Box::new(|| NOW));
        Self { files, run: Box::new(run), clock, product: &Product::BARE }
    }

    /// Let the time go on, so that what was opened last comes first.
    pub fn clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        self.clock = Box::new(clock);
        self
    }

    pub fn of(self, product: &'static Product) -> Self {
        Self { product, ..self }
    }

    pub fn with(self, place: Place, name: &str, text: &str) -> Self {
        self.files.held().insert((place, name.to_string()), text.to_string());
        self
    }
}

impl World for Memory {
    fn product(&self) -> &'static Product {
        self.product
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn spawn(&self, _urgent: bool, job: Job) {
        (self.run)(job);
    }

    fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
        let files = self.files.held();
        Ok(files.get(&(place, name.to_string())).cloned())
    }

    fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
        self.files.held().insert((place, name.to_string()), text.to_string());
        Ok(())
    }

    fn remove(&self, place: Place, name: &str) -> Result<(), Problem> {
        let inside = format!("{name}/");
        let gone =
            |at: Place, file: &str| at == place && (file == name || file.starts_with(&inside));
        self.files.held().retain(|(at, file), _| !gone(*at, file));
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
        let files = self.files.held();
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
        let files = self.files.held();
        let ours = files.iter().filter(|((at, _), _)| *at == place);
        ours.map(|(_, text)| text.len() as u64).sum()
    }

    fn clear_cache(&self) -> Result<(), Problem> {
        let mut files = self.files.held();
        files.retain(|(place, _), _| *place != Place::Cache);
        Ok(())
    }
}

/// Everything that a plugin sends into a sink, and how it ends.
#[derive(Debug)]
pub struct Heard<T> {
    pub items: Vec<T>,
    pub ends: Vec<Result<(), Problem>>,
}

impl<T> Heard<T> {
    pub fn end(&self) -> &Result<(), Problem> {
        assert_eq!(self.ends.len(), 1, "a call ends exactly once");
        &self.ends[0]
    }

    /// The last thing it sent, when all went well.
    pub fn last(mut self) -> Result<T, Problem> {
        self.end().clone()?;
        self.items.pop().ok_or_else(|| Problem::new("It said nothing"))
    }
}

/// Listen until `ask` returns.
pub fn hear<T: Send + 'static>(cancel: &Cancel, ask: impl FnOnce(Sink<T>)) -> Heard<T> {
    let heard = Arc::new(Mutex::new(Heard { items: Vec::new(), ends: Vec::new() }));
    let ear = Arc::clone(&heard);
    ask(Sink::new(cancel.clone(), move |event| match event {
        Event::Item(item) => ear.held().items.push(item),
        Event::Done(end) => ear.held().ends.push(end),
    }));
    let mut heard = heard.held();
    Heard { items: std::mem::take(&mut heard.items), ends: std::mem::take(&mut heard.ends) }
}
