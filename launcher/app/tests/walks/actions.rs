//! Actions, their forms and questions, how a run ends, and shells that ask.

use super::Check::{self, Do, Walk};
use crate::Ui;
use navgator_core::{
    config::Doing,
    flow::Job,
    item::ItemId,
    plugin::{values, Action, Effect, Field, FieldKind, Outcome, Values},
    problem::Problem,
};
use navgator_demo::id;
use navgator_panel::{choice::ActionDo, platform, shell::Request};

const WORK: &str = "config:'[[sources]]\nplugin = \"work\"'";

pub const CHECKS: &[Check] = &[
    // spec: docs/specs/actions.md#1,8
    // spec: docs/specs/panel.md#4
    Walk("enter runs the first action and hides", &[
        // The name of a plugin finds what it brings.
        ("cmd-k shot:19-actions 'hands term' enter", "above=nothing did=terminal shown=no"),
        ("show: 'lantern' left enter", "did='code /code/acorn/lantern/dark-paper' shown=no query="),
        ("show:", "marks:acorn/lantern/dark-paper=opened"),
    ]),
    // spec: docs/specs/actions.md#4
    Walk("a command and a menu are for the item that the user saw", &[
        ("mark-hidden:acorn/gravel actions:/code/acorn/gravel", "about=gravel"),
        ("escape cmd-shift-p 'copy path' enter", "did='copy /code/acorn/gravel'"),
        // It has no row, so a selection begins with the row that was clicked.
        ("want:acorn/gravel press-cmd:Downloads enter", "ran='code Downloads'"),
        ("show: want:acorn/kettle shift-f10 want:acorn/lantern 'hide' enter", "marks:acorn/lantern="),
        ("", "marks:acorn/kettle='hidden true'"),
        // Of several, nobody knows any more which ones were meant.
        ("fresh: shift-down shift-f10 want:acorn/lantern 'hide' enter", "toast~'nothing was done'"),
        ("", "marks:acorn/lantern= marks:acorn/tidepool="),
    ]),
    Walk("a click elsewhere ends an edit", &[
        ("press:lantern ctrl-t press:tidepool", "editing=no"),
        ("'moved'", "query=moved tags:acorn/tidepool='maps, lang/rust'"),
    ]),
    // spec: docs/specs/actions.md#10
    Walk("an action that needs a yes asks once for all", &[
        ("cmd-shift-right down shift-down cmd-k 'remove the' enter shot:06-many-confirm", "above=many"),
        ("escape", "above=nothing ran="),
        ("cmd-k 'remove the' enter enter", "ran='remove moon-phase, remove main'"),
    ]),
    // spec: docs/specs/actions.md#10
    Walk("what failed for some says for which, also for one more try", &[
        ("shift-down cmd-k 'broken' enter", "toast~'failed for 2 of 2' shown=yes ran~fail"),
        ("read: enter", "ran='fail moon-phase, fail Downloads'"),
        ("fresh: down shift-down start:slow fail:'No network' stop: finish:", "toast='Fetch failed for 1 of 2'"),
        ("fresh: down shift-down start:slow fail:'No network' finish: read: enter", "running=yes"),
        ("fail:'No network'", "toast='Fetch failed for 1 of 1'"),
    ]),
    // spec: docs/specs/actions.md#10
    Walk("many runs wait for their turn and can be stopped", &[
        ("down shift-down shift-down shift-down shift-down shift-down shift-down shift-down start:slow", "above=many"),
        ("enter shot:08-batch", "above=progress running='yes, yes, yes, yes'"),
        ("stop:", "running='no, no, no, no' ran~slow"),
        ("finish:all", "ran= toast~'then stopped' shown=yes"),
        // The end leaves the user alone who types. Else it ends as one does.
        ("fresh: down shift-down start:slow escape ctrl-t 'half' finish:all", "shown=yes editing^yes"),
        ("fresh: down shift-down start:slow finish:all", "shown=no"),
    ]),
    // spec: docs/specs/actions.md#9
    // spec: docs/specs/panel.md#7
    Walk("a shell gets the picked path, whatever ends meanwhile", &[
        ("pick:kettle shot:07-pick enter", "answer='Picked(\"/code/acorn/kettle\")' shown=no did="),
        ("pick:kettle escape escape", "answer=Disconnected"),
        ("show: start:slow pick:kettle finish:", "shown=yes query=kettle"),
        ("start:slow finish:", "shown=yes answer=Empty"),
        ("enter", "answer='Picked(\"/code/acorn/kettle\")'"),
    ]),
    // spec: docs/specs/panel.md#7
    Walk("a shell gets the path of what it made", &[
        ("make:'tide-map in /code/acorn/kettle/src' shot:08-make", "above=create for=kettle fields=2"),
        ("kind:scratch enter", "answer='Made(\"/scratch/tide-map\")' shown=no did= above=nothing"),
        // A failure can be mended.
        ("make:' in /somewhere/else' kind:scratch 'taken' enter", "answer=Empty problem~taken"),
        ("cmd-a backspace 'free' enter", "answer='Made(\"/scratch/free\")'"),
        // The path is that of the last step, and an address chooses the kind.
        ("make:'https://github.com/acorn/tidepool in /code'", "kind=clone"),
        ("enter", "above=form answer=Empty"),
        ("enter", "answer='Made(\"/scratch/copy\")'"),
        // Every way out tells the shell that there is nothing.
        ("make:'tide-map in /code' escape", "answer=Disconnected shown=no"),
        ("make:'tide-map in /code' cmd-w", "answer=Disconnected shown=no"),
        // So does another one that takes its place. What the user starts from
        // elsewhere is not for the shell.
        ("make:'one in /code' make:'two in /code'", "answer-before=Disconnected answer=Empty"),
        ("open:path:/code/acorn/kettle", "answer=Opened answer-before=Empty"),
        // Without a shell, the same thing opens as ever.
        ("fresh: cmd-n kind:scratch 'own' enter", "did='code /scratch/own'"),
        ("open:path:/code/acorn/kettle", "answer=Opened ran~'code kettle'"),
        ("open:x:y", "answer^Failed"),
    ]),
    // spec: docs/specs/actions.md#3
    Do("an action that changed asks what it asks now", changed_action),
    // spec: docs/specs/actions.md#11
    Walk("actions that come late take no place away", &[
        ("down down scripts:'just dev' cmd-k", "menu^'Open in the editor, just dev, Open a terminal'"),
        ("down down down scripts:'just dev,just test'", "menu^'Open in the editor, just dev, Open a terminal'"),
        ("", "menu~', just test' menu!'just dev, just test' picks='Run the tests'"),
        ("escape cmd-k", "menu^'Open in the editor, just dev, just test'"),
        // A search for commands gets them too, and the user stays where they are.
        ("escape cmd-shift-p 't' down", "on=Themes"),
        ("scripts:'just toast'", "has='just toast' on=Themes"),
    ]),
    // spec: docs/specs/actions.md#2
    // spec: docs/specs/previews.md#7
    Walk("an item in a preview is a real one, and gets a folder first", &[
        (WORK, ""),
        ("'lantern' cmd-2 down shot:17-item-in-preview", "pane=preview target='feat: paper that glows'"),
        ("cmd-k", "above=actions"),
        // Its worktree is there already.
        ("escape", "first='code in dark-paper'"),
        ("enter", "did='code /code/acorn/lantern/dark-paper'"),
        ("show: escape 'lantern'", "target=dark-paper"),
        ("cmd-2 down down", "target='A second wick' first='code makes a worktree first'"),
        ("enter", "did='code /code/acorn/lantern/wick'"),
    ]),
    // spec: docs/specs/shortcuts.md#3,4
    Do("a key from every app runs an action without the panel", shortcuts),
    // spec: docs/specs/shortcuts.md#2
    Walk("a key from every app shows a search, and hides it again", &[
        ("hide:reset request:kind:worktree", "shown=yes query=kind:worktree has=moon-phase"),
        ("request:kind:worktree", "shown=no"),
        ("show: 'lantern' request:kind:worktree", "shown=yes has=moon-phase"),
    ]),
    // spec: docs/specs/settings.md#10,11
    Walk("a preset turns plugins on and off, and back", &[
        ("do:presets shot:18-presets", "above=presets item:path:/code/acorn/lantern=yes"),
        // The last one turns everything off, and nothing of the user is lost.
        ("up enter", "above=nothing off~demo file~later item:path:/code/acorn/lantern=no"),
        ("config:", "item:path:/code/acorn/lantern=yes"),
    ]),
    Do("the action editor adds, tries and edits, and the menu hides and moves", action_editor),
    Do("both action editors change one thing and keep the rest", editors),
    Walk("an own action can be edited while it is hidden", &[
        ("config:'[[actions]]\nid = \"deploy\"\nlabel = \"Deploy\"\nrun = [\"ls\"]\n[action_overrides.\"yours:deploy\"]\nhide = true'", ""),
        ("cmd-k 'deploy'", "menu="),
        ("escape up up enter 'deploy' cmd-e", "edits=yes"),
    ]),
    // spec: docs/specs/actions.md#5,6
    Walk("a key of the config runs an action, which hands over to another one", &[
        ("cmd-j", "ran='test moon-phase'"),
        ("fresh: start:dance", "toast~'does not fit'"),
        ("fresh: 'kettle' cmd-j", "above=form given:branch=feat/steam"),
        ("enter", "ran~'worktree kettle branch=feat/steam'"),
    ]),
    // spec: docs/specs/actions.md#12
    Walk("a failure says why and offers a fix", &[
        ("start:fail shot:04-problem", "above=problem ran='fail moon-phase'"),
        ("enter", "ran='install moon-phase'"),
    ]),
    // spec: docs/specs/actions.md#4,12
    Do("a yes is for the item that failed, and a fix can be a command", fixes),
    // spec: docs/specs/actions.md#3
    // spec: docs/specs/keys.md#13
    Walk("what cannot be undone asks first", &[
        ("start:remove shot:05-confirm escape", "ran="),
        ("cmd-shift-backspace", "above=confirm ran="),
        ("enter", "ran='remove moon-phase'"),
        ("fresh: 'kettle' cmd-shift-backspace", "above=nothing toast='Nothing here takes it away'"),
    ]),
    // spec: docs/specs/actions.md#3,9
    Do("a question comes after the form and waits for the user", questions),
    // spec: docs/specs/actions.md#7
    Walk("a stopped run says only what was done", &[
        ("start:slow stop:", "running=no"),
        // Too late. It takes nothing over, and the message leads there.
        ("ready:", "toast='Too late to stop: The worktree is ready' on=tidepool"),
        ("read:", "on=dark-paper"),
        // It really stopped, and the user knows.
        ("fresh: start:slow stop: fail:Stopped", "above=nothing toast="),
    ]),
    // spec: docs/specs/actions.md#6,7,9
    Do("the last step of a run starts only for who waits for it", last_steps),
    // spec: docs/specs/actions.md#7,9
    Walk("the end of a run is only a message once the user went on", &[
        ("start:slow shot:01-progress", "above=progress"),
        ("escape 'kettle' ready:", "query=kettle on=kettle toast~'The worktree is ready'"),
        ("shot:02-late-result read:", "on=dark-paper"),
        ("fresh: start:slow escape 'kett' finish:", "shown=yes query=kett toast~Fetch"),
        // It takes no key and no edit away.
        ("start:slow escape do:edit-note fail:'No network'", "editing^yes above=nothing toast='No network'"),
        ("escape enter", "ran~'code kettle'"),
        // Nobody did anything since, so it ends as if the dialog was there.
        ("fresh: start:slow escape finish:", "shown=no"),
    ]),
    // spec: docs/specs/panel.md#12
    Walk("a failure in the back waits for the panel", &[
        ("start:slow hide: fail:'The remote hung up' wait:60000", "shown=no"),
        ("show:", "toast='The remote hung up'"),
        ("wait:11000", "toast="),
    ]),
    // spec: docs/specs/panel.md#8
    Walk("quit stops the runs and waits for them, but not for ever", &[
        ("quit:", "quit=yes"),
        ("again: start:slow quit:", "quit=no running=no"),
        ("fail:Stopped", "quit=yes"),
        ("again: start:slow quit: wait:5000", "quit=yes"),
        ("again:", ""),
    ]),
    // spec: docs/specs/actions.md#13
    Do("an open editor holds up nothing", open_editor),
    // spec: docs/specs/list.md#7
    Do("Enter waits for what is on its way", on_its_way),
    // spec: docs/specs/freshness.md#2
    Walk("a broken source shows in the footer, and the rest stays", &[
        ("trouble:'GitHub is not signed in' cmd-r shot:09-trouble", "has=tidepool trouble~'not signed in'"),
        ("trouble: cmd-r", "trouble="),
    ]),
    // spec: docs/specs/forms.md#1,3
    Walk("a form checks, suggests and keeps its values", &[
        // A required field is empty.
        ("cmd-n enter", "above=create"),
        ("'lamp' shot:10-create down enter", "given:branch=feat/lamps"),
        ("cmd-a backspace 'a b' enter", "ran="),
        ("cmd-a backspace 'taken' enter shot:11-create-problem", "problem='The branch taken is in use' ran~taken"),
        // The result is selected, and the panel stays to show it.
        ("cmd-a backspace 'feat/dusk' enter", "above=nothing ran~branch=feat/dusk on=dark-paper shown=yes"),
        ("", "toast~'Open in the editor'"),
        ("enter", "ran='code dark-paper'"),
        // The dialog of the run takes its place, and a failure brings it back.
        ("fresh: cmd-n 'later' down right enter", "above=progress"),
        ("fail:'No network'", "above=create given:branch=later given:from=remote"),
    ]),
    // spec: docs/specs/forms.md#4,5
    Walk("the create sheet understands input, and each kind keeps its fields", &[
        ("cmd-n", "kind=worktree fields=2"),
        ("'https://github.com/acorn/tidepool' shot:12-create-url", "kind=clone result=/code/tidepool"),
        ("cmd-a backspace 'my-tool' kind:scratch", "given:name=my-tool result=/scratch/my-tool"),
        ("escape cmd-n 'y' down right", "fields=3"),
        ("down 'x'", "given:branch=y given:remote=originx"),
        ("up up ctrl-tab", "given:from="),
        ("ctrl-shift-tab", "given:from=remote"),
        // Past the last of the three suggestions is the next field.
        ("fresh: cmd-n wait:0 down", "active='0 Some(0)'"),
        ("down down shot:24-create-suggestions", "active='0 Some(2)'"),
        ("down", "active='1 None' kind=worktree"),
        // Tab never leaves the kind, and always the field.
        ("tab", "active^0 kind=worktree"),
        ("tab", "active^1 kind=worktree"),
        // Up from the text is the last field, and then the text again.
        ("shift-tab up down", "active^0"),
        ("ctrl-tab", "kind!worktree"),
    ]),
    // spec: docs/specs/keys.md#1,15
    Walk("every button of a dialog and a menu has a way by keyboard", &[
        ("start:fail tab shot:01-problem-second", "stop=1 ran^fail"),
        ("space", "ran^fail"),
        ("shift-tab shift-tab right left escape", "above=nothing"),
        // The tools of an action are stops between two rows.
        ("cmd-k tab shot:02-actions-tool", "tool='0 Some(0)'"),
        ("enter", "above=record"),
        ("fresh: cmd-k tab tab tab", "tool='1 None'"),
        ("shift-tab", "tool='0 Some(1)'"),
        ("down alt-up", "menu^'Open a terminal'"),
        ("end", "tool!'0 '"),
        ("home", "tool='0 None'"),
        // Light and dark are the second stop of the themes, and Tab comes back.
        ("fresh: cmd-t tab right", "look.mode=light"),
        ("shift-tab", "stop=0 above=themes"),
    ]),
    // spec: docs/specs/forms.md#9
    Do("each field shows that it has the keyboard", shows_the_keyboard),
    // spec: docs/specs/user-data.md#8
    Walk("tags, notes and names save", &[
        ("'kettle' ctrl-t 'nope' escape", "tags:acorn/kettle=mac"),
        ("cmd-shift-n 'nope' escape f2 'nope' escape", "marks:acorn/kettle= on=kettle editing=no"),
        // Tab completes a known tag, and the text after it is a new one.
        ("ctrl-t 'r' tab 'tea' shot:13-inline-tags enter", "tags:acorn/kettle='mac, lang/rust, tea'"),
        ("ctrl-t backspace enter", "tags:acorn/kettle='mac, lang/rust'"),
        ("cmd-shift-n 'boil first' shot:14-inline-note enter", "marks:acorn/kettle='boil first'"),
        ("f2 cmd-a backspace 'Teapot' shot:15-inline-rename enter", "on=Teapot"),
        // Empty brings its own name back.
        ("f2 cmd-a backspace enter", "on=kettle"),
        // A disk that takes nothing.
        ("again: spoil:marks.json f2 cmd-a 'Unsaved' enter", "editing~'Cannot read your tags'"),
        ("again:", ""),
    ]),
    Walk("tags and notes open below their row, wherever that is", &[
        ("ctrl-t shot:16-inline-first-tags escape cmd-shift-n shot:17-inline-first-note escape", ""),
        ("down down down down down ctrl-t shot:18-inline-middle-tags escape", ""),
        ("cmd-down ctrl-t shot:19-inline-last-tags escape cmd-shift-n shot:20-inline-last-note escape", ""),
        ("cmd-up right down ctrl-t shot:21-inline-nested-tags escape", "on=moon-phase"),
        // From the preview, the keyboard comes along.
        ("tab do:edit-tags", "pane=list editing^yes"),
    ]),
    Walk("a hidden item leaves the list, and a search finds it", &[
        ("'gravel' do:hide", "toast~hidden on=gravel"),
        ("escape", "has!gravel"),
        ("'gravel' do:hide", "toast!hidden"),
        ("escape", "has=gravel"),
    ]),
];

