//! The table of transitions, without a window. The numbers are its rows.

use super::*;
use crate::{
    config::FILE,
    item::Item,
    memory::Memory,
    plugin::{values, Batch, Field, FieldKind, Info, Kind, Plugin, Scan, Sink},
    sync::Held,
    world::Place,
};
use serde_json::json;
use std::sync::Mutex;

const CONFIG: &str = "[[sources]]\nplugin = \"desk\"\n";

/// Everything that a plugin can offer, and what it was told to do. The test
/// says how a run ends.
#[derive(Default)]
struct Desk {
    ran: Mutex<Vec<String>>,
    sinks: Mutex<Vec<Sink<Step>>>,
}

impl Plugin for Desk {
    fn info(&self) -> Info {
        Info {
            id: "desk".to_string(),
            kinds: vec![Kind::new("worktree", "Worktree", "").copies("branch")],
            ..Info::default()
        }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let moon = Item {
            path: Some("/c/moon".to_string()),
            same_as: vec!["git:x/moon".to_string()],
            ..Item::new(ItemId::path("/c/moon"), "worktree", "moon")
        };
        sink.put(Batch::Put(vec![moon]));
        sink.end(Ok(Batch::Complete));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let branch = Field::new("branch", "Branch", FieldKind::Text).required();
        let mut all = vec![
            Action::new("plain", "Plain", ""),
            Action::new("remove", "Remove", "").confirm("Remove it?"),
            Action::new("form", "Form", "").fields([branch.clone()]),
            Action::new("both", "Both", "").fields([branch.clone()]).confirm("Really?"),
        ];
        if item.path.is_some() {
            all.push(Action::new("edit", "Edit", "").rank(90).folder());
        }
        if item.kind == "pull" {
            let make = Action::new("make", "New worktree", "").gives("makes a worktree first");
            all.push(if item.name == "asks" { make.fields([branch]) } else { make });
        }
        all
    }

    fn run(&self, item: Option<&Item>, id: &str, given: &Values, sink: Sink<Step>) {
        let given = given.iter().map(|(key, value)| format!(" {key}={value}"));
        let name = item.map_or("-", |item| &item.name);
        self.ran.held().push(format!("{id} {name}{}", given.collect::<String>()));
        self.sinks.held().push(sink);
    }
}

struct Scene {
    desk: Arc<Desk>,
    host: Arc<Host>,
    heard: Arc<Mutex<Vec<Event<Step>>>>,
}

/// It hangs on something that is not here, so it can only get a folder.
fn pull(name: &str) -> Item {
    Item { on: vec!["branch:gone".to_string()], ..Item::new(ItemId::new("pull:1"), "pull", name) }
}

impl Scene {
    fn new(more: &str) -> Self {
        let world = Memory::new(|job| job()).with(Place::Config, FILE, &format!("{CONFIG}{more}"));
        let desk = Arc::new(Desk::default());
        let host = Host::start(Arc::new(world), vec![Arc::clone(&desk) as Arc<dyn Plugin>]);
        Self { desk, host, heard: Arc::default() }
    }

    fn job(&self, item: Item, id: &str) -> Job {
        let action = self.host.actions(&item).into_iter().find(|action| action.id == id);
        Job::new(action.expect("it is offered"), Some(Arc::new(item)))
    }

    fn start(&self, job: Job) -> Flow {
        Flow::new(job, &self.host.config())
    }

    /// The flow of an action of the worktree.
    fn flow(&self, id: &str) -> Flow {
        let moon = self.host.catalog().entries[0].item.clone();
        self.start(self.job(moon, id))
    }

    /// Whether the plugin heard of it. If not, the flow failed.
    fn run(&self, flow: &mut Flow) -> bool {
        let before = self.desk.sinks.held().len();
        let heard = Arc::clone(&self.heard);
        flow.run(&self.host, move |event| heard.held().push(event));
        self.desk.sinks.held().len() > before
    }

    /// It never gets to the plugin, and says so.
    fn refuses(&self, mut flow: Flow) -> Problem {
        self.ran();
        assert!(!self.run(&mut flow), "the plugin heard of it");
        assert!(self.ran().is_empty());
        let event = self.heard.held().pop().expect("it says so");
        let Some(Next::End(Err(problem))) = flow.heard(event) else { panic!("it failed") };
        assert!(!self.run(&mut flow), "and it stays so");
        problem
    }

