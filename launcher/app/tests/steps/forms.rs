use crate::{demo, Ui};
use gpui::{px, size};
use navgator_core::{
    command::Command,
    config::FILE,
    host::Host,
    plugin::Effect,
    problem::Problem,
    world::{Job, Place, World},
};
use navgator_demo::{id, Demo, Memory};
use navgator_panel::shell::PaneId;
use std::sync::Arc;

fn kind(ui: &mut Ui) -> String {
    ui.form(|form, _| form.job.action.id.clone())
}

/// What the field with this key has.
fn value(ui: &mut Ui, key: &str) -> Option<String> {
    ui.form(|form, cx| form.fields.values(cx).remove(key))
}

pub fn action_form(ui: &mut Ui) {
    ui.keys("cmd-n");
    ui.keys("enter");
    assert_eq!(ui.above(), "create", "a required field is empty");
    ui.text("lamp");
    ui.shot("create");
    ui.keys("down enter");
    assert_eq!(value(ui, "branch").as_deref(), Some("feat/lamps"), "the suggestion");
    let again = |ui: &mut Ui, text: &str| {
        ui.keys("cmd-a backspace");
        ui.text(text);
        ui.keys("enter");
    };
    again(ui, "a b");
    assert!(ui.ran().is_empty(), "the outlook says it is wrong");
    again(ui, "taken");
    let problem = ui.form(|form, _| form.problem.as_ref().map(|problem| problem.title.clone()));
    assert_eq!(problem.as_deref(), Some("The branch taken is in use"));
    ui.shot("create-problem");
    ui.ran();
    again(ui, "feat/dusk");
    assert_eq!(ui.above(), "nothing");
    let ran = ui.ran();
    assert!(ran[0].contains("branch=feat/dusk"), "{ran:?}");
    assert_eq!(ui.selected(), "  dark-paper", "the result is selected");
    assert!(ui.visible(), "and the panel stays to show it");
    assert!(ui.toast().contains("Open in the editor"), "what Enter does: {}", ui.toast());
    ui.keys("enter");
    assert_eq!(ui.ran(), ["code dark-paper"]);
}

/// The dialog of the run takes the place of the form, and a failure brings the
/// form back as it was.
pub fn slow_failure(ui: &mut Ui) {
    ui.keys("cmd-n");
    ui.text("later");
    ui.keys("down right enter");
    assert_eq!(ui.above(), "progress");
    let sink = ui.plugin.waiting.lock().unwrap().pop().expect("it runs");
    sink.done(Err(Problem::new("No network")));
    ui.settle();
    assert_eq!(ui.above(), "create");
    let from = value(ui, "from");
    assert_eq!((value(ui, "branch").as_deref(), from.as_deref()), (Some("later"), Some("remote")));
}

pub fn smart_input(ui: &mut Ui) {
    let outlook = |ui: &mut Ui| ui.form(|form, _| form.outlook.result.clone());
    ui.keys("cmd-n");
    assert_eq!(kind(ui), "worktree", "best guess for a repo");
    ui.text("https://github.com/acorn/tidepool");
    assert_eq!((kind(ui).as_str(), outlook(ui).as_str()), ("clone", "/code/tidepool"));
    ui.shot("create-url");
    // The key of the tabs goes through the kinds and changes nothing that the user typed.
    ui.keys("cmd-a backspace");
    ui.text("my-tool");
    while kind(ui) != "scratch" {
        ui.keys("ctrl-tab");
    }
    assert_eq!(ui.form(|form, cx| form.fields.all[0].text(cx)), "my-tool");
    assert_eq!(outlook(ui), "/scratch/my-tool");
    ui.keys("escape");
    assert_eq!(ui.above(), "nothing");
}

pub fn dependent_field(ui: &mut Ui) {
    let shown = |ui: &mut Ui| {
        ui.form(|form, cx| {
            (0..form.fields.all.len()).filter(|&at| form.fields.shows(at, cx)).count()
        })
    };
    ui.keys("cmd-n");
    assert_eq!(shown(ui), 2);
    ui.text("y");
    ui.keys("down right");
    assert_eq!(shown(ui), 3, "the remote field appears now");
    ui.keys("down");
    ui.text("x");
    assert_eq!(value(ui, "branch").as_deref(), Some("y"));
    assert_eq!(value(ui, "remote").as_deref(), Some("originx"));
    // Each kind keeps what the user said.
    ui.keys("up up ctrl-tab");
    assert_eq!(value(ui, "from"), None, "another kind has other fields");
    ui.keys("ctrl-shift-tab");
    assert_eq!(value(ui, "from").as_deref(), Some("remote"));
}

