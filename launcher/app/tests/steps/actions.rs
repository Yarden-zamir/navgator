use crate::Ui;
use navgator_core::{
    command::Command,
    config::FILE,
    flow::Job,
    item::ItemId,
    plugin::{Action, Effect, Field, FieldKind, Outcome},
    problem::Problem,
    remote::Reply,
    world::Place,
};
use navgator_demo::id;
use navgator_panel::{
    choice::ActionDo,
    shell::{settings::Editor, Overlay, Request, Section},
};
use std::sync::mpsc::TryRecvError;

pub fn enter(ui: &mut Ui) {
    ui.text("lantern");
    ui.keys("left enter");
    let effects = ui.effects();
    let [Effect::Launch { program, args, .. }] = effects.as_slice() else {
        panic!("one program: {effects:?}");
    };
    assert_eq!((program.as_str(), args.len()), ("code", 1));
    assert_eq!(args[0], "/code/acorn/lantern/dark-paper", "the worktree of the row");
    assert!(!ui.visible());
    assert_eq!(ui.query(), "", "the next time starts fresh");
    let opened = ui.host.marked(&id("acorn/lantern/dark-paper")).opened;
    assert!(opened.is_some(), "it counts as opened");
}

pub fn menu(ui: &mut Ui) {
    ui.keys("cmd-k");
    ui.shot("actions");
    // The name of a plugin finds what it brings.
    ui.text("hands term");
    ui.keys("enter");
    assert_eq!(ui.above(), "nothing");
    assert!(matches!(ui.effects().as_slice(), [Effect::Terminal { program: None, .. }]));
}

fn editor<R>(ui: &mut Ui, read: impl FnOnce(&Editor) -> R) -> R {
    ui.menu(|menu, cx| read(menu.editor().expect("the editor is open").read(cx)))
}

fn editing(ui: &mut Ui) -> bool {
    ui.menu(|menu, _| menu.editor().is_some())
}

/// The editor of the menu and that of the settings change one thing and leave
/// the rest, also what no field shows as it stands in the file.
pub fn editors_keep_the_rest(ui: &mut Ui) {
    let entry = r#"
[[actions]]
id = "deploy"
label = "Deploy"
run = ["sh", "-c", "echo 'a  b' \"$1\"", "{path}"]
terminal = false
confirm = "Really?"
folder = "/tmp"
rank = 7
"#;
    for in_settings in [false, true] {
        ui.fresh();
        ui.config(entry);
        let edit = if in_settings { "enter" } else { "cmd-e" };
        if in_settings {
            ui.with(|shell, window, cx| shell.open_settings(Section::Actions, window, cx));
            ui.settle();
        } else {
            ui.keys("cmd-k");
            ui.text("deploy");
        }
        ui.keys(edit);
        ui.text(" it");
        ui.keys("enter");
        let text = ui.host.world().read(Place::Config, FILE).expect("readable");
        let wanted = entry.replace("\"Deploy\"", "\"Deploy it\"");
        assert_eq!(text, Some(format!("{}{wanted}", crate::demo::CONFIG)));

        // An address in place of the program takes what belonged to it along.
        ui.keys(edit);
        ui.keys("tab right tab");
        ui.text("https://x.dev/{name}");
        ui.keys("enter");
        let action = ui.host.config().actions[0].clone();
        assert_eq!(action.open.as_deref(), Some("https://x.dev/{name}"));
        assert!(action.run.is_empty() && action.folder.is_none());
        assert_eq!(action.confirm.as_deref(), Some("Really?"));

        // Without the action, its key does nothing.
        ui.host.set("keys.f5", "keys.f5", &"deploy".into()).expect("valid");
        ui.settle();
        if in_settings {
            ui.keys("cmd-backspace");
        } else {
            ui.keys("cmd-e");
            ui.menu(|menu, cx| {
                let editor = menu.editor().expect("the editor").clone();
                editor.update(cx, |editor, cx| editor.remove(cx));
            });
            ui.settle();
        }
        let config = ui.host.config();
        assert!(config.actions.is_empty() && !config.keys.contains_key("f5"));
    }
}

pub fn edits_a_hidden_one(ui: &mut Ui) {
    let own = "[[actions]]\nid = \"deploy\"\nlabel = \"Deploy\"\nrun = [\"ls\"]";
    ui.config(&format!("\n{own}\n\n[action_overrides.\"yours:deploy\"]\nhide = true\n"));
    ui.keys("cmd-k");
    ui.with(|shell, window, cx| shell.do_action(ActionDo::ShowHidden, window, cx));
    ui.settle();
    ui.text("deploy");
    ui.keys("cmd-e");
    assert!(editing(ui), "{}", ui.toast());
}

