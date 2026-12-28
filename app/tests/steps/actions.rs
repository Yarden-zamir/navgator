use crate::Ui;
use navgator_app::shell::{settings::Editor, Overlay, Request, Section};
use navgator_core::{
    config::FILE,
    item::ItemId,
    plugin::{Action, Effect, Outcome, Step},
    problem::Problem,
    remote::Reply,
    world::Place,
};
use std::sync::mpsc::{channel, TryRecvError};

pub fn ran(ui: &Ui) -> Vec<String> {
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
    assert_eq!(ui.above(), "actions");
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

fn editor<R>(ui: &mut Ui, read: impl FnOnce(&Editor) -> R) -> R {
    ui.with(|shell, _, cx| match &shell.overlay {
        Some(Overlay::Actions(menu)) => {
            read(menu.editor.as_ref().expect("the editor is open").read(cx))
        }
        _ => panic!("the action menu is open"),
    })
}

/// The field with the keyboard.
fn field(ui: &mut Ui) -> String {
    editor(ui, |editor| {
        let field = editor.fields.field().expect("a field");
        field.plan.key.clone()
    })
}

fn problem(ui: &mut Ui) -> String {
    editor(ui, |editor| {
        let problem = editor.problem.as_ref();
        problem.map(|one| one.title.clone()).unwrap_or_default()
    })
}

fn keys(ui: &mut Ui) -> Vec<String> {
    editor(ui, |editor| {
        let mut fields = editor.fields.all.iter();
        let keys = fields.find(|one| one.plan.key == "#keys").expect("keys");
        let all = keys.value.as_array().into_iter().flatten();
        all.filter_map(|key| key.as_str().map(str::to_string))
            .collect()
    })
}

/// The editor of the menu and that of the settings change one thing and leave
/// the rest, also what no field shows as it stands in the file.
pub fn editors_keep_the_rest(ui: &mut Ui) {
    let entry = r#"[[actions]]
id = "deploy"
label = "Deploy"
run = ["sh", "-c", "echo 'a  b' \"$1\"", "{path}"]
terminal = false
confirm = "Really?"
folder = "/tmp"
rank = 7
"#;
    let config = format!("{}\n{entry}", crate::demo::CONFIG);
    for in_settings in [false, true] {
        ui.fresh();
        ui.host.write_config(&config).expect("valid");
        ui.settle();
        if in_settings {
            ui.with(|shell, window, cx| shell.open_settings(Section::Actions, window, cx));
            ui.settle();
            ui.keys("enter");
        } else {
            ui.keys("cmd-k");
            ui.text("deploy");
            ui.keys("cmd-e");
        }
        ui.text(" it");
        ui.keys("enter");
        let text = ui.host.world().read(Place::Config, FILE);
        let text = text.expect("readable").expect("a config");
        assert_eq!(text, config.replace("\"Deploy\"", "\"Deploy it\""));

        // An address in place of the program takes what belonged to it along.
        ui.keys(if in_settings { "enter" } else { "cmd-e" });
        ui.keys("tab right tab");
        ui.text("https://x.dev/{name}");
        ui.keys("enter");
        let action = ui.host.config().actions[0].clone();
        assert_eq!(action.open.as_deref(), Some("https://x.dev/{name}"));
        assert!(action.run.is_empty() && action.folder.is_none());
        assert_eq!(action.confirm.as_deref(), Some("Really?"));

        // Without the action, its key does nothing.
        ui.host
            .set_config("keys.f5", &"deploy".into())
            .expect("valid");
        ui.settle();
        if in_settings {
            ui.keys("cmd-backspace");
        } else {
            ui.keys("cmd-e");
            ui.with(|shell, _, cx| match &shell.overlay {
                Some(Overlay::Actions(menu)) => {
                    let editor = menu.editor.clone().expect("the editor");
                    editor.update(cx, |editor, cx| editor.remove(cx));
                }
                _ => panic!("the menu is open"),
            });
            ui.settle();
        }
        let config = ui.host.config();
        assert!(config.actions.is_empty() && !config.keys.contains_key("f5"));
    }
    ui.host.write_config(crate::demo::CONFIG).expect("valid");
    ui.settle();
}

pub fn action_editor_and_plugins(ui: &mut Ui) {
    ui.keys("cmd-k");
    assert_eq!(ui.above(), "actions");
    // Open "+ Add an action" (filter by "add" and press Enter).
    ui.text("add");
    ui.keys("enter");
    let editing = |ui: &mut Ui| {
        ui.with(|shell, _, _| match &shell.overlay {
            Some(Overlay::Actions(menu)) => menu.editor.is_some(),
            _ => false,
        })
    };
    assert!(editing(ui), "editor opens inside the action menu");
    ui.text("Open Docs");
    ui.keys("tab tab");
    ui.text("echo {pa");
    ui.shot("action-editor-values");
    ui.keys("down enter");
    // Tab reaches everything: past the terminal and the search to the keys.
    ui.keys("tab tab tab");
    assert_eq!(field(ui), "#keys");
    ui.keys("enter t");
    assert!(problem(ui).contains("types text"), "{}", problem(ui));
    ui.keys("space enter");
    assert!(problem(ui).contains("chooses"), "{}", problem(ui));
    // Of a key that is taken, the user sees both sides first.
    ui.keys("enter cmd-k");
    ui.shot("action-editor-taken");
    ui.keys("escape");
    assert!(editing(ui), "no to the question is no to nothing else");
    assert_eq!(keys(ui), Vec::<String>::new());
    ui.keys("enter cmd-k enter enter cmd-shift-y");
    assert_eq!(keys(ui), ["cmd+k", "cmd+shift+y"]);
    ui.keys("backspace enter cmd-shift-y tab");
    assert_eq!(field(ui), "icon");
    ui.shot("action-editor");
    // The third sign, by its place.
    ui.keys("down right right enter");
    // Try it runs once for the selected item without closing the editor.
    ui.keys("shift-tab shift-tab shift-tab shift-tab shift-tab shift-tab shift-tab");
    assert_eq!(field(ui), "#try");
    ui.keys("enter");
    assert!(editing(ui), "Try it keeps the editor open");
    assert!(matches!(
        ui.effects().as_slice(),
        [Effect::Launch { program, args, .. }] if program == "echo" && args[0].contains("moon-phase")
    ));
    ui.keys("tab");
    // Save writes to config (including recorded key) and returns to the action menu.
    ui.keys("enter");
    assert!(!editing(ui));
    assert_eq!(ui.above(), "actions");
    assert!(
        ui.host
            .config()
            .actions
            .iter()
            .any(|action| action.label == "Open Docs"),
        "saved to config"
    );
    assert_eq!(
        ui.host.config().keys.get("cmd+shift+y").map(String::as_str),
        Some("open-docs"),
        "recorded shortcut saved to [keys]"
    );
    // Cmd+E on the new user action opens it back in the editor.
    ui.keys("cmd-e");
    assert!(editing(ui), "Cmd+E edits a user action");
    ui.keys("escape");
    assert!(!editing(ui));

    // Plugin action hide & move up persist to action_overrides in config.
    let first_plugin = ui.with(|shell, _, _| {
        shell
            .actions
            .iter()
            .find(|a| a.plugin == "hands")
            .cloned()
            .expect("a plugin action")
    });
    let second_plugin = ui.with(|shell, _, _| {
        shell
            .actions
            .iter()
            .filter(|a| a.plugin == "hands")
            .nth(1)
            .cloned()
            .expect("second plugin action")
    });
    ui.with(|shell, window, cx| shell.move_plugin_action_up(&second_plugin, window, cx));
    ui.settle();
    assert!(
        ui.host
            .config()
            .action_override(&second_plugin.plugin, &second_plugin.id)
            .and_then(|ov| ov.rank)
            .is_some(),
        "move up writes rank override"
    );
    ui.with(|shell, window, cx| shell.toggle_hide_plugin_action(&first_plugin, true, window, cx));
    ui.settle();
    assert!(
        ui.host
            .config()
            .action_override(&first_plugin.plugin, &first_plugin.id)
            .is_some_and(|ov| ov.hide),
        "hide writes hide override"
    );
    assert_eq!(
        ui.host.config().keys.get("cmd+k").map(String::as_str),
        Some("open-docs"),
        "taken after the question"
    );
    ui.shot("actions-customized");
    // Delete the user action we created and restore config for subsequent steps.
    ui.keys("escape");
    ui.host
        .write_config(crate::demo::CONFIG)
        .expect("restore config");
    ui.settle();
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
    let still_editing = ui.with(|shell, _, cx| shell.list.read(cx).editing().is_some());
    assert!(still_editing, "the inline edit stays open");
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
    ui.keys("alt-right alt-right cmd-o");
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

pub fn make(ui: &mut Ui) {
    let ask = |ui: &mut Ui, text: &str, near: &str| {
        let (send, wait) = channel();
        let request = Request::Make {
            text: text.to_string(),
            near: Some(near.to_string()),
            answer: Box::new(move |reply| send.send(reply).expect("the check waits")),
        };
        ui.with(|shell, window, cx| shell.request(request, window, cx));
        ui.settle();
        assert_eq!(ui.above(), "create");
        wait
    };
    let sheet = |ui: &mut Ui| {
        ui.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Create(sheet)) => (
                sheet.item.as_ref().map(|item| item.name.clone()),
                sheet.action.id.clone(),
                sheet.fields.all[0].text(cx),
            ),
            _ => panic!("the sheet shows"),
        })
    };
    let to = |ui: &mut Ui, kind: &str| {
        while sheet(ui).1 != kind {
            ui.keys("tab");
        }
    };
    let made = |path: &str| Ok(Reply::Made(path.to_string()));

    // The shell goes there, so nothing opens. It need not be in the lists yet.
    let wait = ask(ui, "tide-map", "/code/acorn/kettle/src");
    ui.shot("make");
    let (near, _, text) = sheet(ui);
    assert_eq!(
        (near.as_deref(), text.as_str()),
        (Some("kettle"), "tide-map")
    );
    to(ui, "scratch");
    ui.keys("enter");
    assert_eq!(wait.try_recv(), made("/scratch/tide-map"));
    assert!(!ui.visible() && ui.effects().is_empty(), "nothing opens");
    assert_eq!(ui.above(), "nothing");

    // A folder that is no project: the selected one has nothing to do with it.
    let wait = ask(ui, "", "/somewhere/else");
    assert_eq!(sheet(ui).0, None);
    // A failure can be mended.
    to(ui, "scratch");
    ui.text("taken");
    ui.keys("enter");
    assert_eq!(wait.try_recv(), Err(TryRecvError::Empty));
    ui.keys("cmd-a backspace");
    ui.text("free");
    ui.keys("enter");
    assert_eq!(wait.try_recv(), made("/scratch/free"));

    // The path is that of the last step, and an address chooses the kind.
    let wait = ask(ui, "https://github.com/acorn/tidepool", "/code");
    assert_eq!(sheet(ui).1, "clone");
    ui.keys("enter");
    assert_eq!(
        (ui.above(), wait.try_recv()),
        ("form", Err(TryRecvError::Empty))
    );
    ui.keys("enter");
    assert_eq!(wait.try_recv(), made("/scratch/copy"));

    // Every way out tells the shell that there is nothing.
    let gone = || Err(TryRecvError::Disconnected);
    let wait = ask(ui, "tide-map", "/code");
    ui.keys("escape");
    assert_eq!((wait.try_recv(), ui.visible()), (gone(), false));
    let wait = ask(ui, "tide-map", "/code");
    ui.keys("cmd-w");
    assert_eq!((wait.try_recv(), ui.visible()), (gone(), false));
    let first = ask(ui, "one", "/code");
    let second = ask(ui, "two", "/code");
    assert_eq!(first.try_recv(), gone(), "another shell took its place");
    assert_eq!(second.try_recv(), Err(TryRecvError::Empty));
    ui.keys("escape");
    ui.effects();
    ran(ui);

    // Without a shell, the same thing opens as ever.
    ui.fresh();
    ui.keys("cmd-n");
    to(ui, "scratch");
    ui.text("own");
    ui.keys("enter");
    assert_eq!(ui.effects().len(), 1);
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
    // What a plugin finds out about an item that nobody looked at counts too.
    *ui.plugin.scripts.lock().unwrap() = vec!["just first"];
    let gravel = navgator_demo::id("acorn/gravel");
    assert_eq!(open(ui, gravel), Reply::Opened);
    let first = ran(ui);
    *ui.plugin.scripts.lock().unwrap() = Vec::new();
    ui.keys("down up");
    assert_eq!(first, ["just first gravel"]);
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