pub fn past_the_suggestions(ui: &mut Ui) {
    let at = |ui: &mut Ui| ui.form(|form, _| (form.fields.active, form.fields.suggestions.picked));
    ui.keys("cmd-n");
    ui.keys("down");
    assert_eq!(at(ui), (0, Some(0)));
    // There are three; behind the last one is the next field.
    ui.keys("down down");
    assert_eq!(at(ui), (0, Some(2)));
    ui.shot("create-suggestions");
    ui.keys("down");
    assert_eq!(at(ui), (1, None));
    let before = kind(ui);
    ui.keys("tab");
    assert_eq!((at(ui).0, kind(ui)), (0, before.clone()), "Tab never leaves the kind");
    ui.keys("tab");
    assert_eq!((at(ui).0, kind(ui)), (1, before.clone()), "and always the field");
    ui.keys("shift-tab");
    // Up from the text is the last field, and then the text again.
    ui.keys("up down");
    assert_eq!(at(ui).0, 0);
    ui.keys("ctrl-tab");
    assert_ne!(kind(ui), before);
}

/// Tags, the note and the name are edited in the row. Esc puts them back.
pub fn marks(ui: &mut Ui) {
    let kettle = id("acorn/kettle");
    let now = |ui: &Ui| {
        let entry = ui.host.catalog().get(&kettle).expect("it is there").clone();
        (entry.item.tags.clone(), entry.note.clone(), entry.item.name.clone())
    };
    ui.text("kettle");
    let before = now(ui);
    for key in ["ctrl-t", "cmd-shift-n", "f2"] {
        ui.keys(key);
        assert!(ui.editing() && ui.above() == "nothing");
        ui.text("nope");
        ui.keys("escape");
        assert_eq!(now(ui), before, "{key}");
    }
    // Tab completes a known tag, and the text after it is a new one.
    ui.keys("ctrl-t");
    ui.text("r");
    ui.keys("tab");
    ui.text("tea");
    ui.shot("inline-tags");
    ui.keys("enter");
    let tags = now(ui).0;
    assert!(tags.len() == 3 && tags[2] == "tea", "{tags:?}");
    ui.keys("ctrl-t backspace enter");
    assert_eq!(now(ui).0, tags[..2]);

    ui.keys("cmd-shift-n");
    ui.text("boil first");
    ui.shot("inline-note");
    ui.keys("enter");
    assert_eq!(now(ui).1.as_deref(), Some("boil first"));

    ui.keys("f2 cmd-a backspace");
    ui.text("Teapot");
    ui.shot("inline-rename");
    ui.keys("enter");
    assert_eq!(now(ui).2, "Teapot");
    ui.keys("f2 cmd-a backspace enter");
    assert_eq!(now(ui).2, "kettle", "empty brings its own name back");
}

/// A disk that takes nothing of the user.
struct ReadOnly(Memory);

impl World for ReadOnly {
    fn now(&self) -> i64 {
        self.0.now()
    }

    fn spawn(&self, urgent: bool, job: Job) {
        self.0.spawn(urgent, job);
    }

    fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
        self.0.read(place, name)
    }

    fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
        match place {
            Place::User => Err(Problem::new("Disk is read-only")),
            _ => self.0.write(place, name, text),
        }
    }
}

pub fn failed_save(_: &mut Ui) {
    let world = Memory::new(|job| job()).of(&navgator_product::PRODUCT).with(
        Place::Config,
        FILE,
        demo::CONFIG,
    );
    let host = Host::start(Arc::new(ReadOnly(world)), vec![Arc::new(Demo::default())]);
    let mut ui = Ui::on(host, demo::Handle::default(), size(px(1280.), px(800.)));
    ui.keys("f2 cmd-a backspace");
    ui.text("Unsaved Name");
    ui.keys("enter");
    let kept = ui.with(|shell, _, cx| {
        let edit = shell.list.read(cx).editing().expect("the field stays open");
        (edit.text(cx), edit.problem.clone())
    });
    assert_eq!(kept, ("Unsaved Name".to_string(), Some("Disk is read-only".into())));
}