pub fn action_editor(ui: &mut Ui) {
    let field =
        |ui: &mut Ui| editor(ui, |editor| editor.fields.field().expect("a field").plan.key.clone());
    let problem = |ui: &mut Ui| {
        editor(ui, |editor| {
            editor.problem.as_ref().map(|one| one.title.clone()).unwrap_or_default()
        })
    };
    let keys = |ui: &mut Ui| {
        editor(ui, |editor| {
            let mut fields = editor.fields.all.iter();
            fields.find(|one| one.plan.key == "#keys").expect("keys").value.to_string()
        })
    };
    ui.keys("cmd-k");
    ui.text("add");
    ui.keys("enter");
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
    assert_eq!(keys(ui), "null");
    ui.keys("enter cmd-k enter enter cmd-shift-y");
    assert_eq!(keys(ui), r#"["cmd+k","cmd+shift+y"]"#);
    ui.keys("backspace enter cmd-shift-y tab");
    assert_eq!(field(ui), "icon");
    ui.shot("action-editor");
    // The third sign, by its place.
    ui.keys("down right right enter");
    // Try it runs once for the selected item without closing the editor.
    ui.keys(&["shift-tab"; 7].join(" "));
    assert_eq!(field(ui), "#try");
    ui.keys("enter");
    let effects = ui.effects();
    assert!(
        matches!(&effects[..], [Effect::Launch { program, args, .. }]
            if program == "echo" && args[0].contains("moon-phase")),
        "{effects:?}"
    );
    ui.keys("tab enter");
    assert!(!editing(ui), "saved, and back in the menu");
    let config = ui.host.config();
    assert_eq!(config.actions[0].label, "Open Docs");
    for key in ["cmd+k", "cmd+shift+y"] {
        assert_eq!(config.keys[key], "open-docs", "{key}");
    }
    ui.keys("cmd-e");
    assert!(editing(ui), "the menu is on the new action");
    ui.keys("escape");
    assert!(!editing(ui));

    // Those of a plugin can go up and away, which is a setting.
    let ours = ui.with(|shell, _, _| {
        let ours = shell.actions.iter().filter(|action| action.plugin == "hands");
        ours.cloned().collect::<Vec<_>>()
    });
    for what in [ActionDo::MoveUp(ours[1].clone()), ActionDo::Hide(ours[0].clone(), true)] {
        ui.with(|shell, window, cx| shell.do_action(what, window, cx));
        ui.settle();
    }
    let first = ui.with(|shell, _, _| shell.actions[1].id.clone());
    assert_eq!(first, ours[1].id, "right after the own one");
    ui.shot("actions-customized");
    // Those that are hidden show on request, and Enter brings one back.
    ui.text("open in the editor");
    assert!(ui.menu(|menu, _| menu.shown.is_empty()));
    ui.keys("escape up up enter");
    ui.text("open in the editor");
    ui.keys("enter");
    assert_eq!(ui.with(|shell, _, _| shell.actions[2].id.clone()), ours[0].id);
}

pub fn own_key(ui: &mut Ui) {
    ui.keys("cmd-j");
    assert_eq!(ui.ran(), ["test moon-phase"]);
    ui.fresh();
    ui.start("dance");
    assert!(ui.toast().contains("does not fit"), "{}", ui.toast());
}

pub fn failure(ui: &mut Ui) {
    ui.start("fail");
    assert_eq!(ui.above(), "problem");
    ui.shot("problem");
    ui.ran();
    ui.keys("enter");
    assert_eq!(ui.ran(), ["install moon-phase"], "enter takes the first way out");
}

pub fn confirm(ui: &mut Ui) {
    ui.start("remove");
    ui.shot("confirm");
    ui.keys("escape");
    assert!(ui.ran().is_empty(), "no is no");
    ui.keys("cmd-shift-backspace enter");
    assert_eq!(ui.ran(), ["remove moon-phase"]);
    ui.fresh();
    ui.text("kettle");
    ui.keys("cmd-shift-backspace");
    assert_eq!((ui.above(), ui.toast().as_str()), ("nothing", "Nothing here takes it away"));
}

/// What the user typed is no yes, and a no loses nothing of it.
pub fn form_and_question(ui: &mut Ui) {
    let start = |ui: &mut Ui, id: &str, branch: &str| {
        let field = Field::new("branch", "Branch", FieldKind::Text).required();
        let action = Action::new(id, "Take it away", "").of("hands").fields([field]);
        let action = action.confirm("Really?");
        ui.with(|shell, window, cx| {
            let item = shell.target.clone();
            shell.start(Job::new(action, item), window, cx);
        });
        ui.settle();
        assert_eq!(ui.above(), "form");
        ui.text(branch);
        ui.keys("enter");
        assert_eq!(ui.above(), "confirm");
        assert!(ui.ran().is_empty(), "nobody said yes");
    };
    start(ui, "remove", "tide");
    ui.shot("form-confirm");
    ui.keys("escape");
    assert_eq!(ui.above(), "form");
    assert_eq!(ui.form(|form, cx| form.fields.all[0].text(cx)), "tide");
    ui.keys("enter enter");
    assert_eq!(ui.ran(), ["remove moon-phase branch=tide"]);
    // A failure brings the form back too, and the next try asks again.
    ui.fresh();
    start(ui, "worktree", "taken");
    ui.keys("enter");
    assert_eq!(ui.ran().len(), 1);
    assert_eq!(ui.above(), "form");
    assert!(ui.form(|form, _| form.problem.is_some() && form.running.is_none()));
    ui.keys("enter");
    assert_eq!(ui.above(), "confirm");
    ui.keys("escape escape");
    assert!(ui.above() == "nothing" && ui.ran().is_empty());
}

/// A question that comes while the user types must not take their Enter.
pub fn late_question(ui: &mut Ui) {
    for goes_on in [false, true] {
        ui.fresh();
        let action = Action {
            via: Some(Box::new(Action::new("slow", "Fetch", "").of("hands"))),
            ..Action::new("remove", "Take it away", "").of("hands").confirm("Really?")
        };
        ui.with(|shell, window, cx| {
            let item = shell.target.clone();
            shell.start(Job::new(action, item), window, cx);
        });
        ui.settle();
        assert_eq!(ui.ran(), ["slow moon-phase"], "first what it needs");
        if goes_on {
            ui.keys("escape");
            ui.text("kettle");
        }
        let sink = crate::take(&ui.plugin.waiting).pop().expect("it runs");
        ui.end(sink, Outcome::default().select(id("acorn/lantern/dark-paper")));
        if goes_on {
            assert_eq!(
                (ui.above(), ui.toast().as_str()),
                ("nothing", "Fetch can go on: Take it away")
            );
            ui.read_toast();
        }
        assert_eq!(ui.above(), "confirm");
        assert!(ui.ran().is_empty());
        ui.keys("enter");
        assert_eq!(ui.ran(), ["remove dark-paper"]);
    }
}

pub fn copy_and_page(ui: &mut Ui) {
    ui.keys("cmd-shift-c");
    assert!(ui.toast().contains("moon-phase"), "{}", ui.toast());
    ui.keys("right down cmd-o");
    let copy = Effect::Copy("/code/acorn/tidepool/moon-phase".to_string());
    // A worktree has the page of its repo.
    let page = Effect::OpenUrl("https://github.com/acorn/tidepool".to_string());
    assert_eq!(ui.effects(), [copy, page]);
}

pub fn pick(ui: &mut Ui) {
    let text = || "kettle".to_string();
    let wait = ui.ask(|answer| Request::Pick { text: text(), answer });
    ui.shot("pick");
    ui.keys("enter");
    assert_eq!(wait.recv(), Ok(Reply::Picked("/code/acorn/kettle".to_string())));
    assert!(!ui.visible() && ui.effects().is_empty(), "nothing opens");
    let wait = ui.ask(|answer| Request::Pick { text: text(), answer });
    ui.keys("escape escape");
    assert!(wait.recv().is_err(), "no choice, no answer");
}

pub fn make(ui: &mut Ui) {
    let ask = |ui: &mut Ui, text: &str, near: &str| {
        let (text, near) = (text.to_string(), Some(near.to_string()));
        let wait = ui.ask(|answer| Request::Make { text, near, answer });
        assert_eq!(ui.above(), "create");
        wait
    };
    let kind = |ui: &mut Ui| ui.form(|form, _| form.job.action.id.clone());
    let to = |ui: &mut Ui, wanted: &str| {
        while kind(ui) != wanted {
            ui.keys("ctrl-tab");
        }
    };
    let made = |path: &str| Ok(Reply::Made(path.to_string()));
    let waits = || Err(TryRecvError::Empty);

    // The shell goes there, so nothing opens. It need not be in the lists yet.
    let wait = ask(ui, "tide-map", "/code/acorn/kettle/src");
    ui.shot("make");
    let sheet = ui.form(|form, cx| (form.job.name(), form.fields.all[0].text(cx)));
    assert_eq!(sheet, ("kettle".to_string(), "tide-map".to_string()));
    to(ui, "scratch");
    ui.keys("enter");
    assert_eq!(wait.try_recv(), made("/scratch/tide-map"));
    assert!(!ui.visible() && ui.effects().is_empty(), "nothing opens");
    assert_eq!(ui.above(), "nothing");

    // A folder that is no project: the selected one has nothing to do with it.
    let wait = ask(ui, "", "/somewhere/else");
    assert!(ui.form(|form, _| form.job.item.is_none()));
    // A failure can be mended.
    to(ui, "scratch");
    ui.text("taken");
    ui.keys("enter");
    assert_eq!(wait.try_recv(), waits());
    ui.keys("cmd-a backspace");
    ui.text("free");
    ui.keys("enter");
    assert_eq!(wait.try_recv(), made("/scratch/free"));

    // The path is that of the last step, and an address chooses the kind.
    let wait = ask(ui, "https://github.com/acorn/tidepool", "/code");
    assert_eq!(kind(ui), "clone");
    ui.keys("enter");
    assert_eq!((ui.above(), wait.try_recv()), ("form", waits()));
    ui.keys("enter");
    assert_eq!(wait.try_recv(), made("/scratch/copy"));

    // Every way out tells the shell that there is nothing.
    let gone = || Err(TryRecvError::Disconnected);
    for key in ["escape", "cmd-w"] {
        let wait = ask(ui, "tide-map", "/code");
        ui.keys(key);
        assert_eq!((wait.try_recv(), ui.visible()), (gone(), false));
    }
    let first = ask(ui, "one", "/code");
    let second = ask(ui, "two", "/code");
    assert_eq!(first.try_recv(), gone(), "another shell took its place");
    assert_eq!(second.try_recv(), waits());
    // What the user starts from elsewhere is not for the shell.
    let id = id("acorn/kettle");
    let open = ui.ask(|answer| Request::Open { id, answer });
    assert_eq!((open.try_recv(), second.try_recv()), (Ok(Reply::Opened), waits()));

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
        ui.ask(|answer| Request::Open { id, answer }).recv().expect("an answer")
    };
    assert_eq!(open(ui, id("acorn/kettle")), Reply::Opened);
    assert_eq!(ui.ran(), ["code kettle"]);
    assert!(matches!(open(ui, ItemId::new("x:y")), Reply::Failed(_)));
    // What a plugin finds out about an item that nobody looked at counts too.
    *ui.plugin.scripts.lock().unwrap() = vec!["just first"];
    assert_eq!(open(ui, id("acorn/gravel")), Reply::Opened);
    let ran = ui.ran();
    ui.plugin.scripts.lock().unwrap().clear();
    ui.keys("down up");
    assert_eq!(ran, ["just first gravel"]);
}

