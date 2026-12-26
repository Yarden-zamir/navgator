//! Installed programs are trusted like the user's own scripts.
mod process;

use crate::world::Mac;
use navgator_core::{doc::Doc, item::Item, plugin::*, problem::Problem, world::Place};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    id: String,
    name: String,
    run: Vec<String>,
    powers: HashSet<Power>,
    protocol: u32,
    #[serde(default = "timeout")]
    timeout_ms: u64,
}
fn timeout() -> u64 {
    10000
}

#[derive(Deserialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Power {
    Source,
    Preview,
    Action,
    Create,
}

pub struct External {
    dir: PathBuf,
    manifest: Manifest,
    info: Info,
    settings: RwLock<Value>,
    cache: Mutex<HashMap<(String, &'static str), Answer>>,
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl External {
    pub fn load(dir: &Path) -> Result<Self, Problem> {
        let path = dir.join("plugin.toml");
        let bad =
            |cause: String| Problem::new(format!("Cannot load {}", path.display())).because(cause);
        let text = fs::read_to_string(&path).map_err(|e| bad(e.to_string()))?;
        let manifest: Manifest = toml::from_str(&text).map_err(|e| bad(e.to_string()))?;
        if manifest.protocol != PROTOCOL {
            return Err(bad(format!(
                "{} needs protocol {}, supported: {PROTOCOL}",
                manifest.name, manifest.protocol
            )));
        }
        if !valid_id(&manifest.id)
            || manifest.name.trim().is_empty()
            || manifest.run.first().is_none_or(|s| s.is_empty())
            || manifest.timeout_ms == 0
        {
            return Err(bad(
                "provide an id, name, command and positive timeout_ms".into()
            ));
        }
        let mut plugin = Self {
            dir: dir.canonicalize().map_err(|e| bad(e.to_string()))?,
            manifest,
            info: Info::default(),
            settings: RwLock::default(),
            cache: Mutex::default(),
        };
        let info = plugin.one(Ask::Info)?;
        let Answer::Info(info) = info else {
            return Err(plugin.unexpected());
        };
        if info.id != plugin.manifest.id || info.name.trim().is_empty() {
            return Err(bad("info must name the plugin and match its id".into()));
        }
        plugin.info = info;
        Ok(plugin)
    }

    fn unexpected(&self) -> Problem {
        Problem::new(format!(
            "{} returned an unexpected answer",
            self.manifest.name
        ))
    }
    fn one(&self, ask: Ask) -> Result<Answer, Problem> {
        let mut answers = self.call(ask, &Cancel::default())?;
        if answers.len() != 1 {
            return Err(self.unexpected());
        }
        Ok(answers.pop().unwrap())
    }
    fn has(&self, p: Power) -> bool {
        self.manifest.powers.contains(&p)
    }
    fn menu<T: Default>(
        &self,
        kind: &str,
        key: &'static str,
        ask: Ask,
        get: impl Fn(Answer) -> Option<T>,
    ) -> T {
        let mut cache = self.cache.lock().unwrap();
        let slot = (kind.to_owned(), key);
        if let Some(answer) = cache.get(&slot) {
            return get(answer.clone()).unwrap_or_default();
        }
        match self.one(ask).and_then(|answer| {
            let value = get(answer.clone()).ok_or_else(|| self.unexpected())?;
            cache.insert(slot, answer);
            Ok(value)
        }) {
            Ok(value) => value,
            Err(e) => {
                eprintln!("{e}");
                T::default()
            }
        }
    }
    fn send<T: 'static>(&self, ask: Ask, sink: Sink<T>, decode: fn(Answer) -> Option<T>) {
        // Only provisional documents and progress are safe before success.
        let preview = matches!(ask, Ask::Preview { .. });
        let run = matches!(ask, Ask::Run { .. });
        let live = sink.clone();
        let result = self
            .exchange(ask, &sink.cancel, move |answer| {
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
        self.info.clone()
    }
    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let mut cache = self.cache.lock().unwrap();
        let mut current = self.settings.write().unwrap();
        if *current != *settings {
            cache.clear();
            *current = settings.clone()
        }
        Ok(())
    }
    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if !self.has(Power::Source) {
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
        if !self.has(Power::Preview) {
            return vec![];
        }
        self.menu(&item.kind, "tabs", Ask::Tabs { item: item.clone() }, |a| {
            if let Answer::Tabs(t) = a {
                Some(t)
            } else {
                None
            }
        })
    }
    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        if !self.has(Power::Preview) {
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
        if !self.has(Power::Action) {
            return vec![];
        }
        self.menu(
            &item.kind,
            "actions",
            Ask::Actions { item: item.clone() },
            actions,
        )
    }
    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        if !self.has(Power::Create) {
            return vec![];
        }
        self.menu(
            near.map_or("", |i| &i.kind),
            "creators",
            Ask::Creators {
                near: near.cloned(),
            },
            actions,
        )
    }
    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        if !self.has(Power::Action) && !self.has(Power::Create) {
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
        match self.one(Ask::Outlook {
            item: item.cloned(),
            action: action.into(),
            values: values.clone(),
        }) {
            Ok(Answer::Outlook(o)) => o,
            result => Outlook {
                wrong: vec![(
                    String::new(),
                    result
                        .err()
                        .unwrap_or_else(|| self.unexpected())
                        .to_string(),
                )],
                ..Outlook::default()
            },
        }
    }
}
fn actions(a: Answer) -> Option<Vec<Action>> {
    if let Answer::Actions(v) = a {
        Some(v)
    } else {
        None
    }
}

// Keep a configured source's real failure visible in the catalog, even
// when the program could not answer the discovery request.
struct Unavailable {
    info: Info,
    problem: Problem,
}

impl Plugin for Unavailable {
    fn info(&self) -> Info {
        self.info.clone()
    }
    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        sink.done(Err(self.problem.clone()))
    }
}

fn discover(dir: &Path) -> Result<Arc<dyn Plugin>, Problem> {
    match External::load(dir) {
        Ok(plugin) => Ok(Arc::new(plugin)),
        Err(problem) => {
            let Some(manifest) = fs::read_to_string(dir.join("plugin.toml"))
                .ok()
                .and_then(|s| toml::from_str::<Manifest>(&s).ok())
                .filter(|m| valid_id(&m.id))
            else {
                return Err(problem);
            };
            eprintln!("{problem}");
            let info = Info {
                id: manifest.id,
                name: manifest.name,
                about: problem.to_string(),
                ..Info::default()
            };
            Ok(Arc::new(Unavailable { info, problem }))
        }
    }
}

pub fn find(world: &Mac) -> Vec<Arc<dyn Plugin>> {
    let root = world.folder(Place::Config).join("plugins");
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return vec![],
        Err(e) => {
            eprintln!("{}: {e}", root.display());
            return vec![];
        }
    };
    let mut dirs = Vec::new();
    for entry in entries {
        match entry {
            Ok(e) if e.path().is_dir() => dirs.push(e.path()),
            Ok(_) => (),
            Err(e) => eprintln!("{}: {e}", root.display()),
        }
    }
    dirs.sort();
    let mut ids = HashSet::new();
    let mut plugins = Vec::new();
    for dir in dirs {
        match discover(&dir) {
            Ok(plugin) if ids.insert(plugin.info().id) => plugins.push(plugin),
            Ok(plugin) => eprintln!("Duplicate plugin id {}", plugin.info().id),
            Err(e) => eprintln!("{e}"),
        }
    }
    plugins
}

#[cfg(test)]
mod tests;
