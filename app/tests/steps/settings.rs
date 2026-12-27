//! The settings page, on a host with a source that has a form, a plugin that is
//! broken and rules that hide things.

use crate::{demo::Handle, Ui};
use gpui::{px, size, Modifiers};
use navgator_app::shell::{
    settings::{Control, Editor, Part, Row},
    Overlay, Page, Section,
};
use navgator_core::{
    command::Command,
    config::FILE,
    host::{Change, Host},
    item::{Icon, Item, ItemId},
    plugin::{
        Action, Batch, Effect, Info, Load, Plugin, Scan, Sink, Suggestion, Tab, Values, SOURCE,
    },
    problem::Problem,
    world::{Place, World},
};
use navgator_demo::{Demo, Memory, NOW};
use std::sync::Arc;

const CONFIG: &str = r#"# Mine
[[sources]]
plugin = "demo"

# The harbor
[[sources]]
plugin = "harbor"
path = "~/harbor"

[[rules]]
when = "is:archived"
hide = true

[[actions]]
id = "tests"
label = "Run the tests"
when = "lang:rust"
run = ["cargo", "test"]
terminal = true

[keys]
"cmd+j" = "tests"
"#;

/// Has a form with every kind of field, and fails for a folder that is not
/// there.
struct Harbor;

struct Broken;

impl Plugin for Harbor {
    fn info(&self) -> Info {
        Info {
            id: "harbor".to_string(),
            name: "Harbor".to_string(),
            about: "Boats and what they carry".to_string(),
            icon: Some(Icon::Glyph("\u{f13d}".to_string())),
            source: Some(serde_json::json!({
                "required": ["path"],
                "properties": {
                    "path": {
                        "type": "string", "title": "Folder", "suggest": true,
                        "description": "A folder with boats, such as ~/harbor"
                    },
                    "show": {
                        "type": "array",
                        "items": { "enum": ["sail", "motor", "sunk"] },
                        "default": ["sail", "motor"],
                        "description": "Which boats to list"
                    },
                    "depth": { "type": ["integer", "null"], "title": "Levels" },
                    "every": { "type": "string", "default": "15m" }
                }
            })),
            settings: Some(serde_json::json!({
                "properties": {
                    "first": {
                        "type": "array", "items": { "type": "string" },
                        "description": "Boats that come first"
                    },
                    "quiet": { "type": "boolean", "description": "No horn" },
                    "berth": {
                        "allOf": [{ "$ref": "#/definitions/Berth" }],
                        "default": "pier", "description": "Where they lie."
                    },
                    "run": {
                        "type": "array", "items": { "type": "string" },
                        "command": true, "description": "Such as tow {boat}"
                    }
                },
                "definitions": { "Berth": { "oneOf": [
                    { "description": "At the shore.", "enum": ["pier"] },
                    { "description": "Out in the bay.", "enum": ["buoy"] }
                ] } }
            })),
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let path = scan.options["path"].as_str().unwrap_or_default();
        if path.contains("nowhere") {
            return sink.done(Err(Problem::new(format!("There is no {path}"))
                .because("Nothing has this name.")
                .try_again()));
        }
        let boat = |name: &str, kind: &str, days: i64, flags: &[&str]| {
            let mut item = Item::new(ItemId::new(format!("boat:{path}/{name}")), kind, name);
            item.prefix = Some("harbor-labs/".to_string());
            item.flags = flags.iter().map(ToString::to_string).collect();
            item.changed = Some(NOW - days * 86_400);
            item
        };
        sink.put(Batch::Put(vec![
            boat("gull", "repo", 3, &["remote"]),
            boat("pelican", "repo", 200, &["remote"]),
            boat("cormorant", "repo", 300, &["remote"]),
            boat("wreck", "repo", 900, &["remote", "archived"]),
            boat("puffin", "repo", 40, &["remote"]),
            boat("tern", "repo", 60, &["remote", "mine"]),
        ]));
        sink.put(Batch::Complete);
        sink.done(Ok(()));
    }

    fn suggest(
        &self,
        _: Option<&Item>,
        action: &str,
        field: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        if action == SOURCE && field == "path" {
            let text = values.get("path").cloned().unwrap_or_default();
            let all = [("~/harbor", "6 repos"), ("~/docks", "3 repos")].into_iter();
            let fit = all.filter(|(path, _)| path.contains(&text) && *path != text);
            sink.put(
                fit.map(|(path, about)| Suggestion {
                    value: path.to_string(),
                    about: about.to_string(),
                    icon: Some(Icon::Glyph("\u{f07b}".to_string())),
                    ..Suggestion::default()
                })
                .collect(),
            );
        }
        sink.done(Ok(()));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let mut tabs = vec![Tab {
            id: "cargo".to_string(),
            title: "Cargo".to_string(),
            ..Tab::default()
        }];
        if item.site.is_some() {
            tabs.push(Tab {
                id: "site".to_string(),
                title: item.name.clone(),
                load: Load::OnConfirm,
                ..Tab::default()
            });
        }
        tabs
    }

    fn actions(&self, _: &Item) -> Vec<Action> {
        vec![Action::new("horn", "Sound the horn", "\u{f0a1}")]
    }
}

impl Plugin for Broken {
    /// As many as the scripts of real projects.
    fn actions(&self, _: &Item) -> Vec<Action> {
        let all = (0..30).map(|at| Action::new(&format!("row-{at}"), &format!("Row {at}"), "x"));
        all.collect()
    }

