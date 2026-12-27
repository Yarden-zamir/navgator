use crate::Ui;
use navgator_app::shell::Overlay;
use navgator_core::{command::Command, config::FILE, plugin::Effect};

fn command(ui: &mut Ui, command: Command) {
    ui.with(|shell, window, cx| shell.command(command, window, cx));
    ui.settle();
}

fn create_problem(ui: &mut Ui) -> Option<String> {
    ui.with(|shell, _, _| match &shell.overlay {
        Some(Overlay::Create(sheet)) => sheet.problem.as_ref().map(|problem| problem.title.clone()),
        _ => None,
    })
}

pub fn action_form(ui: &mut Ui) {
    // Cmd+N opens the unified create sheet directly (no menu first).
    ui.keys("cmd-n");
    assert_eq!(ui.above(), "create");
    ui.plugin.ran.lock().unwrap().clear();
    ui.keys("enter");
    assert_eq!(ui.above(), "create", "a required field is empty");
    ui.text("lamp");
    ui.shot("create");
    ui.keys("down enter");
    let value = ui.with(|shell, _, cx| match &shell.overlay {
        Some(Overlay::Create(sheet)) => sheet.values(cx)["branch"].clone(),
        _ => panic!("the create sheet is open"),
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
    assert_eq!(
        create_problem(ui).as_deref(),
        Some("The branch taken is in use")
    );
    ui.shot("create-problem");
    ui.keys("cmd-a backspace");
    ui.text("feat/dusk");
    ui.keys("enter");
    assert_eq!(ui.above(), "nothing");
    let ran = ui.plugin.ran.lock().unwrap().pop().expect("it ran");
    assert!(ran.contains("branch=feat/dusk"), "{ran}");
    assert_eq!(ui.selected(), "  dark-paper", "the result is selected");
    assert!(ui.visible(), "and the panel stays to show it");
    assert!(
        ui.toast().contains("Open in the editor"),
        "offers the first action with Enter: {}",
        ui.toast()
    );
    // Pressing Enter immediately runs the new item's first action.
    ui.keys("enter");
    assert!(
        matches!(ui.effects().as_slice(), [Effect::Launch { program, .. }] if program == "code"),
        "Enter ran the first action on the newly created item"
    );
}

pub fn create_smart_and_tab(ui: &mut Ui) {
    ui.keys("cmd-n");
    assert_eq!(ui.above(), "create");
    let active_id = |ui: &mut Ui| {
        ui.with(|shell, _, _| match &shell.overlay {
            Some(Overlay::Create(sheet)) => sheet.action.id.clone(),
            _ => String::new(),
        })
    };
    let smart_text = |ui: &mut Ui| {
        ui.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Create(sheet)) => sheet.fields.all[0].text(cx),
            _ => String::new(),
        })
    };
    let outlook = |ui: &mut Ui| {
        ui.with(|shell, _, _| match &shell.overlay {
            Some(Overlay::Create(sheet)) => sheet.outlook.result.clone(),
            _ => String::new(),
        })
    };
    assert_eq!(active_id(ui), "worktree", "best guess for a repo");

    // Typing a GitHub URL auto-selects Clone and shows its resulting path.
    ui.text("https://github.com/acorn/tidepool");
    assert_eq!(active_id(ui), "clone");
    assert_eq!(outlook(ui), "/code/tidepool");
    ui.shot("create-url");

    // Clear and type a plain name, then Tab switches kinds without losing text.
    ui.keys("cmd-a backspace");
    ui.text("my-tool");
    let before = active_id(ui);
    ui.keys("tab");
    let after = active_id(ui);
    assert_ne!(before, after, "Tab switches creator kind");
    assert_eq!(
        smart_text(ui),
        "my-tool",
        "Tab changes nothing the user typed"
    );
    // Tab to Scratch folder and check live outlook.
    while active_id(ui) != "scratch" {
        ui.keys("tab");
    }
    assert_eq!(smart_text(ui), "my-tool");
    assert_eq!(outlook(ui), "/scratch/my-tool");
    ui.keys("escape");
    assert_eq!(ui.above(), "nothing");
}

pub fn dependent_field(ui: &mut Ui) {
    ui.keys("cmd-n");
    let shown = |ui: &mut Ui| {
        ui.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Create(sheet)) => (1..sheet.fields.all.len())
                .filter(|&at| sheet.fields.shows(at, cx))
                .count(),
            _ => 0,
        })
    };
    assert_eq!(shown(ui), 1, "Start from is the one secondary field");
    // Move past suggestions (none after typing a branch with no matches) to secondary field.
    ui.text("y");
    ui.keys("down right");
    assert_eq!(shown(ui), 2, "the remote field appears now");
    ui.keys("down");
    ui.text("x");
    let values = ui.with(|shell, _, cx| match &shell.overlay {
        Some(Overlay::Create(sheet)) => sheet.values(cx),
        _ => panic!("the create sheet is open"),
    });
    assert_eq!(
        (values["branch"].as_str(), values["remote"].as_str()),
        ("y", "originx")
    );
}