/// "Remove" fails for one worktree while the user already looks at another.
fn removal_fails_late(ui: &mut Ui, meanwhile: impl FnOnce(&mut Ui)) {
    ui.text("dark-paper");
    ui.keys("down");
    assert_eq!(ui.selected(), "  dark-paper");
    ui.with(|shell, window, cx| shell.start_named("slow", window, cx));
    ui.settle();
    ui.keys("escape");
    let sink = ui.plugin.waiting.lock().unwrap().pop().expect("it runs");
    ran(ui);
    meanwhile(ui);
    ui.with(|shell, window, cx| shell.set_search("kettle", window, cx));
    ui.settle();
    assert_eq!(ui.selected(), "kettle");
    let fix = Action {
        plugin: "hands".to_string(),
        confirm: Some("Delete the ignored files too?".to_string()),
        ..Action::new("remove", "Delete the ignored files too", "")
    };
    sink.done(Err(Problem::new("dark-paper stays").fix(fix)));
    ui.settle();
}

pub fn fix_belongs(ui: &mut Ui) {
    removal_fails_late(ui, |_| {});
    if ui.above() == "nothing" {
        ui.with(|shell, window, cx| shell.read_toast(window, cx));
    }
    assert_eq!(ui.above(), "problem");
    ui.keys("enter");
    assert_eq!(ui.above(), "confirm");
    ui.shot("fix-confirm");
    ui.keys("enter");
    assert_eq!(ran(ui), ["remove dark-paper"]);
}

pub fn fix_from_message(ui: &mut Ui) {
    // An open dialog turns the failure into a message.
    removal_fails_late(ui, |ui| ui.keys("cmd-t"));
    assert_eq!(ui.toast(), "dark-paper stays");
    ui.keys("escape");
    ui.with(|shell, window, cx| shell.read_toast(window, cx));
    ui.keys("enter enter");
    assert_eq!(ran(ui), ["remove dark-paper"]);
}