    fn info(&self) -> Info {
        Info {
            id: "raft".to_string(),
            name: "Raft".to_string(),
            folder: Some("/demo/config/plugins/raft".to_string()),
            problem: Some(
                Problem::new("Cannot load the plugin Raft")
                    .because("plugin.toml line 3: unknown field `nme`, expected `name`"),
            ),
            ..Info::default()
        }
    }
}

fn open_with(config: &str, page: gpui::Size<gpui::Pixels>) -> (Ui, Arc<Memory>) {
    let world = Memory::new(|job| job()).with(Place::Config, FILE, config);
    let world = Arc::new(world);
    let plugins: Vec<Arc<dyn Plugin>> = vec![
        Arc::new(Demo::default()),
        Arc::new(Harbor),
        Arc::new(Broken),
    ];
    let host = Host::start(Arc::clone(&world) as _, plugins);
    (Ui::on(host, Handle::default(), page), world)
}

fn open() -> Ui {
    let mut ui = open_with(CONFIG, size(px(1280.), px(800.))).0;
    ui.keys("cmd-,");
    ui
}

fn section(ui: &mut Ui, section: Section) {
    ui.with(|shell, window, cx| shell.open_settings(section, window, cx));
    ui.settle();
}

fn page<R>(ui: &mut Ui, read: impl FnOnce(&Page) -> R) -> R {
    ui.with(|shell, _, cx| match &shell.overlay {
        Some(Overlay::Settings(page)) => read(page.read(cx)),
        _ => panic!("the settings are open"),
    })
}

fn editor<R>(ui: &mut Ui, read: impl FnOnce(&Editor) -> R) -> R {
    let editor = page(ui, |page| page.editor.clone()).expect("a form is open");
    ui.with(|_, _, cx| read(editor.read(cx)))
}

fn rows(page: &Page) -> impl Iterator<Item = &Row> {
    page.parts.iter().filter_map(|part| match part {
        Part::Row(row) => Some(&**row),
        _ => None,
    })
}

fn row(ui: &mut Ui, key: &str) -> Option<Row> {
    page(ui, |page| rows(page).find(|row| row.key == key).cloned())
}

fn selected(ui: &mut Ui) -> String {
    page(ui, |page| {
        page.row()
            .map(|row| row.key.to_string())
            .unwrap_or_default()
    })
}

/// Walk to a row with the arrow keys, as the user does.
fn go(ui: &mut Ui, key: &str) {
    for step in ["down", "up"] {
        for _ in 0..120 {
            if selected(ui) == key {
                return;
            }
            let before = selected(ui);
            ui.cx.simulate_keystrokes(ui.window, step);
            if selected(ui) == before {
                break;
            }
        }
    }
    panic!("no row {key}, the selection is on {}", selected(ui));
}

fn text(ui: &Ui) -> String {
    let world = ui.host.world();
    let text = world.read(Place::Config, FILE).expect("readable");
    text.expect("a config")
}

fn edits(ui: &mut Ui) -> bool {
    page(ui, |page| page.editor.is_some())
}

fn shown(ui: &mut Ui, name: &str) -> bool {
    ui.rows().iter().any(|row| row.trim() == name)
}

// ------------------------------------------------------------------ checks

pub fn beside(_: &mut Ui) {
    let mut ui = open();
    assert_eq!(ui.above(), "settings");
    let focused = |ui: &mut Ui| {
        ui.with(|shell, _, cx| {
            let (list, preview) = (shell.list.read(cx), shell.preview.read(cx));
            (list.focused, preview.focused)
        })
    };
    assert_eq!(
        focused(&mut ui),
        (false, false),
        "the settings have the keys"
    );
    // The list is still there, and a click on it goes back to it.
    ui.click(200., 300.);
    assert_eq!(ui.above(), "nothing");
    assert_eq!(focused(&mut ui), (true, false));
    ui.text(">rules");
    ui.keys("enter");
    assert!(page(&mut ui, |page| page.section == Section::Rules));
    ui.keys("tab");
    assert!(page(&mut ui, |page| page.section == Section::Actions));
    ui.keys("shift-tab shift-tab");
    assert!(page(&mut ui, |page| page.section == Section::Sources));
    ui.keys("escape");
    assert_eq!(ui.above(), "nothing");
}

pub fn undo(_: &mut Ui) {
    let mut ui = open();
    let before = text(&ui);
    let row_height = |ui: &mut Ui| ui.with(|_, _, cx| navgator_app::ui::Ui::get(cx).size.row);
    let normal = row_height(&mut ui);
    go(&mut ui, "look.density");
    ui.keys("left");
    assert!(row_height(&mut ui) < normal, "the list has it at once");
    assert!(text(&ui).starts_with("# Mine"), "{}", text(&ui));
    ui.keys("left");
    assert!(
        text(&ui).contains("compact"),
        "there is nothing further left"
    );
    go(&mut ui, "look.size");
    ui.keys("right right");
    assert_eq!(ui.host.config().look.size, 16.);
    ui.keys("cmd-z cmd-z cmd-z");
    assert_eq!(text(&ui), before, "every comment is back");
    assert_eq!(row_height(&mut ui), normal);
    assert!(ui.toast().contains("Row height"), "{}", ui.toast());
    ui.keys("cmd-z");
    assert!(ui.toast().contains("nothing left"));
    ui.keys("cmd-shift-z");
    assert!(row_height(&mut ui) < normal);

    // Someone else saves another setting. Only ours goes back.
    let theirs = format!("{}\n[list]\ngroup = true\n", text(&ui));
    ui.host.write_config(&theirs).expect("valid");
    ui.settle();
    ui.keys("cmd-z");
    let config = ui.host.config();
    assert!(config.list.group);
    assert_eq!(row_height(&mut ui), normal);
    // The page can close in between.
    ui.keys("cmd-shift-z escape cmd-, cmd-z");
    assert_eq!(row_height(&mut ui), normal);
}

pub fn search(_: &mut Ui) {
    let mut ui = open();
    ui.text("row height");
    assert_eq!(selected(&mut ui), "look.density");
    ui.keys("cmd-a backspace");
    ui.text("key everywhere");
    assert_eq!(selected(&mut ui), "app.hotkey", "it is in another section");
    ui.keys("cmd-a backspace");
    ui.text("keyboard hide");
    ui.keys("enter");
    assert!(!ui.host.config().app.hide_on_blur);
    ui.shot("settings-search");
    ui.keys("cmd-a backspace");
    ui.text("whale");
    assert_eq!(page(&mut ui, |page| rows(page).count()), 0);
    ui.keys("escape");
    assert_eq!(ui.above(), "settings", "first the search goes");
    assert!(page(&mut ui, |page| !page.searches()));
    ui.keys("escape");
    assert_eq!(ui.above(), "nothing");
}

pub fn sources(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Sources);
    let harbor = row(&mut ui, "source:1").expect("the second source");
    assert_eq!(harbor.value, "6 items");
    assert!(harbor.about.contains("~/harbor"), "{}", harbor.about);
    assert!(shown(&mut ui, "gull"));
    go(&mut ui, "source:1");
    ui.keys("right");
    assert!(!shown(&mut ui, "gull"), "off, its items are gone");
    assert!(row(&mut ui, "source:1").is_some_and(|row| row.off));
    ui.keys("left");
    assert!(shown(&mut ui, "gull"));
    assert!(!text(&ui).contains("off"), "{}", text(&ui));

