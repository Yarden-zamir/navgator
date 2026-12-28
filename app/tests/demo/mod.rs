//! The demo projects, and a plugin that can do something with them.

use navgator_core::{
    config::FILE,
    doc::{Block, Doc},
    host::Host,
    item::{Icon, Item, ItemId},
    plugin::Tab,
    plugin::{
        Action, Batch, Effect, Field, FieldKind, Info, InputKind, Look, Outcome, Outlook, Plugin,
        Scan, Sink, Step, Suggestion, Values,
    },
    problem::Problem,
    world::Place,
};
use navgator_demo::{Demo, Memory};
use std::sync::{
    atomic::{AtomicI64, AtomicUsize, Ordering},
    Arc, Mutex,
};

pub const CONFIG: &str = r#"# The config of the UI checks
[[sources]]
plugin = "demo"

[[sources]]
plugin = "hands"
name = "later"

[keys]
"cmd+j" = "test"
"#;

/// What the checks look at and steer.
#[derive(Clone, Default)]
pub struct Handle {
    /// Actions that ran, with their item and values.
    pub ran: Arc<Mutex<Vec<String>>>,
    /// Runs that wait for the check to end them.
    pub waiting: Arc<Mutex<Vec<Sink<Step>>>>,
    /// What the source fails with, if it does.
    pub trouble: Arc<Mutex<Option<Problem>>>,
    /// The texts of live searches.
    pub searches: Arc<Mutex<Vec<String>>>,
    /// Live searches for "whelk", which wait for the check to end them.
    pub looking: Arc<Mutex<Vec<Sink<Batch>>>>,
    /// Full looks at the source.
    pub scans: Arc<AtomicUsize>,
    /// Items whose log was asked for.
    pub previews: Arc<Mutex<Vec<String>>>,
    /// Seconds since the start of the demo.
    pub clock: Arc<AtomicI64>,
    /// The scripts in the files of each project, and those that a look at them
    /// brought.
    pub scripts: Arc<Mutex<Vec<&'static str>>>,
    pub read: Arc<Mutex<Vec<&'static str>>>,
}

struct Hands(Handle);

/// Brings as many repos as `NAVGATOR_MANY` says, to measure.
struct Many(usize);

impl Plugin for Many {
    fn info(&self) -> Info {
        Info {
            id: "many".to_string(),
            ..Info::default()
        }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let words = ["tide", "reef", "lamp", "kelp", "dune", "gull", "mast"];
        let items = (0..self.0).map(|at| {
            let name = format!("{}-{}-{at}", words[at % 7], words[at / 7 % 7]);
            let mut item = Item::new(ItemId::new(format!("many:{at}")), "repo", name);
            item.path = Some(format!("/many/{at}"));
            item.tags = vec![words[at % 5].to_string()];
            item.changed = Some(navgator_demo::NOW - at as i64 * 977);
            item
        });
        sink.put(Batch::Put(items.collect()));
        sink.done(Ok(()));
    }
}

fn form(id: &str, label: &str) -> Action {
    Action {
        rank: 60,
        fields: vec![
            Field {
                id: "branch".to_string(),
                label: "Branch".to_string(),
                kind: FieldKind::Pick,
                hint: "Such as feat/tides".to_string(),
                required: true,
                takes: vec![InputKind::Branch, InputKind::Pull],
                ..Field::default()
            },
            Field {
                id: "from".to_string(),
                label: "Start from".to_string(),
                kind: FieldKind::Choice(
                    ["new", "remote"]
                        .map(|value| Suggestion {
                            value: value.to_string(),
                            ..Suggestion::default()
                        })
                        .to_vec(),
                ),
                ..Field::default()
            },
            Field {
                id: "remote".to_string(),
                label: "Remote".to_string(),
                value: "origin".to_string(),
                only: Some(("from".to_string(), "remote".to_string())),
                ..Field::default()
            },
        ],
        ..Action::new(id, label, "\u{e725}")
    }
}

