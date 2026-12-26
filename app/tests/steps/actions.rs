use crate::Ui;
use navgator_app::shell::Request;
use navgator_core::{
    item::ItemId,
    plugin::{Effect, Outcome, Step},
    problem::Problem,
    remote::Reply,
};
use std::sync::mpsc::channel;

fn ran(ui: &Ui) -> Vec<String> {
    std::mem::take(&mut ui.plugin.ran.lock().unwrap())
}

pub fn enter(ui: &mut Ui) {
    ui.text("lantern");
    ui.keys("left enter");
    let effects = ui.effects();
    let [Effect::Launch { program, args, .. }] = effects.as_slice() else {
        panic!("one program: {effects:?}");
    };
    assert_eq!(program, "code");
    assert_eq!(
        args,
        &["/code/acorn/lantern/dark-paper"],
        "the worktree of the row"
    );
    assert!(!ui.visible());
    assert_eq!(ui.query(), "", "the next time starts fresh");
    ran(ui);
    let opened = ui
        .host
        .marked(&navgator_demo::id("acorn/lantern/dark-paper"))
        .opened;
    assert!(opened.is_some(), "it counts as opened");
}

pub fn menu(ui: &mut Ui) {
    ui.keys("cmd-k");
    assert_eq!(ui.above(), "menu");
    ui.shot("actions");
    ui.text("term");
    ui.keys("enter");
    assert_eq!(ui.above(), "nothing");
    assert!(matches!(
        ui.effects().as_slice(),
        [Effect::Terminal { program: None, .. }]
    ));
    ran(ui);
}

pub fn own_key(ui: &mut Ui) {
    ui.keys("cmd-j");
    assert_eq!(ran(ui), ["test moon-phase"]);
    ui.fresh();
    ui.with(|shell, window, cx| shell.start_named("dance", window, cx));
    assert!(ui.toast().contains("does not fit"), "{}", ui.toast());
}

pub fn failure(ui: &mut Ui) {
    ui.with(|shell, window, cx| shell.start_named("fail", window, cx));
    ui.settle();
    assert_eq!(ui.above(), "problem");
    ui.shot("problem");
    ran(ui);
    ui.keys("enter");
    assert_eq!(
        ran(ui),
        ["install moon-phase"],
        "enter takes the first way out"
    );
}

pub fn long_run(ui: &mut Ui) {
    ui.with(|shell, window, cx| shell.start_named("slow", window, cx));
    assert_eq!(ui.above(), "nothing", "short work shows nothing");
    ui.settle();
    assert_eq!(ui.above(), "progress");
    ui.shot("progress");
    ui.keys("escape");
    assert_eq!(ui.above(), "nothing");
    assert!(ui.visible());
    // The user went on. The failure comes as a message and breaks nothing.
    ui.text("lan");
    let sink = ui.plugin.waiting.lock().unwrap().pop().expect("it runs");
    ui.with(|shell, window, cx| {
        shell.command(navgator_core::command::Command::EditNote, window, cx)
    });
    sink.done(Err(Problem::new("The remote hung up")));
    ui.settle();
    assert_eq!(ui.above(), "form", "the open form stays");
    assert_eq!(ui.toast(), "The remote hung up");
    ran(ui);
}

pub fn stopped(ui: &mut Ui) {
    ui.with(|shell, window, cx| shell.start_named("slow", window, cx));
    ui.settle();
    ui.with(|shell, window, cx| shell.stop_shown(window, cx));
    let sink = ui.plugin.waiting.lock().unwrap().pop().expect("it runs");
    assert!(sink.cancel.is_cancelled());
    sink.put(Step::Finished(Outcome::default()));
    sink.done(Err(Problem::new("Stopped")));
    ui.settle();
    assert_eq!((ui.above(), ui.toast()), ("nothing", String::new()));
    ran(ui);
}

pub fn confirm(ui: &mut Ui) {
    ui.with(|shell, window, cx| shell.start_named("remove", window, cx));
    ui.settle();
    assert_eq!(ui.above(), "confirm");
    ui.shot("confirm");
    ui.keys("escape");
    assert!(ran(ui).is_empty(), "no is no");
    ui.with(|shell, window, cx| shell.start_named("remove", window, cx));
    ui.settle();
    ui.keys("enter");
    assert_eq!(ran(ui), ["remove moon-phase"]);
}

pub fn copy_and_page(ui: &mut Ui) {
    ui.keys("cmd-shift-c");
    assert!(ui.toast().contains("moon-phase"), "{}", ui.toast());
    ui.keys("right right cmd-o");
    let effects = ui.effects();
    assert_eq!(
        effects,
        [
            Effect::Copy("/code/acorn/tidepool/moon-phase".to_string()),
            // A worktree has the page of its repo.
            Effect::OpenUrl("https://github.com/acorn/tidepool".to_string()),
        ]
    );
}

pub fn pick(ui: &mut Ui) {
    let ask = |ui: &mut Ui| {
        let (send, wait) = channel();
        let request = Request::Pick {
            text: "kettle".to_string(),
            answer: Box::new(move |reply| send.send(reply).expect("the check waits")),
        };
        ui.with(|shell, window, cx| shell.request(request, window, cx));
        ui.settle();
        wait
    };
    let wait = ask(ui);
    ui.shot("pick");
    ui.keys("enter");
    assert_eq!(
        wait.recv(),
        Ok(Reply::Picked("/code/acorn/kettle".to_string()))
    );
    assert!(!ui.visible() && ui.effects().is_empty(), "nothing opens");
    let wait = ask(ui);
    ui.keys("escape escape");
    assert!(wait.recv().is_err(), "no choice, no answer");
}

pub fn open_from_outside(ui: &mut Ui) {
    let open = |ui: &mut Ui, id: ItemId| {
        let (send, wait) = channel();
        let request = Request::Open {
            id,
            answer: Box::new(move |reply| send.send(reply).expect("the check waits")),
        };
        ui.with(|shell, window, cx| shell.request(request, window, cx));
        ui.settle();
        wait.recv().expect("an answer")
    };
    assert_eq!(open(ui, navgator_demo::id("acorn/kettle")), Reply::Opened);
    assert_eq!(ran(ui), ["code kettle"]);
    assert!(matches!(open(ui, ItemId::new("x:y")), Reply::Failed(_)));
}

pub fn trouble(ui: &mut Ui) {
    *ui.plugin.trouble.lock().unwrap() =
        Some(Problem::new("GitHub is not signed in").because("gh auth status: no account"));
    ui.keys("cmd-r");
    ui.shot("trouble");
    let problems = ui
        .host
        .catalog()
        .sources
        .iter()
        .filter(|one| one.problem.is_some())
        .count();
    assert_eq!(problems, 1);
    assert!(
        ui.rows().iter().any(|row| row == "tidepool"),
        "the rest stays"
    );
    *ui.plugin.trouble.lock().unwrap() = None;
    ui.keys("cmd-r");
}

pub fn hand_over(ui: &mut Ui) {
    ui.text("kettle");
    ui.keys("cmd-j");
    assert_eq!(ui.above(), "form");
    ui.keys("enter");
    let ran = ran(ui);
    assert!(ran[1].contains("branch=feat/steam"), "{ran:?}");
}