    // Another name, and an option that no field had a value for.
    ui.keys("enter");
    assert!(edits(&mut ui));
    ui.keys("tab tab tab tab");
    ui.text("boats");
    ui.shot("settings-source");
    ui.keys("enter");
    assert!(!edits(&mut ui));
    let source = ui.host.config().sources[1].clone();
    assert_eq!(source.name(), "boats");
    assert_eq!(source.options.len(), 1, "no default is written: {source:?}");
    assert!(text(&ui).contains("# The harbor"), "{}", text(&ui));

    ui.keys("alt-up");
    assert_eq!(selected(&mut ui), "source:0", "the selection goes along");
    assert_eq!(ui.host.config().sources[0].name(), "boats");
    ui.keys("cmd-backspace");
    assert_eq!(ui.host.config().sources.len(), 1);
    ui.keys("cmd-backspace");
    assert!(ui.host.config().sources.is_empty(), "not the default ones");
    ui.keys("cmd-z cmd-z");
    assert_eq!(ui.host.config().sources.len(), 2);
}

pub fn new_source(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Sources);
    assert!(
        row(&mut ui, "offer:harbor:~/harbor").is_none(),
        "a source has it already"
    );
    assert!(row(&mut ui, "offer:harbor:~/docks").is_some());
    go(&mut ui, "add:harbor");
    ui.keys("enter");
    let found = |ui: &mut Ui| {
        editor(ui, |editor| {
            let trial = editor.trial.as_ref();
            trial.map(|trial| (trial.found(), trial.news(), trial.problem.is_some()))
        })
    };
    assert_eq!(found(&mut ui), None, "there is nothing to look at yet");
    ui.keys("enter");
    assert!(edits(&mut ui), "the folder is missing");
    ui.text("~/nowhere");
    let (_, _, failed) = found(&mut ui).expect("it looked");
    assert!(failed);
    ui.shot("settings-source-fails");
    ui.keys("cmd-a backspace");
    ui.text("doc");
    ui.keys("down enter");
    let (what, news, failed) = found(&mut ui).expect("it looked");
    assert_eq!((what.as_str(), failed), ("6 repos", false));
    assert!(news.contains("harbor-labs/gull"), "{news}");
    assert_eq!(ui.host.config().sources.len(), 2, "nothing is saved");
    ui.keys("tab right right space");
    ui.shot("settings-source-new");
    ui.keys("enter");
    let config = ui.host.config();
    let source = config.sources.last().expect("a new one");
    assert_eq!(source.options["path"], "~/docks");
    assert_eq!(
        source.options["show"],
        serde_json::json!(["sail", "motor", "sunk"])
    );
    assert_eq!(selected(&mut ui), "source:2", "the new one is selected");

    // One click takes what the plugin found.
    ui.keys("cmd-z");
    go(&mut ui, "offer:harbor:~/docks");
    ui.keys("enter");
    assert_eq!(ui.host.config().sources.len(), 3);
    assert!(row(&mut ui, "offer:harbor:~/docks").is_none());
}

pub fn rules(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Rules);
    let archived = row(&mut ui, "rule:0").expect("the rule of the config");
    assert!(archived.about.starts_with("Hide"), "{}", archived.about);
    assert!(archived.about.contains("harbor-labs/wreck"));
    go(&mut ui, "add:rule");
    ui.keys("enter enter");
    assert!(edits(&mut ui), "a rule needs a search");
    ui.text("@harbor");
    ui.keys("down enter");
    let count = editor(&mut ui, |editor| {
        editor.matches.as_ref().map(|found| found.count)
    });
    assert_eq!(count, Some(8), "six boats and two of the demo");
    ui.shot("settings-rule");
    assert!(shown(&mut ui, "gull"));
    ui.keys("enter");
    assert!(!shown(&mut ui, "gull"));
    let rule = ui.host.config().rules[1].clone();
    assert_eq!(
        (rule.when.as_str(), rule.hide),
        ("@harbor-labs", Some(true))
    );

    // It becomes one that marks, and a rule without an effect is none.
    ui.keys("enter tab right enter");
    let problem = editor(&mut ui, |editor| editor.problem.clone());
    assert!(problem.is_some_and(|problem| problem.title.contains("nothing")));
    ui.keys("tab left tab");
    ui.text("sea, work");
    ui.keys("enter");
    let rule = ui.host.config().rules[1].clone();
    assert_eq!((rule.hide, rule.boost), (None, Some(5)));
    assert_eq!(rule.tags, ["sea", "work"]);
    assert!(shown(&mut ui, "gull"));
}

pub fn suggested_rule(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Rules);
    let key = "idea:is:remote kind:repo !is:mine !is:starred changed:>90d";
    let idea = row(&mut ui, key).expect("a suggestion");
    assert!(idea.about.contains("harbor-labs/pelican"), "{}", idea.about);
    assert!(row(&mut ui, "idea:is:archived").is_none(), "it is a rule");
    go(&mut ui, key);
    ui.shot("settings-rules");
    ui.keys("enter");
    assert!(!shown(&mut ui, "pelican") && shown(&mut ui, "gull"));
    assert!(row(&mut ui, key).is_none());
    ui.keys("cmd-z");
    assert!(shown(&mut ui, "pelican"));
}