/// The fields stand below their row and in sight, wherever that is.
pub fn below_the_row(ui: &mut Ui) {
    for (keys, name) in [
        ("ctrl-t", "first-tags"),
        ("cmd-shift-n", "first-note"),
        ("down down down down down ctrl-t", "middle-tags"),
        ("cmd-down ctrl-t", "last-tags"),
        ("cmd-shift-n", "last-note"),
        ("cmd-up right down ctrl-t", "nested-tags"),
    ] {
        ui.keys(keys);
        ui.shot(&format!("inline-{name}"));
        ui.keys("escape");
    }
    assert!(ui.selected().starts_with("  "), "on a worktree");
    // From the preview, the keyboard comes along.
    ui.keys("tab");
    ui.command(Command::EditTags);
    assert!(ui.pane() == PaneId::List && ui.editing());

    // On a shorter window the last row has to scroll.
    for (label, look) in [
        ("compact-dark", "theme = \"tokyo-night\"\nmode = \"dark\"\ndensity = \"compact\""),
        ("roomy-light", "theme = \"quiet\"\nmode = \"light\"\ndensity = \"roomy\""),
    ] {
        let config = format!("[look]\n{look}\n{}", demo::CONFIG);
        let mut low = Ui::open(&config, size(px(1280.), px(560.)));
        for (keys, name) in [
            ("cmd-n", "create"),
            ("escape right down ctrl-t", "nested-tags"),
            ("escape cmd-down ctrl-t", "last-tags"),
            ("escape cmd-shift-n", "last-note"),
        ] {
            low.keys(keys);
            low.picture(&format!("round2-{label}-{name}"));
        }
    }
}

pub fn hide(ui: &mut Ui) {
    let shows = |ui: &mut Ui| ui.rows().iter().any(|row| row == "gravel");
    for hides in [true, false] {
        ui.text("gravel");
        ui.command(Command::Hide);
        assert_eq!(ui.toast().contains("hidden"), hides);
        assert_eq!(ui.selected(), "gravel", "a search finds it");
        ui.keys("escape");
        assert_eq!(shows(ui), !hides);
    }
    assert!(ui.effects().iter().all(|effect| !matches!(effect, Effect::Launch { .. })));
}

/// A choice shows the keyboard as plainly as a text does.
pub fn shows_the_keyboard(ui: &mut Ui) {
    ui.start("worktree");
    ui.keys("tab right");
    let choice = ui.image();
    ui.keys("tab");
    let text = ui.image();
    let changed = choice.pixels().zip(text.pixels()).filter(|(a, b)| a != b).count();
    assert!(changed > 60_000, "the light goes from one field to the other: {changed}");
}

/// Each way out of a dialog, and each tool of a menu, without the mouse.
pub fn every_button(ui: &mut Ui) {
    let stop = |ui: &mut Ui| ui.with(|shell, _, _| shell.stop);
    ui.start("fail");
    ui.ran();
    ui.keys("tab");
    assert_eq!(stop(ui), 1, "the second way out");
    ui.shot("problem-second");
    ui.keys("space");
    assert!(ui.ran()[0].starts_with("fail"), "it tries again");
    ui.keys("shift-tab shift-tab right left escape");

    // The tools of an action are stops between two rows.
    ui.keys("cmd-k tab");
    assert_eq!(ui.menu(|menu, _| (menu.at, menu.tool)), (0, Some(0)));
    ui.shot("actions-tool");
    ui.keys("enter");
    assert_eq!(ui.above(), "record", "a key for it in every app");
    ui.keys("escape");
    ui.fresh();
    ui.keys("cmd-k tab tab tab");
    assert_eq!(ui.menu(|menu, _| (menu.at, menu.tool)), (1, None));
    ui.keys("shift-tab");
    assert_eq!(ui.menu(|menu, _| (menu.at, menu.tool)), (0, Some(1)));
    ui.keys("down alt-up");
    let first = ui.menu(|menu, _| menu.choices[0].row.label.to_string());
    assert_eq!(first, "Open a terminal", "it moved up");
    ui.keys("end");
    let (at, count) = ui.menu(|menu, _| (menu.at, menu.shown.len()));
    assert_eq!(at + 1, count);
    ui.keys("home");
    assert_eq!(ui.menu(|menu, _| menu.at), 0);

    // Light and dark are the second stop of the themes, and Tab comes back.
    ui.fresh();
    ui.keys("cmd-t tab right");
    assert_eq!(ui.host.config().look.mode, navgator_core::config::Mode::Light);
    ui.keys("shift-tab");
    assert_eq!((stop(ui), ui.above()), (0, "themes"));
}