/// Which field of the create sheet has the keyboard.
fn at(ui: &mut Ui) -> usize {
    ui.with(|shell, _, _| match &shell.overlay {
        Some(Overlay::Create(sheet)) => sheet.fields.active,
        _ => panic!("the create sheet is open"),
    })
}

pub fn past_the_suggestions(ui: &mut Ui) {
    ui.keys("cmd-n");
    ui.keys("down");
    let picked = |ui: &mut Ui| {
        ui.with(|shell, _, _| match &shell.overlay {
            Some(Overlay::Create(sheet)) => sheet.fields.suggestions.picked,
            _ => None,
        })
    };
    assert_eq!((at(ui), picked(ui)), (0, Some(0)));
    // There are three; behind the last one is the next field.
    ui.keys("down down");
    assert_eq!((at(ui), picked(ui)), (0, Some(2)));
    ui.shot("create-suggestions");
    ui.keys("down");
    assert_eq!((at(ui), picked(ui)), (1, None));
    let kind = |ui: &mut Ui| {
        ui.with(|shell, _, _| match &shell.overlay {
            Some(Overlay::Create(sheet)) => sheet.action.id.clone(),
            _ => String::new(),
        })
    };
    let before = kind(ui);
    ui.keys("tab");
    assert_eq!(
        (at(ui), kind(ui)),
        (0, before.clone()),
        "only the first field switches"
    );
    // Up from the text is the last field, and then the text again.
    ui.keys("up down");
    assert_eq!(at(ui), 0);
    ui.keys("tab");
    assert_ne!(kind(ui), before);
}

pub fn a_kind_remembers(ui: &mut Ui) {
    ui.keys("cmd-n");
    ui.text("y");
    let remote = |ui: &mut Ui| {
        ui.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Create(sheet)) => sheet.values(cx).get("from").cloned(),
            _ => None,
        })
    };
    ui.keys("down right up tab");
    assert_eq!(remote(ui), None, "another kind has other fields");
    ui.keys("shift-tab");
    assert_eq!(remote(ui).as_deref(), Some("remote"));
}

pub fn marks(ui: &mut Ui) {
    ui.text("kettle");
    // Inline tag editing: add a new tag, test Esc puts back, then save.
    ui.keys("ctrl-t");
    assert_eq!(ui.above(), "nothing", "tags edit inline, not in a modal");
    ui.text("cancelled");
    ui.keys("escape");
    let entry = |ui: &Ui| {
        let catalog = ui.host.catalog();
        catalog
            .get(&navgator_demo::id("acorn/kettle"))
            .expect("it is there")
            .clone()
    };
    assert_eq!(entry(ui).item.tags, ["mac"], "Esc puts back");

    ui.keys("ctrl-t");
    // Complete a known tag via Tab, then add a new tag "tea" and save.
    ui.text("r");
    ui.keys("tab");
    ui.text("tea");
    ui.shot("inline-tags");
    ui.keys("enter");
    assert!(entry(ui).item.tags.contains(&"tea".to_string()));
    assert!(entry(ui).item.tags.len() >= 2);

    // Remove the last tag with Backspace on empty input.
    let before_len = entry(ui).item.tags.len();
    ui.keys("ctrl-t backspace enter");
    assert_eq!(entry(ui).item.tags.len(), before_len - 1);

    // Inline note editing: Esc puts back, Enter saves.
    ui.keys("cmd-shift-n");
    assert_eq!(ui.above(), "nothing", "note edits inline");
    ui.text("discard me");
    ui.keys("escape");
    assert_eq!(entry(ui).note, None, "Esc puts back note");

    ui.keys("cmd-shift-n");
    ui.text("boil first");
    ui.shot("inline-note");
    ui.keys("enter");
    assert_eq!(entry(ui).note.as_deref(), Some("boil first"));

    // Inline rename in the row (F2): Esc puts back, Enter saves, empty restores.
    ui.keys("f2");
    assert_eq!(ui.above(), "nothing", "rename edits inline in the row");
    ui.keys("cmd-a backspace");
    ui.text("Nope");
    ui.keys("escape");
    assert_eq!(entry(ui).item.name, "kettle", "Esc puts back name");

    ui.keys("f2 cmd-a backspace");
    ui.text("Teapot");
    ui.shot("inline-rename");
    ui.keys("enter");
    assert_eq!(entry(ui).item.name, "Teapot");
    ui.keys("f2 cmd-a backspace enter");
    assert_eq!(
        entry(ui).item.name,
        "kettle",
        "empty brings its own name back"
    );
}

