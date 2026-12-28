//! Repos of GitHub, cloned or not. Everything goes through the GitHub CLI,
//! which knows the login of the user.

mod act;
mod api;
mod lists;
mod pages;
mod readme;
mod repo;
mod search;
#[cfg(test)]
mod tape;
mod time;
mod twin;
mod wire;

use api::Api;
use lists::Options;
use navgator_core::{
    doc::Doc,
    item::{Icon, Item},
    plugin::{Action, Batch, Info, Outlook, Plugin, Scan, Sink, Step, Suggestion, Tab, Values},
    problem::Problem,
    world::World,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, RwLock},
};
use wire::Gh;

const ID: &str = "github";

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    program: Option<String>,
}

pub struct Github {
    api: Api,
    /// Pictures of private repos, which only `gh` may load.
    pictures: PathBuf,
    /// Those of the last look, for questions that name no source.
    options: RwLock<Options>,
}

impl Github {
    /// `pictures` is a folder in the cache.
    pub fn new(world: Arc<dyn World>, pictures: PathBuf) -> Self {
        Self {
            api: Api::new(Arc::new(Gh::new(None)), world),
            pictures,
            options: RwLock::default(),
        }
    }

    fn options(&self) -> Options {
        self.options.read().expect("the lock is fine").clone()
    }

    fn look(&self, scan: &Scan, sink: &Sink<Batch>) -> Result<(), Problem> {
        let mut options = Options::read(scan)?;
        if scan.fresh {
            options.every = "0h".to_string();
        }
        if let Some(text) = &scan.search {
            return search::search(&self.api, &options, text, sink);
        }
        if !scan.changed.is_empty() {
            return lists::look_again(&self.api, &options, &scan.changed, sink);
        }
        // The previews and forms go on with the options that the user saved.
        if !scan.trial {
            self.options
                .write()
                .expect("the lock is fine")
                .clone_from(&options);
        }
        lists::list(&self.api, &options, sink)
    }
}

impl Plugin for Github {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "GitHub".to_string(),
            about: "Your repos, those of your organizations, and your stars".to_string(),
            icon: Some(Icon::Glyph("\u{f408}".to_string())),
            source: Some(Options::schema()),
            slow: true,
            settings: Some(json!({
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "program": {
                        "type": "string",
                        "description": "The path of the GitHub CLI, when it is not found by itself"
                    }
                }
            })),
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = match settings {
            Value::Null => Settings::default(),
            settings => serde_json::from_value(settings.clone())
                .map_err(|error| Problem::new("[plugins.github] is wrong").because(error))?,
        };
        let gh = Gh::new(settings.program.as_deref());
        self.api.use_wire(Arc::new(gh));
        Ok(())
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        sink.done(self.look(scan, &sink));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        pages::tabs(item)
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        let options = self.options();
        let result = pages::preview(&self.api, &options, &self.pictures, item, tab, &sink);
        sink.done(result);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        act::actions(item)
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        let me = lists::known_me(&self.api).map(|kept| kept.body);
        act::creators(me.as_ref(), near)
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        sink.done(act::run(&self.api, item, action, values, &sink));
    }

    fn suggest(
        &self,
        item: Option<&Item>,
        action: &str,
        field: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        let options = self.options();
        let result = act::suggest(&self.api, &options, item, action, field, values, &sink);
        sink.done(result);
    }

    fn outlook(&self, _item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        let me = lists::known_me(&self.api).map(|kept| kept.body);
        let options = self.options();
        let listed = |owner: &str, name: &str| {
            let id = repo::id(owner, name);
            let known = lists::known_repos(&self.api, &options);
            known.iter().any(|repo| repo.id() == id)
        };
        act::outlook(me.as_ref(), listed, action, values)
    }
}