pub fn hidden(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Rules);
    assert!(!shown(&mut ui, "wreck"));
    go(&mut ui, "lookup");
    ui.keys("enter");
    ui.text("wre");
    let look = |ui: &mut Ui| editor(ui, |editor| editor.fields.suggestions.all.clone());
    let found = look(&mut ui);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].about, "the rule is:archived");
    ui.shot("settings-hidden");
    ui.keys("enter");
    assert!(shown(&mut ui, "wreck"), "the word of the user is stronger");

    // By now it shows. The answer says so, and Enter goes there.
    assert!(look(&mut ui)[0].about.starts_with("it shows"));
    ui.keys("cmd-a backspace");
    ui.text("moon");
    assert_eq!(look(&mut ui)[0].about, "it shows, inside tidepool");
    ui.shot("settings-shown");
    ui.keys("enter");
    assert_eq!(ui.above(), "nothing");
    assert_eq!(ui.selected().trim(), "moon-phase");

    // Nobody brings the last one, so the sources are the place to look.
    section(&mut ui, Section::Rules);
    ui.keys("cmd-z");
    assert!(!shown(&mut ui, "wreck"));
    go(&mut ui, "lookup");
    ui.keys("enter");
    ui.text("submarine");
    assert_eq!(look(&mut ui)[0].label, "No source brings this");
    ui.keys("enter");
    assert!(page(&mut ui, |page| page.section == Section::Sources));
}

pub fn own(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Actions);
    let first = row(&mut ui, "action:0").expect("the action of the config");
    assert_eq!(first.about, "lang:rust · cargo test");
    assert!(matches!(&first.control, Control::Keys(keys) if keys.len() == 1));
    go(&mut ui, "add:action");
    ui.keys("enter");
    ui.text("Run the tests");
    ui.keys("enter");
    assert!(edits(&mut ui), "it has nothing to run");
    ui.keys("tab tab");
    ui.text("open -a 'My Editor' {path}");
    ui.keys("tab tab");
    ui.text("kind:repo");
    ui.shot("settings-action");
    ui.keys("enter");
    let action = ui.host.config().actions[1].clone();
    assert_eq!(action.id, "run-the-tests");
    assert_eq!(action.run, ["open", "-a", "My Editor", "{path}"]);
    assert!(!action.terminal && !text(&ui).contains("terminal = false"));

    section(&mut ui, Section::Previews);
    assert!(
        row(&mut ui, "tab:harbor/site").is_some_and(|row| row.label == "Harbor"),
        "no name of one item"
    );
    go(&mut ui, "tab:harbor/cargo");
    ui.keys("enter");
    assert_eq!(ui.host.config().preview.off, ["harbor/cargo"]);
    ui.keys("enter");
    assert!(ui.host.config().preview.off.is_empty());
    go(&mut ui, "add:preview");
    ui.keys("enter");
    ui.text("Log");
    ui.keys("tab tab");
    ui.text("git log");
    ui.keys("enter");
    assert_eq!(ui.host.config().previews[0].run, ["git", "log"]);
    ui.shot("settings-previews");
}

pub fn keys(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Keys);
    go(&mut ui, "key:themes");
    ui.keys("enter");
    ui.shot("settings-key-recording");
    ui.keys("escape");
    assert_eq!(ui.above(), "settings", "escape only stops the recording");
    ui.keys("enter x");
    let problem = page(&mut ui, |page| page.problem.clone());
    assert!(problem.is_some_and(|(_, problem)| problem.title.contains('X')));
    ui.keys("enter cmd-k");
    assert!(ui.host.config().keys.len() == 1, "it asks first");
    ui.shot("settings-key-taken");
    ui.keys("escape");
    assert_eq!(ui.host.config().keys.len(), 1);
    ui.keys("enter cmd-k enter");
    assert_eq!(ui.host.config().keys["cmd+k"], "themes");
    let shown = |ui: &mut Ui, key: &str| match row(ui, key).expect(key).control {
        Control::Keys(keys) => keys.iter().map(|key| key.chord.to_string()).collect(),
        _ => Vec::new(),
    };
    assert_eq!(shown(&mut ui, "key:themes"), ["cmd+k", "cmd+t"]);
    assert_eq!(shown(&mut ui, "key:actions"), ["ctrl+enter"]);
    ui.keys("cmd-backspace");
    assert_eq!(shown(&mut ui, "key:themes"), ["cmd+k"]);
    // The app uses them right away.
    ui.keys("escape cmd-k");
    assert_eq!(ui.above(), "themes");
    ui.keys("escape");
    section(&mut ui, Section::Keys);
    ui.keys("cmd-z cmd-z");
    assert_eq!(shown(&mut ui, "key:actions"), ["cmd+k", "ctrl+enter"]);
    assert_eq!(shown(&mut ui, "key:action/tests"), ["cmd+j"]);
    assert!(row(&mut ui, "key:action/horn").is_some(), "of a plugin");
    assert!(row(&mut ui, "key:action/row-7").is_none(), "too many");
    ui.text("row 7");
    assert!(
        row(&mut ui, "key:action/row-7").is_some(),
        "a search has it"
    );
}

pub fn find_key(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Keys);
    assert_eq!(selected(&mut ui), "keys.find");
    ui.keys("enter enter");
    let found = page(&mut ui, |page| {
        rows(page)
            .map(|row| row.key.to_string())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        found,
        ["keys.find", "key:open", "key:menu-pick", "key:confirm"]
    );
    ui.shot("settings-find-key");
    ui.keys("escape");
    assert!(page(&mut ui, |page| rows(page).count()) > 20);
}

