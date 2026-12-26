use crate::Ui;
use navgator_app::shell::Overlay;
use navgator_core::{command::Command, config::FILE, world::Place};

fn command(ui: &mut Ui, command: Command) {
    ui.with(|shell, window, cx| shell.command(command, window, cx));
    ui.settle();
}

fn problem(ui: &mut Ui) -> Option<String> {
    ui.with(|shell, _, _| match &shell.overlay {
        Some(Overlay::Form(form)) => form.problem.as_ref().map(|problem| problem.title.clone()),
        _ => None,
    })
}

pub fn action_form(ui: &mut Ui) {
    ui.keys("cmd-n enter");
    assert_eq!(ui.above(), "form");
    ui.plugin.ran.lock().unwrap().clear();
    ui.keys("enter");
    assert_eq!(ui.above(), "form", "a required field is empty");
    ui.text("lamp");
    ui.shot("form");
    ui.keys("down enter");
    let value = ui.with(|shell, _, cx| match &shell.overlay {
        Some(Overlay::Form(form)) => form.values(cx)["branch"].clone(),
        _ => panic!("the form is open"),
    });
    assert_eq!(value, "feat/lamps", "the suggestion went into the field");
    ui.keys("cmd-a backspace");
    ui.text("a b");
    ui.keys("enter");
    assert!(
        ui.plugin.ran.lock().unwrap().is_empty(),
        "the outlook says it is wrong"
    );
    ui.keys("cmd-a backspace");
    ui.text("taken");
    ui.keys("enter");
    assert_eq!(problem(ui).as_deref(), Some("The branch taken is in use"));
    ui.shot("form-problem");
    ui.keys("cmd-a backspace");
    ui.text("feat/dusk");
    ui.keys("enter");
    assert_eq!(ui.above(), "nothing");
    let ran = ui.plugin.ran.lock().unwrap().pop().expect("it ran");
    assert!(ran.contains("branch=feat/dusk"), "{ran}");
    assert_eq!(ui.selected(), "  dark-paper", "the result is selected");
    assert!(ui.visible(), "and the panel stays to show it");
}

pub fn dependent_field(ui: &mut Ui) {
    ui.keys("cmd-n enter");
    let shown = |ui: &mut Ui| {
        ui.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Form(form)) => (0..form.fields.len())
                .filter(|&at| form.shows(at, cx))
                .count(),
            _ => 0,
        })
    };
    assert_eq!(shown(ui), 2);
    ui.keys("tab right");
    assert_eq!(shown(ui), 3, "the remote matters now");
    ui.keys("tab");
    ui.text("x");
    ui.keys("shift-tab shift-tab");
    ui.text("y");
    let values = ui.with(|shell, _, cx| match &shell.overlay {
        Some(Overlay::Form(form)) => form.values(cx),
        _ => panic!("the form is open"),
    });
    assert_eq!(
        (values["branch"].as_str(), values["remote"].as_str()),
        ("y", "originx")
    );
}

pub fn marks(ui: &mut Ui) {
    ui.text("kettle");
    ui.keys("ctrl-t");
    ui.text(" tea tea");
    ui.shot("tags");
    ui.keys("enter");
    let entry = |ui: &Ui| {
        let catalog = ui.host.catalog();
        catalog
            .get(&navgator_demo::id("acorn/kettle"))
            .expect("it is there")
            .clone()
    };
    assert_eq!(entry(ui).item.tags, ["mac", "tea"]);
    ui.keys("cmd-shift-n");
    ui.text("boil first");
    ui.keys("enter");
    assert_eq!(entry(ui).note.as_deref(), Some("boil first"));
    ui.shot("note");
    ui.keys("f2");
    ui.text("Teapot");
    ui.keys("enter");
    assert_eq!(entry(ui).item.name, "Teapot");
    ui.keys("f2 cmd-a backspace enter");
    assert_eq!(
        entry(ui).item.name,
        "kettle",
        "empty brings its own name back"
    );
}

pub fn hide(ui: &mut Ui) {
    ui.text("gravel");
    command(ui, Command::Hide);
    assert!(ui.toast().contains("hidden"));
    assert_eq!(ui.selected(), "gravel", "a search still finds it");
    ui.fresh();
    assert!(!ui.rows().iter().any(|row| row == "gravel"));
    ui.text("gravel");
    command(ui, Command::Hide);
    ui.fresh();
    assert!(ui.rows().iter().any(|row| row == "gravel"));
}

pub fn source(ui: &mut Ui) {
    command(ui, Command::Sources);
    ui.text("hands");
    ui.keys("enter");
    ui.shot("source-form");
    ui.text("~/reef");
    ui.keys("tab");
    ui.text("3");
    ui.keys("enter");
    assert_eq!(ui.above(), "nothing");
    let text = ui
        .host
        .world()
        .read(Place::Config, FILE)
        .expect("readable")
        .expect("a config");
    assert!(text.starts_with("# The config of the UI checks"), "{text}");
    let config = ui.host.config();
    let source = config.sources.last().expect("a source");
    assert_eq!(source.options["path"], "~/reef");
    assert_eq!(source.options["depth"], 3, "a number stays a number");
}
