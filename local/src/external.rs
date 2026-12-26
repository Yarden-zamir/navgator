//! Installed programs are trusted like the user's own scripts.
mod discovery;
mod manifest;
mod new;
mod process;
pub(crate) use discovery::discover;
pub use discovery::{find, FOLDER};
pub use manifest::valid_id;
use manifest::Manifest;
use navgator_core::{
    doc::{Block, Doc, Link},
    item::Item,
    plugin::*,
    problem::Problem,
};
pub use new::create;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::RwLock,
};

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
        let text = fs::read_to_string(&path).map_err(|e| bad(e.to_string()))?;
        let manifest = Manifest::parse(&text).map_err(bad)?;
        Ok(Self {
            dir: dir.canonicalize().map_err(|e| bad(e.to_string()))?,
            manifest,
            settings: RwLock::default(),
        })
    }
    fn unexpected(&self) -> Problem {
        Problem::new(format!(
            "{} returned an unexpected answer",
            self.manifest.name
        ))
    }
    fn send<T: 'static>(&self, ask: Ask, sink: Sink<T>, decode: fn(Answer) -> Option<T>) {
        // Only provisional documents and progress are safe before success.
        let preview = matches!(ask, Ask::Preview { .. });
        let run = matches!(ask, Ask::Run { .. });
        let live = sink.clone();
        let owner = self.manifest.id.clone();
        let result = self
            .exchange(ask, &sink.cancel, move |mut answer| {
                if let Answer::Doc(doc) = &mut answer {
                    own_actions(doc, &owner);
                }
                if (preview && matches!(answer, Answer::Doc(_)))
                    || (run && matches!(answer, Answer::Say(_)))
                {
                    live.put(decode(answer).expect("matching request and answer"));
                    None
                } else {
                    Some(answer)
                }
            })
            .and_then(|answers| {
                let values = answers
                    .into_iter()
                    .map(decode)
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| self.unexpected())?;
                for value in values {
                    sink.put(value)
                }
                Ok(())
            });
        sink.done(result);
    }
}

impl Plugin for External {
    fn info(&self) -> Info {
        Info {
            folder: Some(self.dir.to_string_lossy().into_owned()),
            ..self.manifest.info()
        }
    }
    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = settings.clone();
        Ok(())
    }
    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if self.manifest.source.is_none() {
            return sink.done(Err(self.unexpected()));
        }
        self.send(
            Ask::Scan { scan: scan.clone() },
            sink,
            |answer| match answer {
                Answer::Put(items) => Some(Batch::Put(items)),
                Answer::Gone(ids) => Some(Batch::Gone(ids)),
                Answer::Complete => Some(Batch::Complete),
                _ => None,
            },
        )
    }
    fn tabs(&self, item: &Item) -> Vec<Tab> {
        self.manifest
            .previews
            .iter()
            .filter(|e| e.matches(Some(item)))
            .map(|e| e.value.clone())
            .collect()
    }
    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        if !self
            .manifest
            .previews
            .iter()
            .any(|e| e.value.id == tab && e.matches(Some(item)))
        {
            return sink.done(Err(self.unexpected()));
        }
        self.send(
            Ask::Preview {
                item: item.clone(),
                tab: tab.into(),
            },
            sink,
            |a| {
                if let Answer::Doc(d) = a {
                    Some(d)
                } else {
                    None
                }
            },
        )
    }
    fn actions(&self, item: &Item) -> Vec<Action> {
        self.manifest
            .actions
            .iter()
            .filter(|e| e.matches(Some(item)))
            .map(|e| e.value.clone())
            .collect()
    }
    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        self.manifest
            .create
            .iter()
            .filter(|c| c.entry.matches(near))
            .map(|c| c.entry.value.clone())
            .collect()
    }
    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        if self.manifest.actions.is_empty()
            && self.manifest.create.is_empty()
            && self.manifest.previews.is_empty()
        {
            return sink.done(Err(self.unexpected()));
        }
        self.send(
            Ask::Run {
                item: item.cloned(),
                action: action.into(),
                values: values.clone(),
            },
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
            |a| {
                if let Answer::Suggestions(v) = a {
                    Some(v)
                } else {
                    None
                }
            },
        )
    }
    fn outlook(&self, item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        self.manifest.outlook(item, action, values)
    }
}

#[cfg(test)]
mod tests;
