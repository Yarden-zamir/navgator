//! The worlds of the checks: the demo projects, and plugins that do something
//! with them. What the plugins do waits for the check, and tells it.

mod harbor;
mod looks;

pub use harbor::CONFIG as HARBOR;
pub use looks::{folder, server};
use navgator_core::{
    config::FILE,
    doc::{Block, Doc, Tone},
    host::Host,
    item::{Item, ItemId, State},
    memory::Memory,
    plugin::{
        typed, values, Action, Batch, Effect, Field, FieldKind, Info, Kind as Sort, Look, Outcome,
        Outlook, Plugin, Reading, Scan, Sink, Step, Suggestion, Tab, Values,
    },
    problem::Problem,
    world::{Job, Place},
};
use navgator_demo::{id, Demo, NOW};
use navgator_product::{takes, PRODUCT};
use serde_json::json;
use std::{
    collections::VecDeque,
    mem::replace,
    sync::{Arc, Mutex, MutexGuard},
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

/// Which plugins a world has.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Demo,
    /// For the settings: a form with all sorts of fields, and a broken plugin.
    Harbor,
    /// Every sort of preview.
    Looks,
    /// So many repos, to measure.
    Many(usize),
    /// The real plugin that shows the keys, which nobody told to listen.
    Keys,
    /// The real one that makes passwords.
    Generator,
}

/// What the checks steer and look at.
#[derive(Default)]
pub struct Hands {
    /// Actions that ran, with their item and values.
    pub ran: Vec<String>,
    /// Runs, live searches for "whelk" and slow previews: the check ends them.
    pub waiting: VecDeque<Sink<Step>>,
    pub looking: Vec<Sink<Batch>>,
    pub loading: Vec<Sink<Doc>>,
    /// The texts of live searches, the items whose log was asked for, and how
    /// many looks there were at the source.
    pub searched: Vec<String>,
    pub viewed: Vec<String>,
    pub scans: usize,
    /// What the source fails with, and the preview.
    pub trouble: Option<Problem>,
    /// Seconds since the start of the demo.
    pub clock: i64,
    /// The scripts of each project, and those that a look at them brought.
    pub scripts: Vec<String>,
    read: Vec<String>,
    /// The website of tidepool, and that of a stranger.
    pub site: Option<String>,
    pub stranger: Option<String>,
}

#[derive(Clone, Default)]
pub struct Handle(Arc<Mutex<Hands>>);

impl Handle {
    pub fn lock(&self) -> MutexGuard<'_, Hands> {
        self.0.lock().expect("no check panics in here")
    }
}

/// A world in memory with this config, where the check has the clock.
pub fn open(
    kind: Kind,
    config: &str,
    run: impl Fn(Job) + Send + Sync + 'static,
) -> (Arc<Host>, Handle) {
    let hands = Handle::default();
    let (clock, of) = (hands.clone(), hands.clone());
    let world = Memory::new(run).of(&PRODUCT).with(Place::Config, FILE, config);
    let world = world.clock(move || NOW + clock.lock().clock);
    let more: Vec<Arc<dyn Plugin>> = match kind {
        Kind::Demo => vec![Arc::new(Plugged(of)), Arc::new(Work)],
        Kind::Harbor => vec![Arc::new(harbor::Harbor), Arc::new(harbor::Raft)],
        Kind::Looks => vec![Arc::new(looks::Looks(of))],
        Kind::Many(count) => vec![Arc::new(Many(count))],
        Kind::Keys => vec![Arc::new(navgator_plugins::keys::Keys::default())],
        Kind::Generator => {
            vec![Arc::new(navgator_plugins::tools::generator::Generator::default())]
        }
    };
    let mut plugins: Vec<Arc<dyn Plugin>> = vec![Arc::new(Demo::default())];
    if matches!(kind, Kind::Many(_) | Kind::Keys | Kind::Generator) {
        plugins.clear();
    }
    plugins.extend(more);
    (Host::start(Arc::new(world), plugins), hands)
}

/// The work around the repos: a pull request, an agent that works and one that
/// is done. Only some checks have its source.
struct Work;