pub fn inline_edit_failed_save(_ui: &mut Ui) {
    use gpui::{px, size};
    use navgator_core::{
        host::Host,
        plugin::Plugin,
        problem::Problem,
        world::{Job, Place, World},
    };
    use navgator_demo::{Demo, Memory};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    struct FlakyWorld {
        inner: Memory,
        fail_user: AtomicBool,
    }
    impl World for FlakyWorld {
        fn now(&self) -> i64 {
            self.inner.now()
        }
        fn spawn(&self, urgent: bool, job: Job) {
            self.inner.spawn(urgent, job);
        }
        fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
            self.inner.read(place, name)
        }
        fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
            if place == Place::User && self.fail_user.load(Ordering::SeqCst) {
                return Err(Problem::new("Disk is read-only"));
            }
            self.inner.write(place, name, text)
        }
    }

    let world = Arc::new(FlakyWorld {
        inner: Memory::new(|job| job()).with(Place::Config, FILE, crate::demo::CONFIG),
        fail_user: AtomicBool::new(true),
    });
    let host = Host::start(world, vec![Arc::new(Demo::default()) as Arc<dyn Plugin>]);
    let mut ui = Ui::on(
        host,
        crate::demo::Handle::default(),
        size(px(1280.), px(800.)),
    );
    ui.text("kettle");
    ui.keys("f2 cmd-a backspace");
    ui.text("Unsaved Name");
    ui.keys("enter");
    // Failed save must keep the inline editor open with the user's text and show the error.
    let (still_open, kept_text, err) = ui.with(|shell, _, cx| {
        let list = shell.list.read(cx);
        match list.editing() {
            Some(edit) => (true, edit.text(cx), edit.problem.clone()),
            None => (false, String::new(), None),
        }
    });
    assert!(still_open, "failed save keeps inline editor open");
    assert_eq!(kept_text, "Unsaved Name", "failed save keeps the text");
    assert_eq!(err.as_deref(), Some("Disk is read-only"));
}

pub fn inline_under_row_positions(ui: &mut Ui) {
    use gpui::{px, size};
    use navgator_app::shell::PaneId;

    // 1. First row: tags & note directly under row 0.
    ui.keys("ctrl-t");
    assert!(ui.with(|shell, _, cx| shell.list.read(cx).editing().is_some()));
    ui.shot("inline-first-tags");
    ui.keys("escape cmd-shift-n");
    ui.shot("inline-first-note");
    ui.keys("escape");

    // 2. Middle row: tags directly under a middle row, pushing rows below down.
    ui.keys("down down down down down ctrl-t");
    ui.shot("inline-middle-tags");
    ui.keys("escape");

    // 3. Last row: jump to last item, open tags & note, fully scrolled into view.
    ui.keys("cmd-down ctrl-t");
    ui.shot("inline-last-tags");
    ui.keys("escape cmd-shift-n");
    ui.shot("inline-last-note");
    ui.keys("escape");

    // 4. Nested worktree: expand first repo, move to child worktree, open tags.
    ui.keys("cmd-up alt-right down ctrl-t");
    assert!(ui.selected().starts_with("  "), "on nested worktree");
    ui.shot("inline-nested-tags");
    ui.keys("escape");

    // 5. Triggering tag/note edit while preview is focused opens at the row in the list.
    ui.keys("tab");
    assert_eq!(ui.with(|shell, _, _| shell.pane), PaneId::Preview);
    command(ui, Command::EditTags);
    assert_eq!(ui.with(|shell, _, _| shell.pane), PaneId::List);
    assert!(ui.with(|shell, _, cx| shell.list.read(cx).editing().is_some()));
    ui.keys("escape");

    // 6. Compact dark (tokyo-night) and roomy light (quiet) on a shorter window
    //    so last-row scrolling is exercised, plus create sheet button & keycaps.
    for (label, theme, mode, density) in [
        ("compact-dark", "tokyo-night", "dark", "compact"),
        ("roomy-light", "quiet", "light", "roomy"),
    ] {
        let cfg = format!(
            "[look]\ntheme = \"{theme}\"\nmode = \"{mode}\"\ndensity = \"{density}\"\n{}",
            crate::demo::CONFIG
        );
        let mut alt = Ui::open(&cfg, size(px(1280.), px(560.)));
        alt.keys("cmd-n");
        alt.picture(&format!("round2-{label}-create"));
        alt.keys("escape alt-right down ctrl-t");
        alt.picture(&format!("round2-{label}-nested-tags"));
        alt.keys("escape cmd-down ctrl-t");
        alt.picture(&format!("round2-{label}-last-tags"));
        alt.keys("escape cmd-shift-n");
        alt.picture(&format!("round2-{label}-last-note"));
    }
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