pub fn hotkey(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::App);
    go(&mut ui, "app.hotkey");
    ui.keys("enter alt-n");
    assert_eq!(ui.host.config().app.hotkey, "alt+n");
    ui.keys("enter escape");
    assert_eq!(ui.host.config().app.hotkey, "alt+n");
    ui.keys("cmd-z");
    assert_eq!(ui.host.config().app.hotkey, "alt+space");
    // It sleeps while it is recorded, and only then.
    let asked = navgator_app::platform::asked_hotkey;
    ui.keys("enter");
    assert_eq!(asked(), "off");
    ui.click(200., 300.);
    assert_eq!((ui.above(), asked().as_str()), ("nothing", "alt+space"));
    section(&mut ui, Section::App);
    go(&mut ui, "app.hotkey");
    ui.keys("enter");
    ui.with(|shell, window, cx| shell.dismiss(false, window, cx));
    ui.settle();
    assert_eq!(asked(), "alt+space");
}

pub fn theme_files(_: &mut Ui) {
    let (mut ui, world) = open_with(CONFIG, size(px(1280.), px(800.)));
    ui.keys("cmd-,");
    let names = |ui: &mut Ui| {
        page(ui, |page| {
            let all = page.themes.all.iter();
            all.map(|theme| theme.id.clone()).collect::<Vec<_>>()
        })
    };
    assert_eq!(names(&mut ui).len(), 5);
    let copy = row(&mut ui, "look.theme").expect("the themes").more[0]
        .1
        .clone();
    ui.with(|shell, window, cx| {
        let Some(Overlay::Settings(page)) = &shell.overlay else {
            panic!("the settings are open");
        };
        page.clone().update(cx, |page, cx| copy(page, window, cx));
    });
    ui.settle();
    assert_eq!(ui.host.config().look.theme, "quiet-copy");
    assert_eq!(
        names(&mut ui).last().map(String::as_str),
        Some("quiet-copy")
    );
    let opened = ui.effects();
    assert!(
        matches!(&opened[..], [Effect::Launch { args, .. }]
            if args[1].ends_with("/config/themes/quiet-copy.toml")),
        "{opened:?}"
    );

    // The user saves other colors, and then a mistake.
    let file = "themes/quiet-copy.toml";
    let theme = world.read(Place::Config, file).expect("readable");
    let theme = theme.expect("it is there");
    // Light and dark: the app follows this Mac.
    let red = theme
        .lines()
        .map(|line| match line.trim_start().starts_with("canvas = ") {
            true => "canvas = \"#FF0000\"",
            false => line,
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(red, theme);
    let save = |ui: &mut Ui, text: &str| {
        world.write(Place::Config, file, text).expect("it writes");
        ui.host.tell(&Change::Themes);
        ui.settle();
    };
    let canvas = |ui: &mut Ui| ui.with(|_, _, cx| navgator_app::ui::Ui::get(cx).palette.canvas);
    let before = canvas(&mut ui);
    save(&mut ui, &red);
    assert_ne!(canvas(&mut ui), before);
    save(&mut ui, "id = 3");
    assert!(row(&mut ui, "theme:quiet-copy").is_some_and(|row| row.problem.is_some()));
    assert!(ui.toast().contains("mistake"), "{}", ui.toast());
    ui.shot("settings-theme-broken");
    save(&mut ui, &theme);
    ui.keys("cmd-z");
    assert_eq!(ui.host.config().look.theme, "quiet");
}

pub fn first_source(_: &mut Ui) {
    let (mut ui, _) = open_with("sources = []\n", size(px(1280.), px(800.)));
    assert!(ui.rows().is_empty());
    ui.text("tide");
    ui.keys("enter");
    assert_eq!(
        ui.above(),
        "nothing",
        "a search without a result adds no source"
    );
    ui.keys("cmd-a backspace enter");
    assert_eq!(ui.above(), "settings");
}

pub fn plugins(_: &mut Ui) {
    let (mut ui, world) = open_with(CONFIG, size(px(1280.), px(800.)));
    section(&mut ui, Section::Plugins);
    let raft = row(&mut ui, "plugin:raft").expect("also a broken one");
    assert!(raft.problem.is_some());
    let harbor = row(&mut ui, "plugin:harbor").expect("it is there");
    assert_eq!(harbor.value, "1 source · 2 previews · 1 action");
    ui.shot("settings-plugins");
    go(&mut ui, "plugin:harbor");
    ui.keys("enter");
    ui.text("gull, \"a, b\"");
    ui.keys("tab space");
    ui.shot("settings-plugin");
    ui.keys("enter");
    assert_eq!(
        ui.host.config().plugins["harbor"],
        serde_json::json!({ "first": ["gull", "a, b"], "quiet": true })
    );
    // In the order of the schema: first, quiet, berth, run.
    ui.keys("enter tab tab right tab");
    ui.text("tow --rope '3 m' {boat}");
    ui.shot("settings-plugin-command");
    ui.keys("enter");
    let harbor = ui.host.config().plugins["harbor"].clone();
    assert_eq!(harbor["berth"], "buoy", "a choice, also behind a reference");
    assert_eq!(
        harbor["run"],
        serde_json::json!(["tow", "--rope", "3 m", "{boat}"])
    );
    ui.keys("enter cmd-a backspace tab space tab left tab cmd-a backspace enter");
    assert!(
        ui.host.config().plugins.is_empty(),
        "nothing is left behind: {}",
        text(&ui)
    );

    go(&mut ui, "add:plugin");
    ui.keys("enter");
    ui.text("Tide table");
    ui.keys("enter");
    let manifest = world.read(Place::Config, "plugins/tide-table/plugin.toml");
    assert!(manifest.expect("readable").is_some());
    assert_eq!(ui.effects().len(), 1, "its folder opens");
    ui.keys("enter");
    ui.text("tide-table");
    ui.keys("enter");
    assert!(edits(&mut ui), "there is one with this name");
}

pub fn app(_: &mut Ui) {
    let (mut ui, world) = open_with(CONFIG, size(px(1280.), px(800.)));
    section(&mut ui, Section::App);
    ui.shot("settings-app");
    let login = |ui: &mut Ui| match row(ui, "app.login").expect("a Mac").control {
        Control::Switch { on, .. } => on,
        _ => panic!("a switch"),
    };
    let before = login(&mut ui);
    go(&mut ui, "app.login");
    ui.keys("enter");
    assert_ne!(login(&mut ui), before);
    ui.keys("enter");
    let size = |ui: &mut Ui| row(ui, "app.cache").expect("a cache").value;
    assert!(size(&mut ui).ends_with('B') || size(&mut ui).ends_with("bytes"));
    let sources = ui.host.catalog().sources.len();
    go(&mut ui, "app.cache");
    ui.keys("enter");
    assert_eq!(ui.host.catalog().sources.len(), sources);
    assert!(world.size(Place::Cache) > 0, "the lists are saved again");
    go(&mut ui, "app.sites");
    ui.keys("enter");
    let sure = row(&mut ui, "app.sites").expect("a row");
    assert!(sure.about.contains("cannot be undone"), "it asks once more");
    ui.keys("up down");
    let calm = row(&mut ui, "app.sites").expect("a row");
    assert!(!calm.about.contains("cannot be undone"));
    go(&mut ui, "app.config");
    ui.keys("enter");
    assert!(matches!(&ui.effects()[..], [Effect::Launch { args, .. }]
        if args[1].ends_with("/config.toml")));
    go(&mut ui, "app.terminal");
    ui.keys("enter");
    ui.text("open -a iTerm {script}");
    ui.keys("enter");
    let terminal = ui.host.config().app.terminal.clone();
    assert_eq!(terminal.map(|parts| parts.len()), Some(4));
}

pub fn mouse(_: &mut Ui) {
    let mut ui = open();
    // The section with the sources, in the column on the left.
    let left = 1280. * 0.38 + 60.;
    let row_height = 24.5;
    let top = 5. + 36.4 + 7.8;
    ui.click(left, top + (row_height + 1.1) * 2.5);
    assert!(page(&mut ui, |page| page.section == Section::Sources));
    ui.text("row");
    assert_eq!(selected(&mut ui), "look.density", "the search has the keys");
    ui.keys("escape");
    let window = ui.window;
    let at = gpui::point(px(200.), px(300.));
    ui.cx.simulate_event(
        window,
        gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-40.))),
            modifiers: Modifiers::default(),
            ..Default::default()
        },
    );
    assert_eq!(ui.above(), "settings", "the list scrolls below them");
    ui.with(|shell, window, cx| shell.command(Command::Back, window, cx));
    ui.settle();
    assert_eq!(ui.above(), "nothing");
}