fn part(id: &str, kind: &str, name: &str) -> Item {
    let on = vec!["path:/code/acorn/lantern/dark-paper".into()];
    Item { on, part: true, ..Item::new(ItemId::new(id), kind, name) }
}

fn pull(number: u32, name: &str) -> Item {
    let mut pull = part(&format!("pull:{number}"), "pull", name);
    pull.on.push("path:/code/acorn/lantern".into());
    pull.prefix = Some(format!("#{number} "));
    pull.state = Some(State { tone: Tone::Bad, text: "checks fail".to_string() });
    pull
}

impl Plugin for Work {
    fn info(&self) -> Info {
        Info {
            id: "work".to_string(),
            name: "Work".to_string(),
            source: Some(json!({ "type": "object" })),
            kinds: vec![Sort::new("pull", "Pull request", "\u{f407}").titles()],
            ..Info::default()
        }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let done = part("agent:0", "agent", "Plan the paper");
        let done = Item { aside: true, part: false, ..done };
        let agent = part("agent:1", "agent", "Fold the paper");
        sink.put(Batch::Put(vec![pull(4, "feat: paper that glows"), agent, done]));
        sink.end(Ok(Batch::Complete));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let tab = Tab::new("pulls", "Pulls", "").rank(1000);
        (item.name == "lantern").then_some(tab).into_iter().collect()
    }

    fn preview(&self, _: &Item, _: &str, sink: Sink<Doc>) {
        // `named` finds the nearest place above a path, so this one is by itself.
        let mut away = pull(5, "A second wick");
        away.on[0] = "branch:wick".into();
        sink.end(Ok(Doc::of([Block::items("Open", [pull(4, "feat: paper that glows"), away])])));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let make =
            || Action::new("make", "New worktree for it", "").gives("makes a worktree first");
        (item.kind == "pull").then(make).into_iter().collect()
    }

    fn run(&self, _: Option<&Item>, _: &str, _: &Values, sink: Sink<Step>) {
        sink.finish(Ok(Outcome::default().select(id("acorn/lantern/wick"))));
    }
}

/// So many repos, to measure.
struct Many(usize);

impl Plugin for Many {
    fn info(&self) -> Info {
        Info { id: "many".to_string(), ..Info::default() }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let words = ["tide", "reef", "lamp", "kelp", "dune", "gull", "mast"];
        let item = |at: usize| Item {
            path: Some(format!("/many/{at}")),
            tags: vec![words[at % 5].to_string()],
            prefix: Some(format!("{}/", words[at % 6])),
            flags: ["local", if at.is_multiple_of(3) { "mine" } else { "remote" }]
                .map(String::from)
                .into(),
            facts: [
                ("lang", words[at % 7].to_string()),
                ("stars", at.to_string()),
                ("files", "Cargo.toml\nREADME.md\nsrc\ntests\njustfile".to_string()),
            ]
            .map(|(key, value)| (key.to_string(), value))
            .into(),
            changed: Some(NOW - at as i64 * 977),
            ..Item::new(
                ItemId::new(format!("many:{at}")),
                "repo",
                format!("{}-{}-{at}", words[at % 7], words[at / 7 % 7]),
            )
        };
        sink.end(Ok(Batch::Put((0..self.0).map(item).collect())));
    }
}