    /// The action that runs ends like this.
    fn end(&self, flow: &mut Flow, end: Result<Outcome, Problem>) -> Option<Next> {
        self.desk.sinks.held().pop().expect("it runs").finish(end);
        let events = std::mem::take(&mut *self.heard.held());
        events.into_iter().filter_map(|event| flow.heard(event)).last()
    }

    /// What the plugin heard since the last time.
    fn ran(&self) -> Vec<String> {
        std::mem::take(&mut *self.desk.ran.held())
    }
}

fn hands_over(id: &str) -> Outcome {
    Outcome::default().then(Effect::Action(Box::new(Action::new(id, "", "").of("desk"))))
}

// spec: docs/specs/actions.md#5
#[test]
fn what_is_known_runs_at_once_and_once() {
    // S1, W7, D1, W11
    let scene = Scene::new("");
    let mut flow = scene.flow("plain");
    assert!(flow.waits() && !flow.has_form() && flow.question().is_none());
    assert!(scene.run(&mut flow));
    assert!(flow.runs());
    assert!(!scene.run(&mut flow), "it runs already");
    assert_eq!(scene.ran(), ["plain moon"]);
    assert_eq!(scene.end(&mut flow, Ok(Outcome::say("Done"))), Some(Next::End(Ok(()))));
    assert_eq!(flow.outcome().say, "Done");
    // A plugin that ends twice, and a third try.
    assert_eq!(flow.heard(Event::Done(Ok(()))), None);
    assert_eq!(flow.heard(Event::Done(Err(Problem::new("late")))), None);
    assert!(!scene.run(&mut flow), "it was done");
    assert!(scene.ran().is_empty() && scene.heard.held().is_empty());
}

// spec: docs/specs/actions.md#5
#[test]
fn a_form_comes_before_the_action() {
    // S2, W1
    let scene = Scene::new("");
    let mut flow = scene.flow("form");
    assert!(flow.has_form());
    assert!(scene.refuses(scene.flow("form")).to_string().contains("lacks a value"));
    for empty in [Values::new(), values([("branch", " ")])] {
        assert_eq!(flow.fill(empty), Err(("branch".to_string(), "Branch".to_string())));
        assert!(flow.has_form());
    }
    flow.fill(values([("branch", "tide")])).expect("it is all");
    assert!(scene.run(&mut flow));
    assert_eq!(scene.ran(), ["form moon branch=tide"]);
}

// spec: docs/specs/actions.md#3
#[test]
fn nothing_runs_without_its_question() {
    // S3, S4, W2, W3
    let scene = Scene::new("");
    for (id, question) in [("remove", "Remove it?"), ("both", "Really?")] {
        let filled = || {
            let mut flow = scene.flow(id);
            assert_eq!(flow.has_form(), id == "both");
            flow.fill(values([("branch", "tide")])).expect("it is all");
            assert_eq!(flow.question(), Some(question));
            flow
        };
        scene.refuses(filled());
        let mut flow = filled();
        flow.agree();
        assert_eq!(flow.question(), None);
        assert!(scene.run(&mut flow));
        assert_eq!(scene.ran().len(), 1);
    }
}

const OWN: &str = "[[actions]]\nid = \"wipe\"\nlabel = \"Wipe\"\nrun = [\"wipe\"]\n";

// spec: docs/specs/actions.md#3
#[test]
fn a_yes_is_for_one_question() {
    // S8, W5, E5, E6
    let with = |question: &str| format!("{OWN}confirm = \"{question}\"\n");
    let scene = Scene::new(&with("Wipe the deck?"));
    let write = |question: &str| {
        scene.host.write_config(&format!("{CONFIG}{}", with(question))).expect("valid");
    };
    let mut flow = scene.flow("wipe");
    flow.agree();
    let job = flow.job().clone();
    assert_eq!(scene.start(job.clone()).question(), None, "the same question once more");
    assert_eq!(scene.start(job.clone().again()).question(), Some("Wipe the deck?"));
    // It waited for its turn, and does something else by now.
    write("Wipe the hold?");
    let problem = scene.refuses(flow);
    assert_eq!(problem.title, "Wipe did not run", "the yes was for the deck");
    assert_eq!(scene.start(job).question(), Some("Wipe the hold?"));
}

// spec: docs/specs/actions.md#3
#[test]
fn another_try_starts_with_the_values_of_the_last_one() {
    // E5
    let scene = Scene::new("");
    let mut flow = scene.flow("both");
    flow.fill(values([("branch", "tide")])).expect("it is all");
    flow.agree();
    assert!(scene.run(&mut flow));
    let end = scene.end(&mut flow, Err(Problem::new("No network")));
    assert_eq!(end, Some(Next::End(Err(Problem::new("No network")))));
    let next = scene.start(flow.into_job().again());
    assert_eq!(next.job().action.fields[0].value, "tide");
    assert!(next.has_form() && next.question().is_some());
}