pub fn trouble(ui: &mut Ui) {
    let problem = Problem::new("GitHub is not signed in").because("gh auth status: no account");
    *ui.plugin.trouble.lock().unwrap() = Some(problem);
    ui.keys("cmd-r");
    ui.shot("trouble");
    let problems = ui.host.catalog().sources.iter().filter(|one| one.problem.is_some()).count();
    assert_eq!(problems, 1);
    assert!(ui.rows().iter().any(|row| row == "tidepool"), "the rest stays");
    *ui.plugin.trouble.lock().unwrap() = None;
    ui.keys("cmd-r");
}

pub fn hand_over(ui: &mut Ui) {
    ui.text("kettle");
    ui.keys("cmd-j");
    assert_eq!(ui.above(), "form");
    ui.keys("enter");
    let ran = ui.ran();
    assert!(ran[1].contains("branch=feat/steam"), "{ran:?}");
}

/// "Remove" fails for one worktree while the user already looks at another.
pub fn fix_belongs(ui: &mut Ui) {
    ui.text("dark-paper");
    ui.keys("down");
    let sink = ui.slow();
    // An open dialog turns the failure into a message.
    ui.keys("escape cmd-t");
    ui.with(|shell, window, cx| shell.set_search("kettle", window, cx));
    let label = "Delete the ignored files too";
    let fix = Action::new("remove", label, "").of("hands").confirm(format!("{label}?"));
    sink.done(Err(Problem::new("dark-paper stays").fix(fix)));
    ui.settle();
    assert_eq!((ui.above(), ui.toast().as_str()), ("themes", "dark-paper stays"));
    ui.keys("escape");
    assert_eq!(ui.selected(), "kettle");
    ui.read_toast();
    ui.keys("enter");
    ui.shot("fix-confirm");
    ui.keys("enter");
    assert_eq!(ui.ran(), ["remove dark-paper"]);
}

/// A way out can be a command of the app.
pub fn app_fix(ui: &mut Ui) {
    let problem = Problem::new("No folder to look in").fix(Action::command(Command::Sources));
    ui.with(|shell, _, cx| shell.trouble(problem, cx));
    ui.read_toast();
    ui.keys("enter");
    assert!(ui.with(|shell, _, _| matches!(shell.overlay, Some(Overlay::Settings(_)))));
}
