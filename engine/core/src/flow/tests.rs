//! The course of an action, whatever the user, the plugin and the clock do.

use super::*;
use crate::{
    dice::cases,
    host::tests::{ear, fake, sources, Scene},
    plugin::values,
    sync::Held,
};
use serde_json::json;

const OWN: &str = "[[actions]]\nid = \"wipe\"\nlabel = \"Wipe\"\nrun = [\"wipe\"]\nconfirm = ";

fn scene() -> Scene {
    let config = format!("{}{OWN}\"Wipe the deck?\"\n", sources(&["fake"]));
    Scene::new(
        &config,
        [fake(
            "fake",
            "worktree moon path=/c/moon same_as=[\"git:moon\"]\npull Show on=[\"branch:gone\"]",
        )],
    )
}

impl Scene {
    fn job(&self, item: &str, id: &str) -> Job {
        let item = self.item(item);
        let action = self.host.actions(&item).into_iter().find(|action| action.id == id);
        Job::new(action.expect(id), Some(Arc::new(item)))
    }

    /// Run it, and end it like this.
    fn run(&self, flow: &mut Flow, end: Result<Outcome, Problem>) -> Option<Next> {
        let (heard, hear) = ear();
        flow.run(&self.host, hear);
        self.work();
        if let Some((_, sink)) = self.fakes[0].ran.held().pop() {
            sink.finish(end);
        }
        let events = std::mem::take(&mut *heard.held());
        events.into_iter().filter_map(|event| flow.heard(event)).last()
    }
}

fn hands_over(id: &str) -> Outcome {
    Outcome::default().then(Effect::Action(Box::new(Action::new(id, "", "").of("fake"))))
}

// spec: docs/specs/actions.md#3,5,7,15
#[test]
fn nothing_runs_twice_or_without_its_answers() {
    let scene = scene();
    let set = Effect::Set { name: "on".to_string(), value: json!(true) };
    let copy = Effect::Copy("tide".to_string());
    cases(400, |dice| {
        let id = *dice.pick(&["plain", "remove", "form", "both"]);
        let (asks, form) = (["remove", "both"].contains(&id), ["form", "both"].contains(&id));
        let mut flow = Flow::new(scene.job("moon", id), &scene.host.config());
        let (mut filled, mut agreed, mut stage) = (!form, !asks, "waits");
        let (heard, hear) = ear();
        let hear = Arc::new(hear);
        let mut effect = None;
        for _ in 0..2 + dice.roll(14) {
            match dice.roll(7) {
                0 => {
                    let text = *dice.pick(&["tide", " ", ""]);
                    let result = flow.fill(values([("branch", text)]));
                    assert_eq!(result.is_ok(), !form || text == "tide");
                    filled |= result.is_ok();
                }
                1 => {
                    flow.agree();
                    agreed = true;
                }
                2 | 3 => {
                    let hear = Arc::clone(&hear);
                    flow.run(&scene.host, move |event| hear(event));
                    scene.work();
                    let ran = scene.fakes[0].ran.held().len();
                    if stage == "waits" {
                        stage = if filled && agreed { "runs" } else { "refused" };
                    }
                    assert_eq!(ran == 1, stage == "runs");
                }
                4 => {
                    flow.stop();
                    let ran = scene.fakes[0].ran.held();
                    assert!(ran.iter().all(|(_, sink)| sink.cancel.is_cancelled()));
                }
                5 => {
                    // What was done counts, also after a stop.
                    if let Some((_, sink)) = scene.fakes[0].ran.held().pop() {
                        effect = dice.pick(&[None, Some(set.clone()), Some(copy.clone())]).clone();
                        let end = Outcome { then: effect.clone(), ..Outcome::say("Said") };
                        sink.finish(if dice.roll(4) == 0 {
                            Err(Problem::new("No network"))
                        } else {
                            Ok(end)
                        });
                    }
                    for event in heard.held().drain(..) {
                        let failed = matches!(event, Event::Done(Err(_)));
                        match (flow.heard(event), stage) {
                            (None, _) => continue,
                            (Some(Next::End(Err(_))), "refused" | "runs") => assert!(failed),
                            (Some(Next::End(Ok(()))), "runs") => assert!(effect.is_none()),
                            (Some(Next::Set { path, value }), "runs") => {
                                assert_eq!(
                                    (path.as_str(), &value),
                                    ("plugins.fake.on", &json!(true))
                                );
                            }
                            (Some(Next::Perform(what)), "runs") => assert_eq!(what, copy),
                            other => panic!("{other:?}"),
                        }
                        stage = if effect.is_some() && !failed { "performs" } else { "ended" };
                    }
                }
                _ => {
                    let said = *dice.pick(&["", "Copied"]);
                    let end = flow.performed(Ok(said.to_string()));
                    assert_eq!(end.is_some(), stage == "performs");
                    if end.is_some() {
                        stage = "ended";
                        assert_eq!(flow.outcome().say, if said.is_empty() { "Said" } else { said });
                    }
                }
            }
            assert_eq!(flow.heard(Event::Item(Step::Say(String::new()))), None);
            assert_eq!(flow.question().is_some(), !agreed);
            assert_eq!(flow.has_form(), !filled && stage == "waits");
            let says = [flow.waits(), flow.runs(), flow.performs(), flow.has_ended()];
            let runs = ["runs", "refused"].contains(&stage);
            assert_eq!(says, [stage == "waits", runs, stage == "performs", stage == "ended"]);
        }
        scene.fakes[0].ran.held().clear();
    });
}