pub fn narrow(_: &mut Ui) {
    let (mut ui, _) = open_with(CONFIG, size(px(480.), px(700.)));
    ui.keys("cmd-,");
    ui.shot("settings-narrow");
    section(&mut ui, Section::Sources);
    ui.shot("settings-narrow-sources");
    ui.keys("escape");
    assert_eq!(ui.above(), "nothing");
}

/// What another program saved, before the app has heard of it.
fn behind(world: &Memory, change: impl FnOnce(&str) -> String) -> String {
    let text = world.read(Place::Config, FILE).expect("readable");
    let text = change(&text.expect("a config"));
    world.write(Place::Config, FILE, &text).expect("it writes");
    text
}

const OTHER: &str = "[[sources]]\nplugin = \"harbor\"\npath = \"~/other\"\n\n# The harbor";

fn problem(ui: &mut Ui) -> String {
    let own = page(ui, |page| {
        page.problem.as_ref().map(|(_, one)| one.to_string())
    });
    own.unwrap_or_else(|| {
        let has = edits(ui);
        let one = has.then(|| editor(ui, |editor| editor.problem.clone()));
        one.flatten().map(|one| one.to_string()).unwrap_or_default()
    })
}

fn section_of(config: &str, at: Section) -> (Ui, Arc<Memory>) {
    let (mut ui, world) = open_with(config, size(px(1280.), px(800.)));
    section(&mut ui, at);
    (ui, world)
}

/// A form saves the entry that it opened, wherever it is by now.
pub fn same_entry(_: &mut Ui) {
    for hears in [true, false] {
        let (mut ui, world) = section_of(CONFIG, Section::Sources);
        go(&mut ui, "source:1");
        ui.keys("enter tab tab tab tab");
        ui.text("boats");
        let more = text(&ui).replace("# The harbor", OTHER);
        if hears {
            ui.host.write_config(&more).expect("valid");
            ui.settle();
        } else {
            behind(&world, |_| more.clone());
        }
        ui.keys("enter");
        let sources = ui.host.config().sources.clone();
        assert_eq!(sources.len(), 3);
        assert_eq!(sources[1].options["path"], "~/other");
        assert_eq!(sources[1].name, None, "hears: {hears}");
        assert_eq!(sources[2].options["path"], "~/harbor");
        assert_eq!(sources[2].name(), "boats", "hears: {hears}");
        assert_eq!(selected(&mut ui), "source:2", "the selection stays on it");
    }
}

/// Without the entry, or with two of them, nothing is written.
pub fn lost_entry(_: &mut Ui) {
    let gone = |text: &str| text.replace("~/harbor", "~/other");
    let twice = |text: &str| text.replace("# The harbor", &OTHER.replace("other", "harbor"));
    for way in ["gone", "twice"] {
        let change = |text: &str| match way {
            "gone" => gone(text),
            _ => twice(text),
        };
        // Its form, its switch, its removal and its place in the list.
        for (before, keys) in [
            ("enter tab tab tab tab b", "enter"),
            ("", "right"),
            ("", "cmd-backspace"),
            ("", "alt-up"),
        ] {
            let (mut ui, world) = section_of(CONFIG, Section::Sources);
            go(&mut ui, "source:1");
            if !before.is_empty() {
                ui.keys(before);
            }
            let now = behind(&world, change);
            ui.keys(keys);
            assert_eq!(text(&ui), now, "{way}, {keys}");
            assert!(!problem(&mut ui).is_empty(), "{way}, {keys}");
        }
    }
}

