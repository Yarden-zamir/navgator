//! The demo projects, and a plugin that can do something with them.

use navgator_core::{
    config::FILE,
    doc::{Block, Doc, Tone},
    host::Host,
    item::{Item, ItemId, State},
    plugin::{
        values, Action, Batch, Effect, Field, FieldKind, Info, Kind, Look, Outcome, Outlook,
        Plugin, Reading, Scan, Sink, Step, Suggestion, Tab, Values,
    },
    problem::Problem,
    world::Place,
};
use navgator_demo::{Demo, Memory};
use navgator_product::takes;
use serde_json::json;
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
#[derive(Default)]
pub struct Hands {
    /// Actions that ran, with their item and values.
    pub ran: Mutex<Vec<String>>,
    /// Runs that wait for the check to end them.
    pub waiting: Mutex<Vec<Sink<Step>>>,
    /// What the source fails with, if it does.
    pub trouble: Mutex<Option<Problem>>,
    /// The texts of live searches.
    pub searches: Mutex<Vec<String>>,
    /// Live searches for "whelk", which wait for the check to end them.
    pub looking: Mutex<Vec<Sink<Batch>>>,
    /// Full looks at the source.
    pub scans: AtomicUsize,
    /// Items whose log was asked for.
    pub previews: Mutex<Vec<String>>,
    /// Seconds since the start of the demo.
    pub clock: AtomicI64,
    /// The scripts in the files of each project, and those that a look at them
    /// brought.
    pub scripts: Mutex<Vec<&'static str>>,
    read: Mutex<Vec<&'static str>>,
}

pub type Handle = Arc<Hands>;

struct Plugged(Handle);

/// The work around the repos: pull requests, an agent and an issue. It brings
/// them with a source of its own, which only some checks have.
struct Work;

pub fn pull(number: u32, name: &str, branch: &str) -> Item {
    Item {
        on: vec![
            format!("path:/code/acorn/lantern/{branch}").into(),
            "path:/code/acorn/lantern".into(),
        ],
        prefix: Some(format!("#{number} ")),
        part: true,
        state: Some(State { tone: Tone::Bad, text: "checks fail".to_string() }),
        ..Item::new(ItemId::new(format!("pull:{number}")), "pull", name)
    }
}

impl Plugin for Work {
    fn info(&self) -> Info {
        Info {
            id: "work".to_string(),
            name: "Work".to_string(),
            source: Some(json!({ "type": "object" })),
            kinds: vec![Kind::new("pull", "Pull request", "\u{f407}").titles()],
            ..Info::default()
        }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let on = |id: &str, kind: &str, name: &str| Item {
            on: vec!["path:/code/acorn/lantern/dark-paper".into()],
            ..Item::new(ItemId::new(id), kind, name)
        };
        let agent = Item { part: true, ..on("agent:1", "agent", "Fold the paper") };
        let old = Item { aside: true, ..on("agent:0", "agent", "Plan the paper") };
        sink.put(Batch::Put(vec![pull(4, "feat: paper that glows", "dark-paper"), agent, old]));
        sink.end(Ok(Batch::Complete));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let tab = Tab::new("pulls", "Pulls", "").rank(1000);
        (item.name == "lantern").then_some(tab).into_iter().collect()
    }

    fn preview(&self, _: &Item, _: &str, sink: Sink<Doc>) {
        // `named` finds the nearest place above a path, so this one is by itself.
        let mut away = pull(5, "A second wick", "wick");
        away.on[0] = "branch:wick".into();
        let all = [pull(4, "feat: paper that glows", "dark-paper"), away];
        sink.end(Ok(Doc::of([Block::items("Open", all)])));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let make =
            || Action::new("make", "New worktree for it", "").gives("makes a worktree first");
        (item.kind == "pull").then(make).into_iter().collect()
    }

    fn run(&self, _: Option<&Item>, _: &str, _: &Values, sink: Sink<Step>) {
        sink.finish(Ok(Outcome::default().select(ItemId::path("/code/acorn/lantern/wick"))));
    }
}

/// Brings as many repos as `NAVGATOR_MANY` says, to measure.
struct Many(usize);

impl Plugin for Many {
    fn info(&self) -> Info {
        Info { id: "many".to_string(), ..Info::default() }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let words = ["tide", "reef", "lamp", "kelp", "dune", "gull", "mast"];
        let items = (0..self.0).map(|at| {
            let name = format!("{}-{}-{at}", words[at % 7], words[at / 7 % 7]);
            let mut item = Item::new(ItemId::new(format!("many:{at}")), "repo", name);
            item.path = Some(format!("/many/{at}"));
            item.tags = vec![words[at % 5].to_string()];
            item.prefix = Some(format!("{}/", words[at % 6]));
            item.flags =
                ["local", if at % 3 == 0 { "mine" } else { "remote" }].map(String::from).into();
            let facts = [("lang", words[at % 7].to_string()), ("stars", at.to_string())];
            let files = "Cargo.toml\nREADME.md\nsrc\ntests\njustfile".to_string();
            let facts = facts.into_iter().chain([("files", files)]);
            item.facts = facts.map(|(key, value)| (key.to_string(), value)).collect();
            item.changed = Some(navgator_demo::NOW - at as i64 * 977);
            item
        });
        sink.end(Ok(Batch::Put(items.collect())));
    }
}