impl Plugin for Hands {
    fn info(&self) -> Info {
        Info {
            id: "hands".to_string(),
            name: "Hands".to_string(),
            about: "Does things with the demo projects".to_string(),
            source: Some(serde_json::json!({
                "required": ["path"],
                "properties": {
                    "path": { "type": "string", "title": "Folder", "description": "Such as ~/code" },
                    "depth": { "type": "integer", "description": "How deep to look" }
                }
            })),
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_none() {
            self.0.scans.fetch_add(1, Ordering::SeqCst);
        }
        if let Some(text) = &scan.search {
            if text.starts_with("wha") && !text.contains("whale") {
                let item = |n| {
                    let id = ItemId::new(format!("far:whal-{n}"));
                    let mut item = Item::new(id, "repo", format!("whal-{n}"));
                    item.flags.insert("remote".to_string());
                    item
                };
                sink.put(Batch::Put((0..12).map(item).collect()));
            }
            self.0.searches.lock().unwrap().push(text.clone());
            if text == "whelk" {
                return self.0.looking.lock().unwrap().push(sink);
            }
            if text.contains("whale") {
                let mut item = Item::new(ItemId::new("far:whale-song"), "repo", "whale-song");
                item.prefix = Some("ocean/".to_string());
                item.flags.insert("remote".to_string());
                sink.put(Batch::Put(vec![item]));
            }
        }
        let trouble = self.0.trouble.lock().unwrap().clone();
        sink.done(trouble.map_or(Ok(()), Err));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        // One kind is enough to count, and the others keep their pictures.
        let tab = Tab {
            id: "log".to_string(),
            title: "Log".to_string(),
            rank: -10,
            ..Tab::default()
        };
        (item.kind == "worktree")
            .then_some(tab)
            .into_iter()
            .collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        self.0.previews.lock().unwrap().push(item.name.clone());
        sink.put(Doc::of([Block::Note {
            text: "Nothing happened".to_string(),
        }]));
        sink.done(Ok(()));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.path.is_none() || item.kind == "group" {
            return Vec::new();
        }
        let action = |id: &str, label: &str, icon: &str, rank| Action {
            rank,
            ..Action::new(id, label, icon)
        };
        let mut actions = vec![
            action("code", "Open in the editor", "\u{f044}", 90),
            action("terminal", "Open a terminal", "\u{f120}", 80),
            action("test", "Run the tests", "\u{f0c3}", 70),
            action("fail", "Open a broken tool", "\u{f0ad}", 60),
            Action {
                rank: 50,
                stay: true,
                ..form("worktree", "New worktree")
            },
            action("slow", "Fetch", "\u{f019}", 40),
        ];
        let read = self.0.read.lock().unwrap();
        actions.extend(read.iter().map(|name| {
            let rank = if name.contains("first") { 95 } else { 85 };
            action(name, name, "\u{f04b}", rank)
        }));
        if item.kind == "worktree" {
            actions.push(Action {
                rank: 10,
                confirm: Some(format!(
                    "Remove the worktree {}? Its folder goes.",
                    item.name
                )),
                ..Action::new("remove", "Remove the worktree", "\u{f1f8}")
            });
        }
        actions
    }

    fn look(&self, _: &Item) -> Option<Look> {
        let (scripts, read) = (Arc::clone(&self.0.scripts), Arc::clone(&self.0.read));
        Some(Box::new(move || {
            let scripts = scripts.lock().unwrap().clone();
            std::mem::replace(&mut *read.lock().unwrap(), scripts.clone()) != scripts
        }))
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        let mut all = vec![
            Action {
                rank: 45,
                fields: vec![Field {
                    id: "url".to_string(),
                    label: "Repo".to_string(),
                    kind: FieldKind::Text,
                    hint: "owner/name or GitHub URL".to_string(),
                    required: true,
                    takes: vec![InputKind::Repo, InputKind::Url],
                    ..Field::default()
                }],
                ..Action::new("clone", "Clone a repo", "\u{f019}")
            },
            Action {
                rank: 30,
                fields: vec![Field {
                    id: "name".to_string(),
                    label: "Name".to_string(),
                    kind: FieldKind::Text,
                    hint: "Folder name".to_string(),
                    required: true,
                    takes: vec![InputKind::Name],
                    ..Field::default()
                }],
                ..Action::new("scratch", "Scratch folder", "\u{f07b}")
            },
        ];
        if near.is_some() {
            all.insert(0, form("worktree", "Worktree"));
        }
        all
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        let name = item.map_or("-", |item| &item.name);
        let given = values.iter().map(|(key, value)| format!(" {key}={value}"));
        let line = format!("{action} {name}{}", given.collect::<String>());
        self.0.ran.lock().unwrap().push(line);
        let folder = item.and_then(|item| item.path.clone());
        let finish = |outcome: Outcome| {
            sink.put(Step::Finished(outcome));
            sink.done(Ok(()));
        };
        match action {
            "code" => finish(Outcome {
                then: Some(Effect::Launch {
                    program: "code".to_string(),
                    args: folder.into_iter().collect(),
                    folder: None,
                }),
                ..Outcome::default()
            }),
            "terminal" => finish(Outcome {
                then: Some(Effect::Terminal {
                    program: None,
                    args: Vec::new(),
                    folder,
                }),
                ..Outcome::default()
            }),
            "slow" => {
                sink.put(Step::Say("Asking the remote".to_string()));
                self.0.waiting.lock().unwrap().push(sink);
            }
            "fail" => sink.done(Err(Problem::new("The tool is not installed")
                .because("sh: anchor: command not found")
                .fix(Action {
                    plugin: "hands".to_string(),
                    ..Action::new("install", "Install it", "\u{f019}")
                })
                .try_again())),
            "test" if name == "kettle" => finish(Outcome {
                then: Some(Effect::Action(Box::new(Action {
                    plugin: "hands".to_string(),
                    values: Values::from([("branch".to_string(), "feat/steam".to_string())]),
                    ..Action::new("worktree", "New worktree", "")
                }))),
                ..Outcome::default()
            }),
            "worktree" if values.get("branch").is_some_and(|branch| branch == "taken") => {
                sink.done(Err(Problem::new("The branch taken is in use")));
            }
            "scratch" => {
                let name = values.get("name").cloned().unwrap_or_default();
                if name == "taken" {
                    return sink.done(Err(Problem::new("The folder taken is there")));
                }
                let path = format!("/scratch/{name}");
                finish(Outcome {
                    select: Some(ItemId::path(&path)),
                    then: Some(Effect::Launch {
                        program: "code".to_string(),
                        args: vec![path],
                        folder: None,
                    }),
                    ..Outcome::default()
                });
            }
            // One hands over to another one, as GitHub does to git.
            "clone" => finish(Outcome {
                then: Some(Effect::Action(Box::new(Action {
                    plugin: "hands".to_string(),
                    values: Values::from([("name".to_string(), "copy".to_string())]),
                    ..Action::new("scratch", "Scratch folder", "")
                }))),
                ..Outcome::default()
            }),
            "worktree" => finish(Outcome {
                say: "The worktree is ready".to_string(),
                select: Some(navgator_demo::id("acorn/lantern/dark-paper")),
                ..Outcome::default()
            }),
            _ => finish(Outcome {
                say: "Done".to_string(),
                ..Outcome::default()
            }),
        }
    }

    fn suggest(
        &self,
        _: Option<&Item>,
        _: &str,
        _: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        let text = values.get("branch").cloned().unwrap_or_default();
        let all = ["feat/tides", "feat/lamps", "fix/leak"];
        let fit = all
            .iter()
            .filter(|name| name.contains(&text) && **name != text);
        sink.put(
            fit.map(|name| Suggestion {
                value: (*name).to_string(),
                icon: Some(Icon::Glyph("\u{e725}".to_string())),
                ..Suggestion::default()
            })
            .collect(),
        );
        sink.done(Ok(()));
    }

    fn outlook(&self, item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        match action {
            "clone" => {
                let url = values.get("url").cloned().unwrap_or_default();
                let name = url.trim_end_matches('/').rsplit('/').next().unwrap_or("");
                return Outlook {
                    result: if name.is_empty() {
                        String::new()
                    } else {
                        format!("/code/{name}")
                    },
                    wrong: Vec::new(),
                };
            }
            "scratch" => {
                let name = values.get("name").cloned().unwrap_or_default();
                return Outlook {
                    result: if name.is_empty() {
                        String::new()
                    } else {
                        format!("/scratch/{name}")
                    },
                    wrong: Vec::new(),
                };
            }
            _ => {}
        }
        let branch = values.get("branch").cloned().unwrap_or_default();
        let path = item.and_then(|item| item.path.clone()).unwrap_or_default();
        let wrong = branch.contains(' ');
        Outlook {
            result: format!("{path}/{}", branch.rsplit('/').next().unwrap_or("")),
            wrong: wrong
                .then(|| ("branch".to_string(), "A branch has no spaces".to_string()))
                .into_iter()
                .collect(),
        }
    }
}

pub fn many(count: usize) -> Arc<Host> {
    let config = "[[sources]]\nplugin = \"many\"\n";
    let world = Memory::new(|job| job()).with(Place::Config, FILE, config);
    Host::start(Arc::new(world), vec![Arc::new(Many(count))])
}

pub fn host(config: &str) -> (Arc<Host>, Handle) {
    let handle = Handle::default();
    let clock = Arc::clone(&handle.clock);
    let world = Memory::new(|job| job())
        .clock(move || navgator_demo::NOW + clock.load(Ordering::SeqCst))
        .with(Place::Config, FILE, config);
    let plugins: Vec<Arc<dyn Plugin>> =
        vec![Arc::new(Demo::default()), Arc::new(Hands(handle.clone()))];
    (Host::start(Arc::new(world), plugins), handle)
}
