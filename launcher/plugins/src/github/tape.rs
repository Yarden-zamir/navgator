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

type Answer = Arc<dyn Fn(&Call) -> Result<Reply, Broken> + Send + Sync>;

#[derive(Default)]
struct Reel {
    answers: HashMap<String, Answer>,
    calls: Vec<Call>,
}

impl Wire for Mutex<Reel> {
    fn send(&self, call: &Call, cancel: &Cancel) -> Result<Reply, Broken> {
        if let Some(query) = call.body.as_ref().and_then(|body| body["query"].as_str()) {
            // GitHub says no to half a question, and to a variable that nobody uses.
            assert_eq!(query.matches('{').count(), query.matches('}').count(), "{query}");
            for (name, _) in variables(call).as_object().into_iter().flatten() {
                assert!(query.matches(&format!("${name}")).count() > 1, "{name}: {query}");
            }
        }
        let mut reel = self.held();
        reel.calls.push(call.clone());
        let answer = reel.answers.get("").or(reel.answers.get(&call.path)).cloned();
        drop(reel);
        let reply = answer.map_or_else(|| Ok(reply(404, "{}")), |answer| answer(call));
        if cancel.is_cancelled() {
            Err(Broken::Cancelled)
        } else {
            reply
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
    call.body.as_ref().map_or(&Value::Null, |body| &body["variables"])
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

    /// How GitHub answers for this path from now on. Without one, for all.
    pub fn on(
        &self,
        path: &str,
        answer: impl Fn(&Call) -> Result<Reply, Broken> + Send + Sync + 'static,
    ) {
        self.reel.held().answers.insert(path.to_string(), Arc::new(answer));
    }

    pub fn says(&self, path: &str, body: Value) {
        self.on(path, move |_| Ok(reply(200, &body.to_string())));
    }

    /// For these, GitHub takes no more in the next 38 minutes.
    pub fn used_up(&self, paths: &[&str]) {
        let refusal = reply(403, r#"{"message":"API rate limit exceeded for user ID 1."}"#)
            .with("x-ratelimit-remaining", 0)
            .with("x-ratelimit-reset", self.github.api.now() + 38 * 60);
        for path in paths {
            let refusal = refusal.clone();
            self.on(path, move |_| Ok(refusal.clone()));
        }
    }

    /// The calls since the last time.
    pub fn calls(&self) -> Vec<Call> {
        std::mem::take(&mut self.reel.held().calls)
    }

    pub fn scan(&self, scan: &Scan) -> Heard<Batch> {
        hear(&Cancel::default(), |sink| self.github.scan(scan, sink))
    }

    pub fn look(&self, item: &Item, tab: &str) -> Result<Vec<Doc>, Problem> {
        let heard = hear(&Cancel::default(), |sink| self.github.preview(item, tab, sink));
        heard.end().clone().map(|()| heard.items)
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
    json!({"viewer": {"login": "Ada", "organizations": {"nodes": [ferry, {"login": "dull"}]}}})
}