/// The entry is found, and what stands before it by now stays.
pub fn moved_entry(_: &mut Ui) {
    for (keys, count, rest) in [("cmd-backspace", 2, "~/other"), ("right", 3, "off = true")] {
        let (mut ui, world) = section_of(CONFIG, Section::Sources);
        go(&mut ui, "source:1");
        behind(&world, |text| text.replace("# The harbor", OTHER));
        ui.keys(keys);
        let sources = ui.host.config().sources.clone();
        assert_eq!(sources.len(), count);
        assert_eq!(sources[1].options["path"], "~/other");
        assert!(!sources[1].off && text(&ui).contains(rest), "{}", text(&ui));
    }
    // The same for a rule, which has no name either.
    let (mut ui, world) = section_of(CONFIG, Section::Rules);
    go(&mut ui, "rule:0");
    behind(&world, |text| {
        text.replacen(
            "[[rules]]",
            "[[rules]]\nwhen = \"@acorn\"\nhide = true\n\n[[rules]]",
            1,
        )
    });
    ui.keys("cmd-backspace");
    let rules = ui.host.config().rules.clone();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].when, "@acorn");
}

pub fn move_after_a_deletion(_: &mut Ui) {
    let (mut ui, world) = section_of(CONFIG, Section::Sources);
    go(&mut ui, "source:1");
    let now = behind(&world, |_| "[[sources]]\nplugin = \"demo\"\n".to_string());
    ui.keys("alt-up");
    assert_eq!(text(&ui), now);
    assert!(!problem(&mut ui).is_empty());
    // The row goes a moment later. The reason stays in sight.
    ui.host.reload_config().expect("valid");
    ui.settle();
    assert!(row(&mut ui, "source:1").is_none());
    let at = page(&mut ui, |page| page.problem.clone())
        .expect("the reason")
        .0;
    assert!(row(&mut ui, &at).is_some(), "it hangs at {at}");
}

pub fn keys_of_others(_: &mut Ui) {
    let add = |text: &str, line: &str| text.replace("[keys]\n", &format!("[keys]\n{line}\n"));
    let (mut ui, world) = section_of(CONFIG, Section::Keys);
    go(&mut ui, "key:themes");
    ui.keys("enter");
    behind(&world, |text| add(text, "\"cmd+9\" = \"actions\""));
    ui.keys("cmd-8");
    let keys = ui.host.config().keys.clone();
    assert_eq!(keys["cmd+8"], "themes");
    assert_eq!(keys["cmd+j"], "tests");
    assert_eq!(keys.get("cmd+9").map(String::as_str), Some("actions"));

    // The key itself went to something else, which the user has not seen.
    ui.keys("enter");
    let now = behind(&world, |text| add(text, "\"cmd+7\" = \"sort\""));
    ui.keys("cmd-7");
    assert_eq!(text(&ui), now);
    assert!(problem(&mut ui).contains("Sort"), "{}", problem(&mut ui));

    // The form of an action changes the same part of the file.
    let (mut ui, world) = section_of(CONFIG, Section::Actions);
    go(&mut ui, "action:0");
    ui.keys("enter");
    let keys = editor(&mut ui, |editor| {
        let mut all = editor.fields.all.iter();
        all.position(|one| one.plan.key == "#keys").expect("keys")
    });
    while editor(&mut ui, |editor| editor.fields.active) != keys {
        ui.keys("tab");
    }
    ui.keys("enter cmd-8");
    behind(&world, |text| add(text, "\"cmd+9\" = \"actions\""));
    ui.keys("tab enter");
    let keys = ui.host.config().keys.clone();
    assert_eq!(keys["cmd+8"], "tests");
    assert_eq!(keys.get("cmd+9").map(String::as_str), Some("actions"));
    // Removing the action takes its keys along, and no others.
    behind(&world, |text| add(text, "\"cmd+6\" = \"sort\""));
    ui.keys("cmd-backspace");
    let keys = ui.host.config().keys.clone();
    let left = keys.into_iter().collect::<Vec<_>>();
    let left = left.iter().map(|(key, name)| format!("{key} {name}"));
    assert_eq!(left.collect::<Vec<_>>(), ["cmd+6 sort", "cmd+9 actions"]);
}

pub fn undo_in_a_new_section(_: &mut Ui) {
    let mut ui = open();
    go(&mut ui, "look.density");
    ui.keys("left");
    let more = text(&ui).replace("[look]\n", "[look]\nmode = \"dark\"\n");
    ui.host.write_config(&more).expect("valid");
    ui.settle();
    ui.keys("cmd-z");
    let now = text(&ui);
    assert!(
        !now.contains("density") && now.contains("mode = \"dark\""),
        "{now}"
    );
}

/// Shift with = is + on many keyboards, which is a key of its own.
pub fn both_names_of_a_key(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Keys);
    go(&mut ui, "key:themes");
    ui.keys("enter cmd-shift-=");
    assert_eq!(ui.host.config().keys.len(), 1, "it asks first");
    ui.shot("settings-key-other-name");
    ui.keys("enter");
    assert_eq!(ui.host.config().keys["cmd++"], "themes");
    let shown = |ui: &mut Ui, key: &str| match row(ui, key).expect(key).control {
        Control::Keys(keys) => keys.iter().map(|key| key.chord.to_string()).collect(),
        _ => Vec::new(),
    };
    assert_eq!(shown(&mut ui, "key:bigger"), ["cmd+="]);
    ui.keys("escape cmd-shift-=");
    assert_eq!(ui.above(), "themes");
    ui.keys("escape");
    section(&mut ui, Section::Keys);
    ui.keys("cmd-z");
    go(&mut ui, "keys.find");
    ui.keys("enter cmd-shift-=");
    let found = page(&mut ui, |page| {
        rows(page)
            .map(|row| row.key.to_string())
            .collect::<Vec<_>>()
    });
    assert_eq!(found, ["keys.find", "key:bigger"]);
}