/// A choice shows the keyboard as plainly as a text does.
fn shows_the_keyboard(ui: &mut Ui) {
    let [choice, text] = ["start:worktree tab right", "tab"].map(|keys| {
        ui.keys(keys);
        ui.image()
    });
    let changed = choice.pixels().zip(text.pixels()).filter(|(a, b)| a != b).count();
    assert!(changed > 60_000, "the light goes from one field to the other: {changed}");
}

fn changed_action(ui: &mut Ui) {
    let own = |ui: &mut Ui, program: &str, asks: &str| {
        ui.keys(&format!("config:'[[actions]]\nid = \"mine\"\nlabel = \"Mine {program}\"\nrun = [\"{program}\"]\nrank = 99\n{asks}'"));
    };
    let asks = "confirm = \"Really?\"";
    own(ui, "ls", "");
    ui.keys("down cmd-k");
    own(ui, "rm", asks);
    ui.walk(&[("", "picks='Mine rm'"), ("enter", "above=confirm did=")]);
    // A yes was for what the question said.
    own(ui, "dd", asks);
    ui.walk(&[("", "above=nothing toast~changed"), ("cmd-k enter", "above=confirm")]);
    // Other changes of the config leave a question alone.
    ui.host.set("look.size", "look.size", &15.into()).expect("it saves");
    ui.settle();
    ui.walk(&[
        ("", "above=confirm"),
        ("enter", "did='dd '"),
        ("fresh: down shift-down", "first=code common=code"),
        (
            "config:'[action_overrides.\"hands:code\"]\nhide = true'",
            "first=terminal common=terminal",
        ),
    ]);
}

