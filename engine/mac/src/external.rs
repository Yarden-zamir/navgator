//! Installed programs are trusted like the user's own scripts.
mod discovery;
mod manifest;
mod process;
use crate::paths;
pub use discovery::discover;
pub use discovery::find;
use manifest::{fitting, Manifest};
use navgator_core::{
    doc::{Block, Doc, Link},
    item::Item,
    plugin::*,
    problem::Problem,
    sync::Shared,
};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::RwLock,
};

/// Of a manifest.
const LARGEST: u64 = 1 << 20;

pub struct External {
    dir: PathBuf,
    manifest: Manifest,
    settings: RwLock<Value>,
}

fn own_actions(doc: &mut Doc, owner: &str) {
    for block in &mut doc.blocks {
        let Block::Rows { rows, .. } = block else {
            continue;
        };
        for row in rows {
            if let Some(Link::Action(action)) = &mut row.to {
                action.plugin = owner.to_owned();
            }
        }
    }
}

impl External {
    pub fn load(dir: &Path) -> Result<Self, Problem> {
        let path = dir.join("plugin.toml");
        let bad =
            |cause: String| Problem::new(format!("Cannot load {}", path.display())).because(cause);
        let text = paths::text(&path, LARGEST).map_err(|e| bad(e.to_string()))?;
        let manifest = Manifest::parse(&text).map_err(bad)?;
        Ok(Self {
            dir: dir.canonicalize().map_err(|e| bad(e.to_string()))?,
            manifest,
            settings: RwLock::default(),
        })
    }
    fn unexpected(&self) -> Problem {
        Problem::new(format!("{} returned an unexpected answer", self.manifest.name))
    }
    fn send<T: 'static>(&self, ask: Ask, sink: Sink<T>, decode: fn(Answer) -> Option<T>) {
        let result = self.exchange(ask, &sink.cancel, |mut answer| {
            if let Answer::Doc(doc) = &mut answer {
                own_actions(doc, &self.manifest.id);
            }
            // Only provisional documents and progress are safe before success.
            if matches!(answer, Answer::Doc(_) | Answer::Say(_)) {
                if let Some(value) = decode(answer.clone()) {
                    sink.put(value);
                    return None;
                }
            }
            Some(answer)
        });
        let values = result.and_then(|answers| {
            let values = answers.into_iter().map(decode).collect::<Option<Vec<_>>>();
            values.ok_or_else(|| self.unexpected())
        });
        sink.end_with(|out| {
            values.map(|values| values.into_iter().for_each(|value| out.put(value)))
        });
    }

    fn look(&self, scan: &Scan, text: Option<&str>, sink: Sink<Batch>) {
        if self.manifest.source.is_none() {
            return sink.done(Err(self.unexpected()));
        }
        let scan = Question { scan: scan.clone(), search: text.map(str::to_string) };
        self.send(Ask::Scan { scan }, sink, |answer| match answer {
            Answer::Put(items) => Some(Batch::Put(items)),
            Answer::Gone(ids) => Some(Batch::Gone(ids)),
            Answer::Unsure(ids) => Some(Batch::Unsure(ids)),
            Answer::Complete => Some(Batch::Complete),
            _ => None,
        })
    }
}

impl Plugin for External {
    fn info(&self) -> Info {
        Info { folder: Some(self.dir.to_string_lossy().into_owned()), ..self.manifest.info() }
    }
    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        *self.settings.changed() = settings.clone();
        Ok(())
    }
    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        self.look(scan, None, sink);
    }
    fn search(&self, scan: &Scan, text: &str, sink: Sink<Batch>) {
        self.look(scan, Some(text), sink);
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        fitting(&self.manifest.previews, Some(item))
    }
    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        if !self.tabs(item).iter().any(|have| have.id == tab) {
            return sink.done(Err(self.unexpected()));
        }
        self.send(Ask::Preview { item: item.clone(), tab: tab.into() }, sink, |answer| match answer
        {
            Answer::Doc(doc) => Some(doc),
            _ => None,
        })
    }
    fn actions(&self, item: &Item) -> Vec<Action> {
        fitting(&self.manifest.actions, Some(item))
    }
    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        fitting(&self.manifest.create, near)
    }
    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        let Manifest { actions, create, previews, .. } = &self.manifest;
        if actions.is_empty() && create.is_empty() && previews.is_empty() {
            return sink.done(Err(self.unexpected()));
        }
        self.send(
            Ask::Run { item: item.cloned(), action: action.into(), values: values.clone() },
            sink,
            |a| match a {
                Answer::Say(s) => Some(Step::Say(s)),
                Answer::Finished(o) => Some(Step::Finished(o)),
                _ => None,
            },
        )
    }
    fn suggest(
        &self,
        item: Option<&Item>,
        action: &str,
        field: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        self.send(
            Ask::Suggest {
                item: item.cloned(),
                action: action.into(),
                field: field.into(),
                values: values.clone(),
            },
            sink,
            |answer| match answer {
                Answer::Suggestions(suggestions) => Some(suggestions),
                _ => None,
            },
        )
    }
    fn outlook(&self, item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        self.manifest.outlook(item, action, values)
    }
}

#[cfg(test)]
mod tests;