/// Acts on the demo projects.
struct Plugged(Handle);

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
        let mut hands = self.0.lock();
        hands.scans += 1;
        let end = hands.trouble.clone().map_or(Ok(()), Err);
        drop(hands);
        sink.done(end);
    }

    fn search(&self, _: &Scan, text: &str, sink: Sink<Batch>) {
        let mut hands = self.0.lock();
        hands.searched.push(text.to_string());
        if text == "whelk" {
            return hands.looking.push(sink);
        }
        drop(hands);
        let found = match text {
            "whale" => {
                vec![Item { prefix: Some("ocean/".to_string()), ..far("whale-song".to_string()) }]
            }
            "wha" | "whal" => (0..12).map(|at| far(format!("whal-{at}"))).collect(),
            _ => Vec::new(),
        };
        sink.end(Ok(Batch::Put(found)));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        // One kind is enough to count, and the others keep their pictures.
        let tab = Tab { icon: None, ..Tab::new("log", "Log", "").rank(-10) };
        (item.kind == "worktree").then_some(tab).into_iter().collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        self.0.lock().viewed.push(item.name.clone());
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
        actions.extend(self.0.lock().read.iter().map(|name| {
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
        let hands = self.0.clone();
        Some(Box::new(move || {
            let mut hands = hands.lock();
            let scripts = hands.scripts.clone();
            replace(&mut hands.read, scripts.clone()) != scripts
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
        let clone = clone.fields([url.required().takes([takes::REPO, Reading::URL])]);
        let scratch = scratch.fields([name.required().takes([Reading::NAME])]);
        near.map(|_| worktree("Worktree")).into_iter().chain([clone, scratch]).collect()
    }

    fn run(&self, item: Option<&Item>, action: &str, given: &Values, sink: Sink<Step>) {
        let name = item.map_or("-", |item| &item.name);
        let all = given.iter().map(|(key, value)| format!(" {key}={value}"));
        let mut hands = self.0.lock();
        hands.ran.push(format!("{action} {name}{}", all.collect::<String>()));
        let text = typed(given, if action == "scratch" { "name" } else { "branch" });
        if action == "slow" || text == "later" {
            sink.put(Step::Say("Asking the remote".to_string()));
            return hands.waiting.push_back(sink);
        }
        drop(hands);
        let folder = item.and_then(|item| item.path.clone());
        let then = |effect| Ok(Outcome::default().then(effect));
        // One hands over to another one, as GitHub does to git.
        let next = |id: &str, label: &str, key: &str, value: &str| {
            let action = Action::new(id, label, "").of("hands");
            then(Effect::Action(Box::new(Action { values: values([(key, value)]), ..action })))
        };
        sink.finish(match action {
            "code" => then(Effect::launch("code", folder)),
            "terminal" => then(Effect::Terminal { program: None, args: Vec::new(), folder }),
            "fail" => Err(Problem::new("The tool is not installed")
                .because("sh: anchor: command not found")
                .fix(Action::new("install", "Install it", "\u{f019}").of("hands"))
                .try_again()),
            "test" if name == "kettle" => next("worktree", "New worktree", "branch", "feat/steam"),
            "clone" => next("scratch", "Scratch folder", "name", "copy"),
            "worktree" if text == "taken" => Err(Problem::new("The branch taken is in use")),
            "worktree" => Ok(crate::ready()),
            "scratch" if text == "taken" => Err(Problem::new("The folder taken is there")),
            "scratch" => {
                let path = format!("/scratch/{text}");
                then(Effect::launch("code", [&path])).map(|end| end.select(ItemId::path(&path)))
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
        let text = typed(values, "branch");
        let all = ["feat/tides", "feat/lamps", "fix/leak"].into_iter();
        let fit = all.filter(|name| name.contains(text) && *name != text);
        sink.end(Ok(fit.map(|name| Suggestion::new(name).icon("\u{e725}")).collect()));
    }

    fn outlook(&self, item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        let last = |text: &str| text.trim_end_matches('/').rsplit('/').next().map(str::to_string);
        let (folder, name) = match action {
            "clone" => ("/code", last(typed(values, "url"))),
            "scratch" => ("/scratch", last(typed(values, "name"))),
            _ => {
                let path = item.and_then(|item| item.path.as_deref());
                (path.unwrap_or_default(), last(typed(values, "branch")))
            }
        };
        let name = name.unwrap_or_default();
        let nothing = matches!(action, "clone" | "scratch") && name.is_empty();
        let result = if nothing { name } else { format!("{folder}/{name}") };
        let wrong = typed(values, "branch").contains(' ');
        let wrong = wrong.then(|| ("branch".to_string(), "A branch has no spaces".to_string()));
        Outlook { result, wrong: wrong.into_iter().collect() }
    }
}