fn worktree(label: &str) -> Action {
    let from = FieldKind::Choice(["new", "remote"].map(Suggestion::new).to_vec());
    Action::new("worktree", label, "\u{e725}").rank(60).fields([
        Field::new("branch", "Branch", FieldKind::Pick)
            .hint("Such as feat/tides")
            .required()
            .takes([takes::BRANCH, takes::PULL]),
        Field::new("from", "Start from", from),
        Field::new("remote", "Remote", FieldKind::Text).value("origin").only("from", "remote"),
    ])
}

fn code(folder: Option<String>) -> Effect {
    let args = folder.into_iter().collect();
    Effect::Launch { program: "code".to_string(), args, folder: None }
}

/// An item that only a search brings.
fn far(name: String) -> Item {
    let mut item = Item::new(ItemId::new(format!("far:{name}")), "repo", name);
    item.flags.insert("remote".to_string());
    item
}

impl Plugin for Plugged {
    fn info(&self) -> Info {
        Info {
            id: "hands".to_string(),
            name: "Hands".to_string(),
            about: "Does things with the demo projects".to_string(),
            source: Some(json!({
                "required": ["path"],
                "properties": {
                    "path": { "type": "string", "title": "Folder", "description": "Such as ~/code" },
                    "depth": { "type": "integer", "description": "How deep to look" }
                }
            })),
            ..Info::default()
        }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        self.0.scans.fetch_add(1, Ordering::SeqCst);
        sink.done(self.0.trouble.lock().unwrap().clone().map_or(Ok(()), Err));
    }

    fn search(&self, _: &Scan, text: &str, sink: Sink<Batch>) {
        self.0.searches.lock().unwrap().push(text.to_string());
        if text == "whelk" {
            return self.0.looking.lock().unwrap().push(sink);
        }
        if text.contains("whale") {
            let song = far("whale-song".to_string());
            let prefix = Some("ocean/".to_string());
            sink.put(Batch::Put(vec![Item { prefix, ..song }]));
        } else if text.starts_with("wha") {
            sink.put(Batch::Put((0..12).map(|at| far(format!("whal-{at}"))).collect()));
        }
        sink.done(self.0.trouble.lock().unwrap().clone().map_or(Ok(()), Err));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        // One kind is enough to count, and the others keep their pictures.
        let tab = Tab { icon: None, ..Tab::new("log", "Log", "").rank(-10) };
        (item.kind == "worktree").then_some(tab).into_iter().collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        self.0.previews.lock().unwrap().push(item.name.clone());
        sink.end(Ok(Doc::of([Block::note("Nothing happened")])));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.path.is_none() || item.kind == "group" {
            return Vec::new();
        }
        let mut actions = vec![
            Action::new("code", "Open in the editor", "\u{f044}").rank(90).folder(),
            Action::new("terminal", "Open a terminal", "\u{f120}").rank(80),
            Action::new("test", "Run the tests", "\u{f0c3}").rank(70),
            Action::new("fail", "Open a broken tool", "\u{f0ad}").rank(60),
            worktree("New worktree").rank(50).stay(),
            Action::new("slow", "Fetch", "\u{f019}").rank(40),
        ];
        actions.extend(self.0.read.lock().unwrap().iter().map(|name| {
            let rank = if name.contains("first") { 95 } else { 85 };
            Action::new(name, name, "\u{f04b}").rank(rank)
        }));
        if item.kind == "worktree" {
            let question = format!("Remove the worktree {}? Its folder goes.", item.name);
            let remove = Action::new("remove", "Remove the worktree", "\u{f1f8}").rank(10);
            actions.push(remove.confirm(question).takes_away());
        }
        actions
    }

    fn look(&self, _: &Item) -> Option<Look> {
        let hands = Arc::clone(&self.0);
        Some(Box::new(move || {
            let scripts = hands.scripts.lock().unwrap().clone();
            std::mem::replace(&mut *hands.read.lock().unwrap(), scripts.clone()) != scripts
        }))
    }