fn shortcuts(ui: &mut Ui) {
    let press = |ui: &mut Ui, run: &str, on: &str| {
        let doing = Doing { run: run.to_string(), on: Some(on.to_string()) };
        ui.request(Request::Do(doing));
    };
    let paper = "path:/code/acorn/lantern/dark-paper";
    ui.keys("hide:reset");
    press(ui, "hands:code", paper);
    ui.walk(&[("", "did='code /code/acorn/lantern/dark-paper' shown=no")]);
    // It asks before it removes something, and that needs the panel.
    press(ui, "hands:remove", paper);
    ui.walk(&[("", "shown=yes above=confirm"), ("escape", "ran~code")]);
    press(ui, "hands:code", "path:/gone");
    ui.walk(&[("", "ran= toast~'does nothing'")]);
    // Nobody looked at the scripts of this project yet.
    let gravel = "path:/code/acorn/gravel";
    ui.hands.lock().scripts = vec!["just first".to_string()];
    ui.keys("hide:reset");
    press(ui, "hands:just first", gravel);
    ui.walk(&[("", "ran='just first gravel'")]);
    press(ui, "hands:no such", gravel);
    ui.walk(&[("", "ran= toast~'does nothing'")]);
    // A shell that opens one gets it too, and the menu of actions records one.
    ui.walk(&[("fresh:", "first=code")]);
    ui.shell(|shell, window, cx| {
        let action = shell.actions[0].clone();
        shell.do_action(ActionDo::Shortcut(action), window, cx);
    });
    ui.walk(&[
        // A plain key belongs to the other apps.
        ("j", "above=record"),
        ("ctrl-alt-j", "above=nothing shortcuts=ctrl+alt+j file~hands:code"),
    ]);
}

