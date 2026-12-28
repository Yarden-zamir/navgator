//! Recorded answers in place of GitHub, and a clock that the test moves.

use super::{
    api::Api,
    wire::{Broken, Call, Reply, Wire},
    Github,
};
use navgator_core::{
    doc::Doc,
    item::Item,
    memory::{hear, Heard, Memory, NOW},
    plugin::{Batch, Cancel, Outcome, Plugin, Scan, Step, Values},
    problem::Problem,
    sync::Held,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicI64, Ordering},
        Arc, Mutex, RwLock,
    },
};

type Answer = Arc<dyn Fn(&Call) -> Reply + Send + Sync>;

#[derive(Default)]
struct Reel {
    answers: HashMap<String, Answer>,
    calls: Vec<Call>,
    broken: Option<Broken>,
}

impl Wire for Mutex<Reel> {
    fn send(&self, call: &Call, cancel: &Cancel) -> Result<Reply, Broken> {
        let answer = {
            let mut reel = self.held();
            reel.calls.push(call.clone());
            if let Some(broken) = &reel.broken {
                return Err(broken.clone());
            }
            reel.answers.get(&call.path).cloned()
        };
        let reply = answer.map_or_else(|| reply(404, "{}"), |answer| answer(call));
        match cancel.is_cancelled() {
            true => Err(Broken::Cancelled),
            false => Ok(reply),
        }
    }
}

pub fn reply(status: u16, body: &str) -> Reply {
    Reply { status, heads: Vec::new(), body: body.as_bytes().to_vec() }
}

impl Reply {
    pub fn with(mut self, head: &str, value: impl ToString) -> Self {
        self.heads.push((head.to_string(), value.to_string()));
        self
    }
}

/// The variables of a GraphQL question.
pub fn variables(call: &Call) -> &Value {
    &call.body.as_ref().expect("a question")["variables"]
}

/// The plugin with a GitHub that answers from the tape.
pub struct Room {
    pub github: Github,
    reel: Arc<Mutex<Reel>>,
    clock: Arc<AtomicI64>,
    _pictures: tempfile::TempDir,
}

impl Room {
    pub fn new() -> Self {
        let reel = Arc::<Mutex<Reel>>::default();
        let clock = Arc::new(AtomicI64::new(NOW));
        let time = Arc::clone(&clock);
        let world = Memory::new(|job| job()).clock(move || time.load(Ordering::SeqCst));
        let pictures = tempfile::tempdir().expect("a folder");
        let github = Github {
            api: Api::new(Arc::clone(&reel) as _, Arc::new(world)),
            pictures: pictures.path().to_path_buf(),
            options: RwLock::default(),
        };
        Self { github, reel, clock, _pictures: pictures }
    }

    pub fn wait(&self, seconds: i64) {
        self.clock.fetch_add(seconds, Ordering::SeqCst);
    }

    /// How GitHub answers for this path from now on.
    pub fn on(&self, path: &str, answer: impl Fn(&Call) -> Reply + Send + Sync + 'static) {
        self.reel.held().answers.insert(path.to_string(), Arc::new(answer));
    }

    pub fn says(&self, path: &str, body: Value) {
        self.on(path, move |_| reply(200, &body.to_string()));
    }

    /// For `path`, GitHub takes no more in the next 38 minutes.
    pub fn used_up(&self, path: &str) {
        let refusal = reply(403, r#"{"message":"API rate limit exceeded for user ID 1."}"#)
            .with("x-ratelimit-remaining", 0)
            .with("x-ratelimit-reset", self.github.api.now() + 38 * 60);
        self.on(path, move |_| refusal.clone());
    }

    pub fn break_with(&self, broken: Broken) {
        self.reel.held().broken = Some(broken);
    }

    /// The calls since the last time.
    pub fn calls(&self) -> Vec<Call> {
        std::mem::take(&mut self.reel.held().calls)
    }

    pub fn scan(&self, scan: &Scan) -> Heard<Batch> {
        hear(&Cancel::default(), |sink| self.github.scan(scan, sink))
    }

    /// Everything that a source with these options brings.
    pub fn list(&self, options: Value) -> Heard<Batch> {
        self.scan(&Scan { options, ..Scan::default() })
    }

    pub fn look(&self, item: &Item, tab: &str) -> Heard<Doc> {
        hear(&Cancel::default(), |sink| self.github.preview(item, tab, sink))
    }

    pub fn act(&self, item: Option<&Item>, id: &str, with: &Values) -> Result<Outcome, Problem> {
        let heard = hear(&Cancel::default(), |sink| self.github.run(item, id, with, sink));
        match heard.last()? {
            Step::Finished(outcome) => Ok(outcome),
            other => panic!("it ends with an outcome: {other:?}"),
        }
    }
}

/// A repo in the words of GraphQL, from `owner/name 2026-12-20`, its last push.
pub fn node(about: &str) -> Value {
    let (full, pushed) = about.split_once(' ').expect("a name and a day");
    let (owner, name) = full.split_once('/').expect("an owner and a name");
    json!({
        "name": name, "description": " Tide charts ", "homepageUrl": "tides.example.com",
        "pushedAt": format!("{pushed}T00:00:00Z"), "createdAt": "2025-01-01T00:00:00Z",
        "isPrivate": true, "viewerHasStarred": true, "stargazerCount": 12,
        "primaryLanguage": {"name": "Rust"}, "owner": {"login": owner},
    })
}

/// Who the user is.
pub fn viewer() -> Value {
    let ferry =
        json!({"login": "Ferry", "name": "Ferry Lines", "viewerCanCreateRepositories": true});
    let dull = json!({"login": "dull"});
    json!({"data": {"viewer": {"login": "Ada", "organizations": {"nodes": [ferry, dull]}}}})
}