    fn reads(&self, text: &str) -> Option<Reading> {
        Some(navgator_product::reads(text))
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        let url = Field::new("url", "Repo", FieldKind::Text).hint("owner/name or GitHub URL");
        let name = Field::new("name", "Name", FieldKind::Text).hint("Folder name");
        let clone = Action::new("clone", "Clone a repo", "\u{f019}").rank(45);
        let scratch = Action::new("scratch", "Scratch folder", "\u{f07b}").rank(30);
        let near = near.map(|_| worktree("Worktree"));
        near.into_iter()
            .chain([
                clone.fields([url.required().takes([takes::REPO, Reading::URL])]),
                scratch.fields([name.required().takes([Reading::NAME])]),
            ])
            .collect()
    }

    fn run(&self, item: Option<&Item>, action: &str, given: &Values, sink: Sink<Step>) {
        let name = item.map_or("-", |item| &item.name);
        let all = given.iter().map(|(key, value)| format!(" {key}={value}"));
        let line = format!("{action} {name}{}", all.collect::<String>());
        self.0.ran.lock().unwrap().push(line);
        let folder = item.and_then(|item| item.path.clone());
        let get = |key: &str| given.get(key).map(String::as_str).unwrap_or_default();
        // One hands over to another one, as GitHub does to git.
        let next = |id: &str, label: &str, key: &str, value: &str| {
            let action = Action::new(id, label, "").of("hands");
            let values = values([(key, value)]);
            Ok(Outcome::default().then(Effect::Action(Box::new(Action { values, ..action }))))
        };
        if action == "slow" || get("branch") == "later" {
            sink.put(Step::Say("Asking the remote".to_string()));
            return self.0.waiting.lock().unwrap().push(sink);
        }
        sink.finish(match action {
            "code" => Ok(Outcome::default().then(code(folder))),
            "terminal" => {
                let shell = Effect::Terminal { program: None, args: Vec::new(), folder };
                Ok(Outcome::default().then(shell))
            }
            "fail" => Err(Problem::new("The tool is not installed")
                .because("sh: anchor: command not found")
                .fix(Action::new("install", "Install it", "\u{f019}").of("hands"))
                .try_again()),
            "test" if name == "kettle" => next("worktree", "New worktree", "branch", "feat/steam"),
            "clone" => next("scratch", "Scratch folder", "name", "copy"),
            "worktree" if get("branch") == "taken" => {
                Err(Problem::new("The branch taken is in use"))
            }
            "worktree" => Ok(Outcome::say("The worktree is ready")
                .select(navgator_demo::id("acorn/lantern/dark-paper"))),
            "scratch" if get("name") == "taken" => Err(Problem::new("The folder taken is there")),
            "scratch" => {
                let path = format!("/scratch/{}", get("name"));
                Ok(Outcome::default().select(ItemId::path(&path)).then(code(Some(path))))
            }
            _ => Ok(Outcome::say("Done")),
        });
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
        let all = ["feat/tides", "feat/lamps", "fix/leak"].into_iter();
        let fit = all.filter(|name| name.contains(&text) && *name != text);
        sink.end(Ok(fit.map(|name| Suggestion::new(name).icon("\u{e725}")).collect()));
    }

    fn outlook(&self, item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        let get = |key: &str| values.get(key).cloned().unwrap_or_default();
        let last =
            |text: &str| text.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
        let (folder, name) = match action {
            "clone" => ("/code".to_string(), last(&get("url"))),
            "scratch" => ("/scratch".to_string(), get("name")),
            _ => {
                let path = item.and_then(|item| item.path.clone());
                (path.unwrap_or_default(), last(&get("branch")))
            }
        };
        let creates = matches!(action, "clone" | "scratch");
        let result = if creates && name.is_empty() { name } else { format!("{folder}/{name}") };
        let wrong = get("branch").contains(' ');
        let wrong = wrong.then(|| ("branch".to_string(), "A branch has no spaces".to_string()));
        Outlook { result, wrong: wrong.into_iter().collect() }
    }
}

pub fn many(count: usize) -> Arc<Host> {
    let config = "[[sources]]\nplugin = \"many\"\n";
    let world =
        Memory::new(|job| job()).of(&navgator_product::PRODUCT).with(Place::Config, FILE, config);
    Host::start(Arc::new(world), vec![Arc::new(Many(count))])
}

pub fn host(config: &str) -> (Arc<Host>, Handle) {
    let hands = Handle::default();
    let clock = Arc::clone(&hands);
    let world = Memory::new(|job| job())
        .of(&navgator_product::PRODUCT)
        .clock(move || navgator_demo::NOW + clock.clock.load(Ordering::SeqCst))
        .with(Place::Config, FILE, config);
    let plugins: Vec<Arc<dyn Plugin>> =
        vec![Arc::new(Demo::default()), Arc::new(Plugged(Arc::clone(&hands))), Arc::new(Work)];
    (Host::start(Arc::new(world), plugins), hands)
}