fn action_editor(ui: &mut Ui) {
    ui.walk(&[
        (
            "cmd-k 'add' enter 'Open Docs' tab tab 'echo {pa' shot:20-action-editor-values",
            "edits=yes",
        ),
        // Tab reaches everything: past the terminal and the search to the keys.
        ("down enter tab tab tab", "field=#keys"),
        ("enter t", "problem~'types text'"),
        ("space enter", "problem~chooses"),
        // Of a key that is taken, the user sees both sides first. No to the
        // question is no to nothing else.
        ("enter cmd-k shot:21-action-editor-taken escape", "edits=yes field=#keys"),
        ("enter cmd-k enter enter cmd-shift-y backspace enter cmd-shift-y tab", "field=icon"),
        // The third sign, by its place. Try it runs once without closing it.
        (
            "shot:22-action-editor down right right enter field:#try enter",
            "did='echo /code/acorn/tidepool/moon-phase'",
        ),
        ("tab enter", "edits=no bound='cmd+j test, cmd+k open-docs, cmd+shift+y open-docs'"),
        ("cmd-e", "edits=yes"),
        ("escape", "edits=no above=actions"),
    ]);
    // Those of a plugin can go up and away, which is a setting.
    let ours = ui.with(|shell, _, _| {
        shell.actions.iter().filter(|one| one.plugin == "hands").cloned().collect::<Vec<_>>()
    });
    for what in [ActionDo::MoveUp(ours[1].clone()), ActionDo::Hide(ours[0].clone(), true)] {
        ui.shell(|shell, window, cx| shell.do_action(what, window, cx));
    }
    ui.walk(&[
        ("shot:23-actions-customized", "menu^'Open Docs, Open a terminal'"),
        // Those that are hidden show on request, and Enter brings one back.
        ("'open in the editor'", "menu="),
        ("escape up up enter 'open in the editor' enter", ""),
        ("escape cmd-k", "menu^'Open Docs, Open a terminal, Open in the editor'"),
    ]);
}

