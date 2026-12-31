//! How a made-up plugin is played: its sheet says what it offers, and its
//! [`Play`] does it.

use super::Later;
use crate::NOW;
use navgator_core::{
    doc::Doc,
    item::Item,
    plugin::{
        Action, Batch, Info, Out, Outcome, Outlook, Plugin, Reading, Scan, Sink, Step, Suggestion,
        Tab, Values,
    },
    problem::Problem,
    query::Query,
    user::fill,
};
use serde::Deserialize;
use std::collections::BTreeMap;

/// Between two lines that a running action says.
const BEAT: u32 = 420;

/// One plugin in `plugins.toml`.
#[derive(Deserialize)]
pub struct Sheet {
    #[serde(flatten)]
    info: Info,
    #[serde(default)]
    previews: Vec<Entry<Tab>>,
    #[serde(default)]
    actions: Vec<Entry<Action>>,
    #[serde(default)]
    create: Vec<Entry<Action>>,
    /// By the id of the action.
    #[serde(default)]
    says: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct Entry<T> {
    #[serde(default)]
    when: String,
    #[serde(default)]
    wait: u32,
    #[serde(flatten)]
    what: T,
}

impl<T> Entry<T> {
    fn fits(&self, item: &Item) -> bool {
        let start = item.id.as_str().split(':').next().unwrap_or_default();
        // A new item can have no source yet.
        let item = Item { sources: vec![start.to_string()], ..item.clone() };
        Query::parse(&self.when).matches(&item, NOW)
    }
}

impl Sheet {
    pub fn action(&self, id: &str) -> Action {
        let entry = self.actions.iter().find(|entry| entry.what.id == id);
        entry.expect("the action is in the sheet").what.clone()
    }
}

/// The actions for an item, with its values in their texts.
fn actions(entries: &[Entry<Action>], item: &Item) -> Vec<Action> {
    let mut actions = entries
        .iter()
        .filter(|entry| entry.fits(item))
        .map(|entry| entry.what.clone())
        .collect::<Vec<_>>();
    for action in &mut actions {
        let fields = action.fields.iter_mut().map(|field| &mut field.value);
        for text in action.confirm.iter_mut().chain(action.values.values_mut()).chain(fields) {
            *text = fill(text, Some(item), &Values::new()).unwrap_or_default();
        }
    }
    actions
}

/// What an action does once it said all its lines.
pub type End = Box<dyn FnOnce() -> Outcome + Send>;

/// What a made-up plugin does. It answers at once; [`Player`] takes the time.
pub trait Play: Send + Sync + 'static {
    /// After so many milliseconds, these.
    fn scan(&self, _: &Scan) -> Result<(u32, Vec<Batch>), Problem> {
        Ok((0, Vec::new()))
    }

    /// The same for a live search.
    fn search(&self, _: &str) -> (u32, Vec<Item>) {
        (0, Vec::new())
    }

    /// The last word on a tab and on an action of the sheet.
    fn tab(&self, _: &Item, tab: Tab) -> Option<Tab> {
        Some(tab)
    }

    fn offers(&self, _: &Item, _: &Action) -> bool {
        true
    }

    fn preview(&self, _: &Item, _: &str) -> Doc {
        Doc::default()
    }

    fn run(&self, _: Option<&Item>, _: &str, _: &Values) -> Result<End, Problem> {
        Err(Problem::new("This action does not fit the item"))
    }

    fn suggest(&self, _: Option<&Item>, _: &str, _: &Values) -> Vec<Suggestion> {
        Vec::new()
    }

    fn outlook(&self, _: Option<&Item>, _: &str, _: &Values) -> Outlook {
        Outlook::default()
    }
}

pub struct Player {
    pub sheet: Sheet,
    pub play: Box<dyn Play>,
    pub later: Later,
}

impl Player {
    fn after(&self, wait: u32, job: impl FnOnce() + Send + 'static) {
        match wait {
            0 => job(),
            _ => (self.later)(wait, Box::new(job)),
        }
    }
}

impl Plugin for Player {
    fn info(&self) -> Info {
        let info = self.sheet.info.clone();
        // The same words as those of the real one.
        match info.id.as_str() {
            "folders" => Info {
                kinds: navgator_product::kinds(),
                names: vec!["branch".to_string()],
                on_request: vec!["is:dirty".to_string()],
                ..info
            },
            _ => info,
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        match self.play.scan(scan) {
            Err(problem) => sink.done(Err(problem)),
            Ok((wait, batches)) => self.after(wait, move || {
                batches.into_iter().for_each(|batch| sink.put(batch));
                sink.done(Ok(()));
            }),
        }
    }

    fn search(&self, _: &Scan, text: &str, sink: Sink<Batch>) {
        let (wait, found) = self.play.search(text);
        self.after(wait, move || sink.end(Ok(Batch::Put(found))));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let fit = self.sheet.previews.iter().filter(|entry| entry.fits(item));
        fit.filter_map(|entry| self.play.tab(item, entry.what.clone())).collect()
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        let doc = self.play.preview(item, tab);
        let entry = self.sheet.previews.iter().find(|entry| entry.what.id == tab);
        self.after(entry.map_or(0, |entry| entry.wait), move || sink.end(Ok(doc)));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let mut actions = actions(&self.sheet.actions, item);
        actions.retain(|action| self.play.offers(item, action));
        actions
    }

    fn reads(&self, text: &str) -> Option<Reading> {
        (self.sheet.info.id == navgator_product::git::PLUGIN).then(|| navgator_product::reads(text))
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        actions(&self.sheet.create, near.unwrap_or(&Item::default()))
    }

    /// Say one line after the other, then finish. A cancel ends it.
    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        let end = match self.play.run(item, action, values) {
            Ok(end) => end,
            Err(problem) => return sink.done(Err(problem)),
        };
        let mut wait = 0;
        for text in self.sheet.says.get(action).into_iter().flatten() {
            let (out, text) = (Out::clone(&sink), text.clone());
            self.after(wait, move || out.put(Step::Say(text)));
            wait += BEAT;
        }
        self.after(wait, move || match sink.cancel.is_cancelled() {
            true => sink.done(Ok(())),
            false => sink.finish(Ok(end())),
        });
    }

    fn suggest(
        &self,
        item: Option<&Item>,
        _: &str,
        field: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        sink.end(Ok(self.play.suggest(item, field, values)));
    }

    fn outlook(&self, item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        self.play.outlook(item, action, values)
    }
}

/// What the user typed into a field.
pub fn typed<'a>(values: &'a Values, key: &str) -> &'a str {
    values.get(key).map_or("", |value| value.trim())
}
