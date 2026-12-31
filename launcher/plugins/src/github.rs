//! Repos of GitHub, cloned or not. Everything goes through the GitHub CLI,
//! which knows the login of the user.

mod act;
mod api;
mod lists;
mod new_repo;
mod pages;
mod pulls;
mod readme;
mod repo;
mod said;
mod search;
#[cfg(test)]
mod tape;
mod twin;
mod wire;

use api::{Api, Fault};
use lists::Options;
use navgator_core::{
    doc::Doc,
    item::{Icon, Item},
    plugin::{Action, Batch, Info, Outlook, Plugin, Scan, Sink, Step, Suggestion, Tab, Values},
    problem::Problem,
    sync::Shared,
    world::World,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, RwLock},
};
use wire::Gh;

const ID: &str = "github";

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// The path of the GitHub CLI (gh), when it is not found by itself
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
        Self { api: Api::new(Arc::new(Gh::new(None)), world), pictures, options: RwLock::default() }
    }

    fn look(&self, scan: &Scan, sink: &Sink<Batch>) -> Result<(), Fault> {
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
            self.options.changed().clone_from(&options);
        }
        lists::list(&self.api, &options, sink)
    }
}

impl Plugin for Github {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "GitHub".to_string(),
            about: "Your repos, those of your organizations, and your stars (gh api, GraphQL and REST, with the sign-in of the GitHub CLI)".to_string(),
            icon: Icon::glyph("\u{f408}"),
            source: Some(Options::schema()),
            slow: true,
            kinds: navgator_product::kinds().into_iter().chain(pulls::kinds()).collect(),
            names: vec!["branch".to_string()],
            settings: Some(json!(schemars::schema_for!(Settings))),
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = serde_json::from_value::<Option<Settings>>(settings.clone())
            .map_err(|error| Problem::new("[plugins.github] is wrong").because(error))?;
        let program = settings.unwrap_or_default().program;
        self.api.use_wire(Arc::new(Gh::new(program.as_deref())));
        Ok(())
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        sink.done(self.look(scan, &sink).or_else(Fault::end));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        pages::tabs(item)
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        let options = self.options.seen().clone();
        let result = pages::preview(&self.api, &options, &self.pictures, item, tab, &sink);
        sink.done(result.or_else(Fault::end));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        act::actions(item)
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        vec![new_repo::form(lists::known_me(&self.api).as_ref(), near)]
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        let result = act::run(&self.api, item, action, values, &sink);
        let result = result.map(|outcome| sink.put(Step::Finished(outcome)));
        sink.done(result.or_else(Fault::end));
    }

    fn suggest(
        &self,
        item: Option<&Item>,
        action: &str,
        field: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        let options = self.options.seen().clone();
        let result = act::suggest(&self.api, &options, item, action, field, values, &sink);
        sink.done(result.or_else(Fault::end));
    }

    fn outlook(&self, _item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        if action != new_repo::ID {
            return Outlook::default();
        }
        let me = lists::known_me(&self.api);
        let options = self.options.seen().clone();
        let is_listed =
            |full: &str| lists::known_repos(&self.api, &options).contains_key(&repo::id(full));
        new_repo::outlook(me.as_ref(), is_listed, values)
    }
}