/// That of the menu and that of the settings change one thing and leave the
/// rest, also what no field shows as it stands in the file.
fn editors(ui: &mut Ui) {
    let entry = "\n[[actions]]\nid = \"deploy\"\nlabel = \"Deploy\"\nrun = [\"sh\", \"-c\", \"echo 'a  b' \\\"$1\\\"\", \"{path}\"]\nterminal = false\nconfirm = \"Really?\"\nfolder = \"/tmp\"\nrank = 7\n";
    for (open, edit) in [("cmd-k 'deploy'", "cmd-e"), ("section:actions", "enter")] {
        ui.fresh();
        let config = format!("{}{entry}", crate::world::CONFIG);
        ui.host.write_config(&config).expect("valid");
        ui.settle();
        ui.keys(&format!("{open} {edit} ' it' enter"));
        assert_eq!(ui.tell("file"), config.replace("\"Deploy\"", "\"Deploy it\""));
        // An address in place of the program takes what belonged to it along.
        ui.keys(&format!("{edit} tab right tab 'https://x.dev/{{name}}' enter"));
        let action = ui.host.config().actions[0].clone();
        assert_eq!(action.open.as_deref(), Some("https://x.dev/{name}"));
        assert_eq!(
            (action.run.len(), action.folder, action.confirm.as_deref()),
            (0, None, Some("Really?"))
        );
        // Without the action, its key does nothing.
        ui.host.set("keys.f5", "keys.f5", &"deploy".into()).expect("valid");
        ui.settle();
        ui.keys(&format!("{edit} cmd-shift-backspace"));
        assert_eq!(
            (ui.tell("actions.0"), ui.tell("bound")),
            (String::new(), "cmd+j test".to_string())
        );
    }
}