/// The settings use the keys of a menu, and their own ones win there.
pub fn menu_key_in_the_settings(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Keys);
    go(&mut ui, "key:menu-up");
    ui.keys("enter cmd-z");
    assert_eq!(ui.host.config().keys.len(), 1, "it says so first");
    ui.shot("settings-key-in-the-settings");
    ui.keys("enter");
    assert_eq!(ui.host.config().keys["cmd+z"], "menu-up");
    ui.keys("cmd-z");
    assert_eq!(ui.host.config().keys.len(), 1, "undo has it here");

    // Where a key does something else, no hint shows it.
    let config = CONFIG.replace("[keys]\n", "[keys]\n\"cmd+z\" = \"menu-pick\"\n");
    let (mut ui, _) = section_of(&config, Section::Look);
    ui.shot("settings-hint-of-the-settings");
}

pub fn hints_of_a_form(_: &mut Ui) {
    let mut ui = open();
    section(&mut ui, Section::Sources);
    go(&mut ui, "add:harbor");
    ui.keys("enter");
    let hint = |ui: &mut Ui, wanted: Command| {
        ui.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Settings(page)) => {
                let hints = page.read(cx).hinted(cx);
                let one = hints.iter().find(|(command, _)| *command == wanted);
                one.map(|(_, label)| label.to_string()).unwrap_or_default()
            }
            _ => panic!("the settings are open"),
        })
    };
    ui.text("doc");
    assert_eq!(hint(&mut ui, Command::Confirm), "Save");
    assert_eq!(hint(&mut ui, Command::Accept), "Next field");
    ui.keys("down");
    assert_eq!(hint(&mut ui, Command::Confirm), "Take it");
    assert_ne!(hint(&mut ui, Command::Accept), "Next field");
    ui.shot("settings-hint-suggestion");
    ui.keys("enter");
    assert_eq!(hint(&mut ui, Command::Confirm), "Save");

    ui.keys("escape");
    section(&mut ui, Section::Actions);
    go(&mut ui, "action:0");
    ui.keys("enter");
    let mut seen = Vec::new();
    for _ in 0..12 {
        seen.push(hint(&mut ui, Command::Confirm));
        ui.keys("tab");
    }
    assert!(seen.contains(&"Record a key".to_string()), "{seen:?}");
    while hint(&mut ui, Command::Confirm) != "Record a key" {
        ui.keys("tab");
    }
    ui.keys("enter");
    assert_eq!(hint(&mut ui, Command::Confirm), "", "each key is recorded");
    assert_eq!(hint(&mut ui, Command::Back), "Stop");
}

/// The config gets no value that is the default, and keeps what has a comment.
pub fn defaults_go(_: &mut Ui) {
    let mut ui = open();
    let before = text(&ui);
    go(&mut ui, "look.density");
    ui.keys("left");
    assert!(text(&ui).contains("compact"));
    ui.keys("right");
    assert_eq!(text(&ui), before);
    go(&mut ui, "look.size");
    ui.keys("right left");
    assert_eq!(text(&ui), before);
    let config = format!("# My look\n[look]\ndensity = \"compact\" # tight\n\n{CONFIG}");
    let (mut ui, _) = section_of(&config, Section::Look);
    go(&mut ui, "look.density");
    ui.keys("right");
    let now = text(&ui);
    assert!(now.contains("density = \"normal\" # tight"), "{now}");
}

/// The names of the sections scroll, and the one that is open is in sight.
pub fn low_sidebar(_: &mut Ui) {
    for (width, height) in [(480., 350.), (980., 360.)] {
        let (mut ui, _) = open_with(CONFIG, size(px(width), px(height)));
        ui.keys("cmd-,");
        ui.keys(&["cmd-="; 12].join(" "));
        for _ in Section::ALL {
            ui.keys("tab");
            let (at, list, one) = page(&mut ui, |page| {
                let at = Section::ALL.iter().position(|one| *one == page.section);
                let one = page.sidebar.bounds_for_item(at.expect("a section"));
                let one = one.expect("it is drawn") + page.sidebar.offset();
                (page.section, page.sidebar.bounds(), one)
            });
            assert!(
                list.bottom() < px(height - 30.),
                "above the footer: {list:?}"
            );
            let inside = one.top() >= list.top() && one.bottom() <= list.bottom();
            assert!(inside, "{at:?}: {one:?} in {list:?}");
            if at == Section::Actions {
                ui.shot(&format!("settings-low-{width}"));
            }
        }
    }
}

// ---------------------------------------------------------------- pictures

/// Every section, for the gallery of a theme.
pub fn pictures(look: &str, name: &str) {
    let look = look.split("[[sources]]").next().unwrap_or_default();
    let more =
        "[[previews]]\nid = \"log\"\ntitle = \"Log\"\nrun = [\"git\", \"log\", \"--oneline\"]\n";
    let config = format!("{look}\n{CONFIG}\n{more}").replace("~/harbor", "~/nowhere");
    let (mut ui, _) = open_with(&config, size(px(1280.), px(800.)));
    for one in Section::ALL {
        section(&mut ui, one);
        ui.picture(&format!("{name}-settings-{}", one.title().to_lowercase()));
        let (key, keys) = match one {
            Section::Sources => ("add:harbor", "enter d o w n"),
            Section::Rules => ("rule:0", "enter"),
            Section::Actions => ("action:0", "enter"),
            Section::Plugins => ("plugin:harbor", "enter tab"),
            Section::Keys => ("key:open-page", "enter cmd-k"),
            _ => continue,
        };
        go(&mut ui, key);
        ui.keys(if one == Section::Sources {
            "enter"
        } else {
            keys
        });
        if one == Section::Sources {
            ui.keys("down enter");
        }
        ui.picture(&format!(
            "{name}-settings-{}-open",
            one.title().to_lowercase()
        ));
        ui.keys("escape");
    }
}