// spec: docs/specs/actions.md#2
#[test]
fn what_needs_a_folder_makes_it_first() {
    // S5, S6, E1, E2, E3
    let scene = Scene::new("");
    let start = || {
        let mut flow = scene.start(scene.job(pull("moon tide"), "edit"));
        assert!(!flow.has_form());
        assert!(scene.run(&mut flow));
        assert_eq!(scene.ran(), ["make moon tide"]);
        flow
    };
    for (path, name, kind) in [("/c/moon", "moon", "worktree"), ("/c/new", "new", "worktree")] {
        let mut flow = start();
        let made = Outcome::default().select(ItemId::path(path));
        assert_eq!(scene.end(&mut flow, Ok(made)), Some(Next::End(Ok(()))));
        let next = flow.then(&scene.host).expect("the editor follows");
        assert_eq!((next.action.id.as_str(), next.name().as_str()), ("edit", name));
        assert_eq!(next.item.as_ref().map(|item| item.kind.as_str()), Some(kind));
        let mut next = scene.start(next);
        assert!(scene.run(&mut next));
        assert_eq!(scene.ran(), [format!("edit {name}")]);
        scene.end(&mut next, Ok(Outcome::default().select(ItemId::path(path))));
        assert!(next.then(&scene.host).is_none(), "it is the last one");
    }
    // It made nothing that has a folder.
    for outcome in [Outcome::default(), Outcome::default().select(ItemId::new("x:y"))] {
        let mut flow = start();
        scene.end(&mut flow, Ok(outcome));
        assert!(flow.then(&scene.host).is_none());
    }
    // A failure leads nowhere either.
    let mut flow = start();
    scene.end(&mut flow, Err(Problem::new("No network")));
    assert!(flow.then(&scene.host).is_none());
}

// spec: docs/specs/actions.md#2,5
#[test]
fn a_step_on_the_way_asks_only_for_what_nobody_knows() {
    // S6, S7
    let scene = Scene::new("");
    let job = scene.job(pull("asks"), "edit");
    assert!(scene.start(job.clone()).has_form());
    let job = Job { values: values([("branch", "tide")]), ..job };
    let mut flow = scene.start(job);
    assert!(!flow.has_form());
    assert!(scene.run(&mut flow));
    assert_eq!(scene.ran(), ["make asks branch=tide"]);
}

// spec: docs/specs/actions.md#3
#[test]
fn what_follows_a_new_folder_asks_for_itself() {
    // E1
    let scene = Scene::new("");
    let mut job = scene.job(pull("moon tide"), "edit");
    job.action.confirm = Some("Open it?".to_string());
    let mut flow = scene.start(job);
    assert_eq!(flow.question(), None, "the folder needs no yes");
    flow.agree();
    assert!(scene.run(&mut flow));
    scene.end(&mut flow, Ok(Outcome::default().select(ItemId::path("/c/moon"))));
    let next = scene.start(flow.then(&scene.host).expect("it follows"));
    assert_eq!(next.question(), Some("Open it?"));
    scene.refuses(next);
}