/// "Remove" fails for one worktree while the user already looks at another.
fn fixes(ui: &mut Ui) {
    ui.keys("'dark-paper' down start:slow escape cmd-t search:kettle");
    let label = "Delete the ignored files too";
    let fix = Action::new("remove", label, "").of("hands").confirm(format!("{label}?"));
    let sink = ui.hands.lock().waiting.pop_front().expect("it runs");
    sink.done(Err(Problem::new("dark-paper stays").fix(fix)));
    ui.settle();
    ui.walk(&[
        ("", "above=themes toast='dark-paper stays' ran~slow"),
        ("escape", "on=kettle"),
        ("read: enter shot:25-fix-confirm enter", "ran='remove dark-paper'"),
    ]);
    let fix = Action::command(navgator_core::command::Command::Sources);
    ui.shell(|shell, _, cx| shell.trouble(Problem::new("No folder to look in").fix(fix), cx));
    ui.walk(&[("read: enter", "above=settings section=sources")]);
}

/// Start this action of the plugin for the selected item.
fn start(ui: &mut Ui, action: Action) {
    ui.shell(|shell, window, cx| {
        let item = shell.target.clone();
        shell.start(Job::new(action.of("hands").confirm("Really?"), item), window, cx);
    });
}

fn questions(ui: &mut Ui) {
    let field = || Field::new("branch", "Branch", FieldKind::Text).required();
    start(ui, Action::new("remove", "Take it away", "").fields([field()]));
    ui.walk(&[
        ("'tide' enter shot:06-form-confirm", "above=confirm ran="),
        // A no loses nothing of what the user typed.
        ("escape", "above=form given:branch=tide"),
        ("enter enter", "ran='remove moon-phase branch=tide'"),
        ("fresh:", ""),
    ]);
    // A failure brings the form back too, and the next try asks again.
    start(ui, Action::new("worktree", "Take it away", "").fields([field()]));
    ui.walk(&[
        ("'taken' enter enter", "above=form problem~taken ran='worktree moon-phase branch=taken'"),
        ("enter", "above=confirm"),
        ("escape escape", "above=nothing ran="),
    ]);
    // One that comes while the user types must not take their Enter.
    for (goes_on, toast, read) in
        [("", "", ""), ("escape 'kettle'", "Fetch can go on: Take it away", "read:")]
    {
        ui.fresh();
        let via = Some(Box::new(Action::new("slow", "Fetch", "").of("hands")));
        start(ui, Action { via, ..Action::new("remove", "Take it away", "") });
        ui.walk(&[("", "ran='slow moon-phase'")]);
        ui.keys(goes_on);
        let sink = ui.hands.lock().waiting.pop_front().expect("it runs");
        sink.finish(Ok(Outcome::default().select(id("acorn/lantern/dark-paper"))));
        ui.settle();
        assert_eq!(ui.tell("toast"), toast);
        ui.keys(read);
        ui.walk(&[("", "above=confirm ran="), ("enter", "ran='remove dark-paper'")]);
    }
}