// spec: docs/specs/actions.md#3
#[test]
fn a_yes_is_for_one_question_and_one_time() {
    let scene = scene();
    let start = |job: &Job| Flow::new(job.clone(), &scene.host.config());
    let mut flow = start(&scene.job("moon", "wipe"));
    flow.agree();
    let job = flow.job().clone();
    assert_eq!(start(&job).question(), None, "the same question once more");
    assert_eq!(start(&job.clone().again()).question(), Some("Wipe the deck?"));
    // It waited for its turn, and does something else by now.
    let config = format!("{}{OWN}\"Wipe the hold?\"\n", sources(&["fake"]));
    scene.host.write_config(&config).expect("valid");
    let end = scene.run(&mut flow, Ok(Outcome::default()));
    assert!(matches!(end, Some(Next::End(Err(why))) if why.title == "Wipe did not run"));
    assert_eq!(start(&job).question(), Some("Wipe the hold?"));
    // Another try starts with the values of the last one.
    let mut flow = start(&scene.job("moon", "both"));
    flow.fill(values([("branch", "tide")])).expect("it is all");
    flow.agree();
    let next = start(&flow.into_job().again());
    assert_eq!(next.job().action.fields[0].value, "tide");
    assert!(next.has_form() && next.question().is_some());
}

// spec: docs/specs/actions.md#2,3,5,6
#[test]
fn one_action_leads_to_the_next() {
    let scene = scene();
    let start = |job: Job| Flow::new(job, &scene.host.config());
    let made = |id: &str| Ok(Outcome::default().select(ItemId::new(id)));
    // What needs a folder makes it first. It is there now, in a list or not.
    for (end, name) in [
        (made("moon"), Some("moon worktree")),
        (made("path:/c/new"), Some("new worktree")),
        (made("x:y"), None),
        (Ok(Outcome::default()), None),
        (Err(Problem::new("No network")), None),
    ] {
        let mut job = scene.job("Show", "edit");
        job.action.confirm = Some("Open it?".to_string());
        let mut flow = start(job);
        assert_eq!((flow.job().action.id.as_str(), flow.question()), ("make", None));
        scene.run(&mut flow, end);
        let next = flow.then(&scene.host);
        let kind = |job: &Job| job.item.as_ref().map_or(String::new(), |item| item.kind.clone());
        assert_eq!(
            next.as_ref().map(|job| format!("{} {}", job.name(), kind(job))).as_deref(),
            name
        );
        if let Some(next) = next {
            let mut next = start(next);
            assert_eq!(
                (next.job().action.id.as_str(), next.question()),
                ("edit", Some("Open it?"))
            );
            next.agree();
            assert_eq!(scene.run(&mut next, made("moon")), Some(Next::End(Ok(()))));
            assert!(next.then(&scene.host).is_none(), "it is the last one");
        }
    }
    // A step on the way asks only for what nobody knows.
    let mut job = scene.job("Show", "edit");
    let form = scene.job("Show", "form").action;
    job.action.via = Some(Box::new(form));
    assert!(start(job.clone()).has_form());
    job.values = values([("branch", "tide")]);
    let mut flow = start(Job { caller: Some(7), ..job });
    assert!(!flow.has_form() && flow.job().values["branch"] == "tide");
    // It hands over, and what waits for the folder goes along.
    let Some(Next::Action(next)) = scene.run(&mut flow, Ok(hands_over("both"))) else {
        panic!("it goes on")
    };
    let both = flow.hand_over(&scene.host, &next.clone().value("branch", "reef")).expect("offered");
    assert_eq!(
        (both.action.fields[0].value.as_str(), both.caller, both.follows()),
        ("reef", Some(7), true)
    );
    let mut both = start(both);
    assert_eq!((both.has_form(), both.question()), (false, Some("Really?")));
    both.agree();
    scene.run(&mut both, made("moon"));
    assert_eq!(both.then(&scene.host).expect("the editor").action.id, "edit");
    // It can be for something else.
    let on = Action { on: Some("git:moon".into()), ..(*next).clone() };
    assert_eq!(flow.hand_over(&scene.host, &on).expect("offered").name(), "moon");
    let odd = flow.hand_over(&scene.host, &Action::new("odd", "Odd", "")).expect_err("nobody");
    assert_eq!(odd.title, "Cannot go on with Odd");
    // Those that only hand over come to an end.
    let mut job = scene.job("moon", "plain");
    let mut turns = 0;
    let problem = loop {
        let mut flow = start(job);
        let Some(Next::Action(next)) = scene.run(&mut flow, Ok(hands_over("plain"))) else {
            panic!("on")
        };
        match flow.hand_over(&scene.host, &next) {
            Ok(next) => (job, turns) = (next, turns + 1),
            Err(problem) => break problem.to_string(),
        }
    };
    assert!(turns == TURNS && problem.contains("without an end"), "{problem}");
}