// spec: docs/specs/actions.md#6
#[test]
fn one_action_hands_over_to_another() {
    // D2, D4, E4
    let scene = Scene::new("");
    let run = |job: Job| {
        let mut flow = scene.start(job);
        assert!(scene.run(&mut flow));
        scene.ran();
        flow
    };
    let next = |flow: &mut Flow, outcome: Outcome| match scene.end(flow, Ok(outcome)) {
        Some(Next::Action(next)) => *next,
        other => panic!("{other:?}"),
    };
    let job = Job { caller: Some(7), ..scene.flow("plain").into_job() };
    let mut flow = run(job.clone());
    let short = next(&mut flow, hands_over("both"));
    let short = short.value("branch", "tide");
    let both = flow.hand_over(&scene.host, &short).expect("it is offered");
    assert_eq!((both.action.label.as_str(), both.name().as_str()), ("Both", "moon"));
    assert_eq!(both.action.fields[0].value, "tide");
    assert_eq!((both.caller, both.follows()), (Some(7), true));
    let both = scene.start(both);
    assert!(both.has_form(), "the user sees its form");
    assert_eq!(both.question(), Some("Really?"), "the yes of the first one is none for it");

    // It is for something else than what this began with.
    let mut flow = run(scene.job(pull("moon tide"), "plain"));
    let mut short = next(&mut flow, hands_over("plain"));
    assert_eq!(flow.hand_over(&scene.host, &short).expect("offered").name(), "moon tide");
    short.on = Some(ItemId::new("git:x/moon"));
    assert_eq!(flow.hand_over(&scene.host, &short).expect("offered").name(), "moon");
    let odd = Action::new("odd", "Odd", "").of("desk");
    let problem = flow.hand_over(&scene.host, &odd).expect_err("nobody offers it");
    assert_eq!(problem.title, "Cannot go on with Odd");

    // What waits for the folder goes along.
    let mut flow = run(scene.job(pull("moon tide"), "edit"));
    let short = next(&mut flow, hands_over("both")).value("branch", "tide");
    let mut both = scene.start(flow.hand_over(&scene.host, &short).expect("offered"));
    assert!(!both.has_form(), "a step on the way");
    both.agree();
    assert!(scene.run(&mut both));
    scene.end(&mut both, Ok(Outcome::default().select(ItemId::path("/c/moon"))));
    assert_eq!(both.then(&scene.host).expect("the editor").action.id, "edit");
}

#[test]
fn actions_that_only_hand_over_come_to_an_end() {
    // D5
    let scene = Scene::new("");
    let mut job = scene.flow("plain").into_job();
    for turn in 0.. {
        let mut flow = scene.start(job);
        assert!(scene.run(&mut flow));
        let Some(Next::Action(next)) = scene.end(&mut flow, Ok(hands_over("plain"))) else {
            panic!("it hands over");
        };
        match flow.hand_over(&scene.host, &next) {
            Ok(next) => job = next,
            Err(problem) => {
                assert!(problem.to_string().contains("without an end"), "{problem}");
                assert_eq!(turn, TURNS);
                break;
            }
        }
    }
}

// spec: docs/specs/actions.md#15
#[test]
fn an_effect_is_performed_once() {
    // D6, D7, D8, P1, P2, P4
    let scene = Scene::new("");
    let set = Effect::Set { name: "on".to_string(), value: json!(true) };
    let copy = Effect::Copy("tide".to_string());
    let search = Effect::Search("tide".to_string());
    for (effect, next) in [
        (set, Next::Set { path: "plugins.desk.on".to_string(), value: json!(true) }),
        (copy.clone(), Next::Perform(copy)),
        (search.clone(), Next::Perform(search)),
    ] {
        for end in [Ok("Copied".to_string()), Ok(String::new()), Err(Problem::new("No"))] {
            let mut flow = scene.flow("plain");
            assert_eq!(flow.performed(Ok(String::new())), None, "nothing to perform yet");
            assert!(scene.run(&mut flow));
            assert_eq!(flow.performed(Ok(String::new())), None, "the plugin still works");
            let outcome = Outcome::say("Said").then(effect.clone());
            assert_eq!(scene.end(&mut flow, Ok(outcome)), Some(next_of(&next)));
            assert!(flow.performs());
            assert_eq!(flow.heard(Event::Done(Ok(()))), None);
            assert!(flow.performs(), "a second end changes nothing");
            assert_eq!(flow.performed(end.clone()), Some(end.clone().map(|_| ())));
            let said = end.ok().filter(|said| !said.is_empty());
            assert_eq!(flow.outcome().say, said.unwrap_or_else(|| "Said".to_string()));
            assert_eq!(flow.performed(Ok("twice".to_string())), None);
        }
    }
}

/// `Next` is not to be copied outside of a test.
fn next_of(next: &Next) -> Next {
    match next {
        Next::Set { path, value } => Next::Set { path: path.clone(), value: value.clone() },
        Next::Perform(effect) => Next::Perform(effect.clone()),
        other => panic!("{other:?}"),
    }
}

// spec: docs/specs/actions.md#7
#[test]
fn a_stop_that_comes_too_late_still_counts_what_was_done() {
    // W9
    let scene = Scene::new("");
    let mut flow = scene.flow("plain");
    assert!(scene.run(&mut flow));
    flow.stop();
    assert!(scene.desk.sinks.held()[0].cancel.is_cancelled());
    assert_eq!(scene.end(&mut flow, Ok(Outcome::say("Done"))), Some(Next::End(Ok(()))));
    assert_eq!(flow.outcome().say, "Done");
}