fn last_steps(ui: &mut Ui) {
    let next = || {
        let action = Action::new("worktree", "New worktree", "").of("hands");
        let values: Values = values([("branch", "feat/steam")]);
        Effect::Action(Box::new(Action { values, ..action }))
    };
    let search = || Effect::Search("kettle".to_string());
    let page = || Effect::OpenUrl("https://example.com".to_string());
    let end = |ui: &mut Ui, keys: &str, step: Effect, wanted: &'static str| {
        ui.keys(&format!("fresh: start:slow {keys}"));
        let sink = ui.hands.lock().waiting.pop_front().expect("it runs");
        sink.finish(Ok(Outcome::default().then(step)));
        ui.settle();
        ui.walk(&[("", wanted)]);
    };
    end(ui, "stop:", page(), "did= shown=yes");
    end(ui, "stop:", search(), "query=");
    end(ui, "escape 'lamp'", search(), "query=lamp");
    end(ui, "", search(), "shown=yes query=kettle");
    end(ui, "escape 'kett'", next(), "above=nothing");
    ui.walk(&[("read:", "above=form"), ("enter", "ran~'worktree moon-phase branch=feat/steam'")]);
}

fn open_editor(ui: &mut Ui) {
    platform::stay_open(true);
    ui.walk(&[
        ("enter", "above=progress"),
        // Its window comes and takes the keyboard, and it goes on without the app.
        ("blur:", "shown=no above=nothing"),
        ("quit:", "quit=yes did~code"),
        // Four at a time, and none of them ends. The others do not wait.
        ("again: cmd-shift-right cmd-up", ""),
        ("shift-down shift-down shift-down shift-down shift-down enter wait:4000", ""),
    ]);
    platform::stay_open(false);
    assert_eq!(ui.tell("did").split(", ").count(), 6);
    ui.again();
}

fn on_its_way(ui: &mut Ui) {
    ui.keys("start:slow");
    let sink = ui.hands.lock().waiting.pop_front().expect("it runs");
    sink.finish(Ok(crate::ready().select(ItemId::new("path:/code/acorn/tidepool/not-yet"))));
    ui.settle();
    ui.walk(&[
        // Nothing else opens in its place, and there is no item to act on.
        ("enter", "did= shown=yes"),
        ("cmd-k", "above=nothing"),
        // The user goes on, and it does not come back later.
        ("down up enter", "ran~'code moon-phase'"),
    ]);
}
