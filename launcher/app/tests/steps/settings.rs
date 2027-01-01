//! The settings page, on a host with a source that has a form, a plugin that is
//! broken and rules that hide things.

use crate::{demo::Handle, Ui};
use gpui::{point, px, size, Context, ScrollDelta, ScrollEvent, Window};
use navgator_core::{
    command::Command,
    config::{Config, FILE},
    host::{Change, Host},
    item::{Icon, Item, ItemId},
    plugin::{Action, Batch, Effect, Info, Plugin, Scan, Sink, Suggestion, Tab, Values},
    problem::Problem,
    world::{Job, Place, World},
};
use navgator_demo::{Demo, Memory, NOW};
use navgator_panel::{
    platform::asked_hotkey,
    shell::{
        settings::{Control, Editor, Row, Spot},
        Did, Filled, Overlay, Page, Section,
    },
    ui::Ui as Look,
};
use serde_json::{json, Value};
use std::{
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex},
    time::Duration,
};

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
            icon: Icon::glyph("\u{f13d}"),
            source: Some(json!({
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
            settings: Some(json!({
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
                    },
                    "crew": { "type": "integer", "minimum": 1, "maximum": 9 }
                },
                "definitions": { "Berth": { "oneOf": [
                    { "description": "At the shore.", "enum": ["pier"] },
                    { "description": "Out in the bay.", "enum": ["buoy"] }
                ] } }
            })),
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let first = settings["first"].as_array().into_iter().flatten();
        let sunk = first.filter_map(Value::as_str).any(|boat| boat == "wreck");
        if sunk {
            Err(Problem::new("The wreck cannot come first"))
        } else {
            Ok(())
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        let path = scan.options["path"].as_str().unwrap_or_default();
        if path.contains("nowhere") {
            return sink.done(Err(Problem::new(format!("There is no {path}"))
                .because("Nothing has this name.")
                .try_again()));
        }
        let boats = [
            ("gull", 3, "remote"),
            ("pelican", 200, "remote"),
            ("cormorant", 300, "remote"),
            ("wreck", 900, "remote archived"),
            ("puffin", 40, "remote"),
            ("tern", 60, "remote mine"),
        ];
        let boats = boats.map(|(name, days, flags)| {
            let id = ItemId::new(format!("boat:{path}/{name}"));
            Item {
                prefix: Some("harbor-labs/".to_string()),
                flags: flags.split(' ').map(str::to_string).collect(),
                changed: Some(NOW - days * 86_400),
                ..Item::new(id, "repo", name)
            }
        });
        sink.list(Ok(boats.to_vec()));
    }

    fn suggest(
        &self,
        _: Option<&Item>,
        _: &str,
        _: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        let text = values.get("path").map_or("", String::as_str);
        let mut all = vec![
            Suggestion::new("~/harbor").about("6 repos").icon("\u{f07b}"),
            Suggestion::new("~/docks").about("3 repos").icon("\u{f07b}"),
        ];
        all.retain(|one| one.value.contains(text) && one.value != text);
        sink.end(Ok(all));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let site = item.site.is_some().then(|| Tab::new("site", &item.name, ""));
        [Tab::new("cargo", "Cargo", "")].into_iter().chain(site).collect()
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

/// The settings beside the list, and the files below them.
struct Settings {
    ui: Ui,
    world: Arc<Memory>,
}

impl Deref for Settings {
    type Target = Ui;

    fn deref(&self) -> &Ui {
        &self.ui
    }
}

impl DerefMut for Settings {
    fn deref_mut(&mut self) -> &mut Ui {
        &mut self.ui
    }
}

fn sized(config: &str, width: f32, height: f32) -> Settings {
    let world = Arc::new(Memory::new(|job| job()).of(&navgator_product::PRODUCT).with(
        Place::Config,
        FILE,
        config,
    ));
    let plugins: Vec<Arc<dyn Plugin>> =
        vec![Arc::new(Demo::default()), Arc::new(Harbor), Arc::new(Broken)];
    let host = Host::start(Arc::clone(&world) as _, plugins);
    Settings { ui: Ui::on(host, Handle::default(), size(px(width), px(height))), world }
}

fn with(config: &str, section: Section) -> Settings {
    let mut page = sized(config, 1280., 800.);
    page.open(section);
    page
}

fn at(section: Section) -> Settings {
    with(CONFIG, section)
}

/// The keys page with every key in sight.
fn all_keys() -> Settings {
    let mut page = at(Section::Keys);
    page.keys("cmd-shift-right");
    page
}

impl Settings {
    fn open(&mut self, section: Section) {
        self.with(|shell, window, cx| shell.open_settings(section, window, cx));
        self.settle();
    }

    fn update<R>(
        &mut self,
        work: impl FnOnce(&mut Page, &mut Window, &mut Context<Page>) -> R,
    ) -> R {
        self.with(|shell, window, cx| match &shell.overlay {
            Some(Overlay::Settings(page)) => {
                page.clone().update(cx, |page, cx| work(page, window, cx))
            }
            _ => panic!("the settings are open"),
        })
    }

    fn section(&mut self) -> Section {
        self.update(|page, _, _| page.section)
    }

    fn row(&mut self, key: &str) -> Option<Row> {
        self.update(|page, _, _| {
            page.parts.iter().filter_map(|part| part.row()).find(|row| row.key == key).cloned()
        })
    }

    fn rows(&mut self) -> Vec<String> {
        self.update(|page, _, _| {
            page.parts.iter().filter_map(|part| Some(part.row()?.key.to_string())).collect()
        })
    }

    fn selected(&mut self) -> String {
        self.update(|page, _, _| page.row().map(|row| row.key.to_string()).unwrap_or_default())
    }

    /// Walk to a row with the arrow keys, as the user does, and press these there.
    fn go(&mut self, key: &str, keys: &str) {
        for step in ["down", "up"] {
            let mut before = String::new();
            while self.selected() != key && self.selected() != before {
                before = self.selected();
                let window = self.window;
                self.cx.simulate_keystrokes(window, step);
            }
        }
        assert_eq!(self.selected(), key, "there is such a row");
        self.keys(keys);
    }

    /// The form that is open.
    fn form<R>(&mut self, read: impl FnOnce(&Editor) -> R) -> R {
        self.update(|page, _, cx| read(page.editor.as_ref().expect("a form is open").read(cx)))
    }

    /// The button that Enter presses, when the user went to one.
    fn picked(&mut self) -> String {
        self.update(|page, _, _| page.picked.clone().unwrap_or_default().to_string())
    }

    fn edits(&mut self) -> bool {
        self.update(|page, _, _| page.editor.is_some())
    }

    /// Walk to a field of the form with Tab.
    fn field(&mut self, key: &str) {
        for _ in 0..12 {
            if self.form(|form| form.fields.field().is_some_and(|field| field.plan.key == key)) {
                return;
            }
            self.keys("tab");
        }
        panic!("the form has no {key}");
    }

    fn fill(&mut self, key: &str, text: &str) {
        self.field(key);
        self.text(text);
    }

    /// What went wrong, at a row or in the form.
    fn problem(&mut self) -> String {
        let problem = self.update(|page, _, cx| {
            let own = page.problem.as_ref().map(|(_, problem)| problem.clone());
            own.or_else(|| page.editor.as_ref()?.read(cx).problem.clone())
        });
        problem.map(|problem| problem.to_string()).unwrap_or_default()
    }

    /// The keys that a row shows.
    fn chords(&mut self, key: &str) -> Vec<String> {
        match self.row(key).expect(key).control {
            Control::Keys(keys) => keys.iter().map(|key| key.chord.to_string()).collect(),
            _ => Vec::new(),
        }
    }

    /// The keys of the config: `cmd+j tests`.
    fn bound(&self) -> Vec<String> {
        self.config().keys.iter().map(|(key, name)| format!("{key} {name}")).collect()
    }

    fn config(&self) -> Arc<Config> {
        self.host.config()
    }

    /// The config file.
    fn file(&self) -> String {
        self.world.read(Place::Config, FILE).expect("readable").expect("a config")
    }

    /// Another program saves the config, and the app has heard of it or not.
    fn saved_elsewhere(&mut self, text: &str, hears: bool) {
        self.world.write(Place::Config, FILE, text).expect("it writes");
        if hears {
            self.host.reload_config().expect("valid");
            self.settle();
        }
    }

    fn lists(&mut self, name: &str) -> bool {
        self.ui.rows().iter().any(|row| row.trim() == name)
    }

    fn row_height(&mut self) -> f32 {
        self.with(|_, _, cx| Look::get(cx).size.row)
    }
}

// ------------------------------------------------------------------ checks

pub fn beside(_: &mut Ui) {
    let mut page = at(Section::Look);
    let focused = |page: &mut Settings| {
        page.with(|shell, _, cx| (shell.list.read(cx).focused, shell.preview.read(cx).focused))
    };
    assert_eq!(focused(&mut page), (false, false), "the settings have the keys");
    // The list is still there, and a click on it goes back to it.
    page.click(200., 300.);
    assert_eq!((page.above(), focused(&mut page)), ("nothing", (true, false)));
    page.text(">rules");
    for (keys, section) in [
        ("enter", Section::Rules),
        ("ctrl-tab", Section::Actions),
        ("ctrl-shift-tab ctrl-shift-tab", Section::Sources),
    ] {
        page.keys(keys);
        assert_eq!(page.section(), section);
    }
    page.keys("escape");
    assert_eq!(page.above(), "nothing");
}

pub fn undo(_: &mut Ui) {
    let mut page = at(Section::Look);
    let normal = page.row_height();
    page.go("look.density", "left");
    assert!(page.row_height() < normal, "the list has it at once");
    assert!(page.file().starts_with("# Mine"), "{}", page.file());
    page.keys("left");
    assert!(page.file().contains("compact"), "there is nothing further left");
    page.go("look.size", "right right");
    assert_eq!(page.config().look.size, 16.);
    page.keys("cmd-z cmd-z cmd-z");
    assert_eq!(page.file(), CONFIG, "every comment is back");
    assert_eq!(page.row_height(), normal);
    assert!(page.toast().contains("Row height"), "{}", page.toast());
    page.keys("cmd-z");
    assert!(page.toast().contains("nothing left"));
    page.keys("cmd-shift-z");
    assert!(page.row_height() < normal);

    // Someone else saves another setting, also in the part that is new. Only
    // ours goes back.
    let theirs = page.file().replace("[look]\n", "[look]\nmode = \"dark\"\n");
    page.saved_elsewhere(&theirs, true);
    page.keys("cmd-z");
    let now = page.file();
    assert!(!now.contains("density") && now.contains("mode = \"dark\""), "{now}");
    // The page can close in between.
    page.keys("cmd-shift-z escape cmd-, cmd-z");
    assert_eq!(page.row_height(), normal);
}

/// The config gets no value that is the default, and keeps what has a comment.
pub fn defaults_go(_: &mut Ui) {
    let mut page = at(Section::Look);
    page.go("look.density", "left right");
    page.go("look.size", "right left");
    assert_eq!(page.file(), CONFIG);
    let config = format!("[look]\ndensity = \"compact\" # tight\nsize = 9\n\n{CONFIG}");
    let mut page = with(&config, Section::Look);
    page.go("look.density", "right");
    page.go("look.size", "left left");
    let now = page.file();
    assert!(now.contains("density = \"normal\" # tight\nsize = 8\n"), "{now}");
}

pub fn search(_: &mut Ui) {
    let mut page = at(Section::Look);
    for (text, key) in [
        ("row height", "look.density"),
        ("key everywhere", "app.hotkey"),
        ("launchagent", "app.login"),
    ] {
        page.keys("cmd-a backspace");
        page.text(text);
        assert_eq!(page.selected(), key, "also in another section");
    }
    page.keys("cmd-a backspace");
    page.text("keyboard hide");
    page.keys("enter");
    assert!(!page.config().app.hide_on_blur);
    page.shot("settings-search");
    page.keys("cmd-a backspace");
    page.text("whale");
    assert_eq!(page.rows(), ["found.clear", "found.file"], "only ways on");
    page.keys("escape");
    assert!(!page.update(|page, _, _| page.searches()), "first the search goes");
    page.keys("escape");
    assert_eq!(page.above(), "nothing");
}

pub fn sources(_: &mut Ui) {
    let mut page = at(Section::Sources);
    let harbor = page.row("source:1").expect("the second source");
    assert_eq!((&*harbor.value, &*harbor.about), ("6 items", "~/harbor"));
    page.go("source:1", "right");
    assert!(!page.lists("gull"), "off, its items are gone");
    assert!(page.row("source:1").is_some_and(|row| row.off));
    page.keys("left");
    assert!(page.lists("gull"));
    assert_eq!(page.file(), CONFIG);

    // Another name, and nothing for the fields that nobody touched.
    page.keys("enter");
    page.fill("name", "boats");
    page.shot("settings-source");
    page.keys("enter");
    assert!(!page.edits());
    let named = CONFIG.replace("path = \"~/harbor\"", "path = \"~/harbor\"\nname = \"boats\"");
    assert_eq!(page.file(), named);

    page.keys("alt-up");
    assert_eq!(page.selected(), "source:0", "the selection goes along");
    assert_eq!(page.config().sources[0].name(), "boats");
    page.keys("cmd-backspace cmd-backspace");
    assert!(page.config().sources.is_empty(), "not the default ones");
    page.keys("cmd-z cmd-z");
    assert_eq!(page.config().sources.len(), 2);
    page.text("harbor");
    assert_eq!(page.selected(), "source:0");
    page.keys("cmd-backspace");
    assert_eq!(page.config().sources.len(), 2, "in a search the key belongs to the text");

    // One that fails says why, and one that finds nothing says so.
    let config = "[[sources]]\nplugin = \"harbor\"\npath = \"~/nowhere\"\n\n";
    let mut page = with(&format!("{config}[[sources]]\nplugin = \"raft\"\n"), Section::Sources);
    assert!(page.row("source:0").is_some_and(|row| row.problem.is_some()));
    assert_eq!(page.row("source:1").expect("the raft").value, "0 items");
}

pub fn new_source(_: &mut Ui) {
    let mut page = at(Section::Sources);
    assert!(page.row("offer:harbor:~/harbor").is_none(), "a source has it already");
    page.go("add:harbor", "enter");
    let found = |page: &mut Settings| {
        page.form(|form| {
            let trial = form.trial.as_ref()?;
            Some((trial.found(), trial.news(), trial.problem.is_some()))
        })
    };
    assert_eq!(found(&mut page), None, "there is nothing to look at yet");
    page.keys("enter");
    assert!(page.edits(), "the folder is missing");
    page.text("~/nowhere");
    assert!(found(&mut page).expect("it looked").2, "it failed");
    page.shot("settings-source-fails");
    page.keys("cmd-a backspace");
    page.text("doc");
    page.keys("down enter");
    let (what, news, failed) = found(&mut page).expect("it looked");
    assert_eq!((&*what, failed), ("6 repos", false));
    assert!(news.contains("harbor-labs/gull"), "{news}");
    assert_eq!(page.file(), CONFIG, "nothing is saved");
    page.keys("tab right right space");
    page.shot("settings-source-new");
    page.keys("enter");
    let options = page.config().sources[2].options.clone();
    assert_eq!(json!(options), json!({"path": "~/docks", "show": ["sail", "motor", "sunk"]}));
    assert_eq!(page.selected(), "source:2", "the new one is selected");

    // One click takes what the plugin found.
    page.keys("cmd-z");
    page.go("offer:harbor:~/docks", "enter");
    assert_eq!(page.config().sources.len(), 3);
    assert!(page.row("offer:harbor:~/docks").is_none());
}

pub fn first_source(_: &mut Ui) {
    let mut page = sized("sources = []\n", 1280., 800.);
    assert!(page.ui.rows().is_empty());
    page.text("tide");
    page.keys("enter");
    assert_eq!(page.above(), "nothing", "a search without a result adds no source");
    page.keys("cmd-a backspace enter");
    assert_eq!(page.section(), Section::Sources);
}

pub fn rules(_: &mut Ui) {
    let mut page = at(Section::Rules);
    let archived = page.row("rule:0").expect("the rule of the config");
    assert!(
        archived.about.starts_with("Hide · ") && archived.about.contains("harbor-labs/wreck"),
        "{}",
        archived.about
    );
    page.go("add:rule", "enter enter");
    assert!(page.edits(), "a rule needs a search");
    page.text("@harbor");
    page.keys("down enter");
    let count = page.form(|form| form.matches.as_ref().map(|found| found.count));
    assert_eq!(count, Some(8), "six boats and two of the demo");
    page.shot("settings-rule");
    page.keys("enter");
    assert!(!page.lists("gull"));
    let rule = page.config().rules[1].clone();
    assert_eq!((&**rule.when.text(), rule.hide), ("@harbor-labs", Some(true)));

    // It becomes one that marks, and a rule without an effect is none.
    page.keys("enter tab right enter");
    assert!(page.problem().contains("nothing"), "{}", page.problem());
    page.keys("tab left");
    page.fill("tags", "sea, work");
    page.keys("enter");
    let rule = page.config().rules[1].clone();
    assert_eq!((rule.hide, rule.boost, rule.tags.join(" ")), (None, Some(5), "sea work".into()));
    assert!(page.lists("gull"));
}

pub fn suggested_rule(_: &mut Ui) {
    let mut page = at(Section::Rules);
    let key = "idea:is:remote kind:repo !is:mine !is:starred changed:>90d";
    let idea = page.row(key).expect("a suggestion");
    assert!(idea.about.contains("harbor-labs/pelican"), "{}", idea.about);
    assert!(page.row("idea:is:archived").is_none(), "it is a rule");
    page.shot("settings-rules");
    page.go(key, "enter");
    assert!(!page.lists("pelican") && page.lists("gull"));
    assert!(page.row(key).is_none());
    page.keys("cmd-z");
    assert!(page.lists("pelican"));
}

pub fn hidden(_: &mut Ui) {
    let mut page = at(Section::Rules);
    let look = |page: &mut Settings, text: &str| {
        page.keys("cmd-a backspace");
        page.text(text);
        let all = page.form(|form| form.fields.suggestions.all.clone());
        let told = all.iter().map(|one| format!("{}: {}", one.label, one.about));
        told.collect::<Vec<_>>().join("\n")
    };
    page.go("lookup", "enter");
    assert!(look(&mut page, "harbor-labs").starts_with("harbor-labs/wreck"), "first the hidden");
    assert_eq!(look(&mut page, "wre"), "harbor-labs/wreck: the rule is:archived");
    page.shot("settings-hidden");
    page.keys("enter");
    assert!(page.lists("wreck"), "the word of the user is stronger");
    // By now it shows. The answer says so, and Enter goes there.
    assert_eq!(look(&mut page, "wre"), "harbor-labs/wreck: it shows");
    assert_eq!(look(&mut page, "moon"), "moon-phase: it shows, inside tidepool");
    page.shot("settings-shown");
    page.keys("enter");
    assert_eq!((page.above(), page.ui.selected().trim()), ("nothing", "moon-phase"));

    // Nobody brings the last one, so the sources are the place to look.
    page.open(Section::Rules);
    page.keys("cmd-z");
    assert!(!page.lists("wreck"));
    page.go("lookup", "enter");
    assert_eq!(look(&mut page, "submarine"), "No source brings this: see the sources");
    page.keys("enter");
    assert_eq!(page.section(), Section::Sources);

    // Enter does what the answer on the screen says, also when it is old.
    page.open(Section::Rules);
    page.go("lookup", "enter");
    look(&mut page, "wre");
    page.keys("enter");
    assert_eq!(look(&mut page, "wre"), "harbor-labs/wreck: it shows");
    let wreck = page.form(|form| ItemId::new(&form.fields.suggestions.all[0].value));
    page.host.mark(&wreck, |mark| mark.hidden = None).expect("it writes");
    page.settle();
    assert!(!page.lists("wreck"));
    page.keys("enter");
    assert_eq!(page.host.marked(&wreck).hidden, None);
}

pub fn own(_: &mut Ui) {
    let mut page = at(Section::Actions);
    let first = page.row("action:0").expect("the action of the config");
    assert_eq!(first.about, "lang:rust · cargo test");
    assert_eq!(page.chords("action:0"), ["cmd+j"]);
    page.go("add:action", "enter");
    page.text("Tests");
    page.keys("enter");
    assert!(page.problem().contains("nothing to do"));
    page.fill("run", "open -a 'My Editor' {path}");
    page.fill("when", "kind:repo");
    page.shot("settings-action");
    page.keys("enter");
    let config = page.config();
    let action = json!(config.actions[1]);
    let run = ["open", "-a", "My Editor", "{path}"];
    let wanted = json!({"id": "tests-2", "label": "Tests", "when": "kind:repo", "run": run});
    assert_eq!(action, wanted);

    page.open(Section::Previews);
    let site = page.row("tab:harbor/site").expect("a preview of the plugin");
    assert_eq!(site.label, "Harbor", "no name of one item");
    page.go("tab:harbor/cargo", "enter");
    assert_eq!(page.config().preview.off, ["harbor/cargo"]);
    page.keys("enter");
    assert!(page.config().preview.off.is_empty());
    page.go("add:preview", "enter");
    page.text("Log");
    page.fill("run", "git log");
    page.keys("enter");
    assert_eq!(page.config().previews[0].run, ["git", "log"]);
    page.shot("settings-previews");

    // What cannot be undone asks first, also when the user only tries it.
    let config = CONFIG.replace("terminal = true", "confirm = \"Sure?\"");
    let mut page = with(&config, Section::Actions);
    page.go("action:0", "enter");
    page.field("#try");
    for runs in [0, 1] {
        page.keys("enter");
        assert_eq!(page.effects().len(), runs);
    }
}

pub fn keys(_: &mut Ui) {
    let mut page = all_keys();
    page.go("key:themes", "enter");
    page.shot("settings-key-recording");
    page.keys("escape");
    assert_eq!(page.above(), "settings", "escape only stops the recording");
    page.keys("enter x");
    assert!(page.problem().contains('X'));
    page.keys("enter cmd-k");
    page.shot("settings-key-taken");
    assert_eq!(page.bound(), ["cmd+j tests"], "it asks first");
    page.keys("escape");
    assert_eq!(page.bound(), ["cmd+j tests"]);
    page.keys("enter cmd-k enter");
    assert_eq!(page.bound(), ["cmd+j tests", "cmd+k themes"]);
    assert_eq!(page.chords("key:themes"), ["cmd+k", "cmd+t"]);
    assert_eq!(page.chords("key:actions"), ["ctrl+enter"]);
    page.keys("cmd-backspace");
    assert_eq!(page.chords("key:themes"), ["cmd+k"]);
    // The app uses them right away.
    page.keys("escape cmd-k");
    assert_eq!(page.above(), "themes");
    page.keys("escape");
    page.open(Section::Keys);
    page.keys("cmd-z cmd-z");
    assert_eq!(page.chords("key:actions"), ["cmd+k", "ctrl+enter"]);
    assert_eq!(page.chords("key:action/tests"), ["cmd+j"]);
    assert!(page.row("key:action/horn").is_some(), "of a plugin");
    assert!(page.row("key:action/row-7").is_none(), "too many");
    page.text("row 7");
    assert!(page.row("key:action/row-7").is_some(), "a search has it");
    // One letter finds more than a frame can draw.
    page.keys("cmd-a backspace o");
    let some = page.rows().len();
    page.go("found.more", "enter");
    assert!(page.rows().len() > some && page.row("found.more").is_none());
}

pub fn find_key(_: &mut Ui) {
    let mut page = all_keys();
    // Shift with = is + on many keyboards, which is a key of its own.
    for (keys, found) in [
        ("enter enter", &["key:open", "key:menu-pick", "key:confirm"][..]),
        ("enter cmd-shift-=", &["key:bigger"]),
    ] {
        page.go("keys.find", keys);
        assert_eq!(page.rows()[1..], *found);
        assert_eq!(page.selected(), found[0], "Enter gives it another key");
    }
    page.shot("settings-find-key");
    page.keys("escape");
    assert!(page.rows().len() > 20);
    page.keys("enter enter ctrl-tab ctrl-shift-tab");
    assert!(page.rows().len() > 20, "another section forgets the key");
}

pub fn hotkey(_: &mut Ui) {
    let mut page = at(Section::App);
    // A key that every text needs is none for everywhere.
    for keys in ["enter alt-n", "enter escape", "enter x"] {
        page.go("app.hotkey", keys);
        assert_eq!((&*page.config().app.hotkey, &*asked_hotkey()), ("alt+n", "alt+n"));
    }
    page.keys("cmd-z");
    assert_eq!(page.config().app.hotkey, "alt+space");
    // It sleeps while it is recorded, and only then.
    for hides in [false, true] {
        page.open(Section::App);
        page.go("app.hotkey", "enter");
        assert_eq!(asked_hotkey(), "off");
        match hides {
            true => page.with(|shell, window, cx| shell.dismiss(false, window, cx)),
            false => page.click(200., 300.),
        }
        page.settle();
        assert_eq!(asked_hotkey(), "alt+space");
    }
}

pub fn theme_files(_: &mut Ui) {
    let mut page = at(Section::Look);
    let copy = page.row("look.theme").expect("the themes").more[0].1.clone();
    page.update(|page, window, cx| copy(page, window, cx));
    page.settle();
    assert_eq!(page.config().look.theme, "quiet-copy");
    let themes = page.host.themes();
    let names = themes.all().iter().map(|theme| theme.id.as_str()).collect::<Vec<_>>();
    assert_eq!((names.len(), names[5]), (6, "quiet-copy"));
    let file = "themes/quiet-copy.toml";
    assert_opens(&mut page, file);

    // The user saves other colors, and then a mistake.
    let theme = page.world.read(Place::Config, file).expect("readable").expect("it is there");
    // Light and dark: the app follows this Mac.
    let red = theme.lines().map(|line| match line.trim_start().starts_with("canvas = ") {
        true => "canvas = \"#FF0000\"\n".to_string(),
        false => format!("{line}\n"),
    });
    let red = red.collect::<String>();
    let save = |page: &mut Settings, text: &str| {
        page.world.write(Place::Config, file, text).expect("it writes");
        page.host.tell(&Change::Themes);
        page.settle();
        page.with(|_, _, cx| Look::get(cx).palette.canvas)
    };
    assert_ne!(save(&mut page, &red), save(&mut page, &theme));
    save(&mut page, "id = 3");
    assert!(page.row("theme:quiet-copy").is_some_and(|row| row.problem.is_some()));
    assert!(page.toast().contains("mistake"), "{}", page.toast());
    page.shot("settings-theme-broken");
    save(&mut page, &theme);
    page.keys("cmd-z");
    assert_eq!(page.config().look.theme, "quiet");
}

/// This file, and nothing else, opened in the editor of the user.
fn assert_opens(page: &mut Settings, file: &str) {
    let opened = page.effects();
    let fits = matches!(&opened[..], [Effect::Edit { path, .. }] if path.ends_with(file));
    assert!(fits, "{opened:?}");
}

pub fn plugins(_: &mut Ui) {
    let mut page = at(Section::Plugins);
    assert!(page.row("plugin:raft").is_some_and(|raft| raft.problem.is_some()));
    let harbor = page.row("plugin:harbor").expect("it is there");
    assert_eq!(harbor.value, "1 source · 2 previews · 1 action");
    page.shot("settings-plugins");
    let set = |page: &Settings| page.config().plugins.get("harbor").cloned().unwrap_or_default();
    page.go("plugin:harbor", "enter");
    page.shot("settings-plugin");
    page.keys("cmd-alt-z");
    assert!(page.edits(), "nothing to discard, and nothing to remove");
    // A text is saved when the user rests, and a choice at once.
    page.text("gull, \"a, b\"");
    page.wait(Duration::from_millis(700));
    assert_eq!(set(&page), json!({ "first": ["gull", "a, b"] }));
    page.keys("tab space");
    assert_eq!(set(&page)["quiet"], true);
    page.shot("settings-plugin-changed");
    // What does not fit is not saved, and the field says why.
    for (key, text, why) in
        [("crew", "12", "a whole number from 1 up to 9"), ("first", "wreck", "cannot come")]
    {
        page.field(key);
        page.keys("cmd-a");
        page.text(text);
        page.keys("tab");
        assert!(page.form(|form| form.fields.wrong.iter().any(|(_, text)| text.contains(why))));
    }
    page.shot("settings-plugin-wrong");
    assert_eq!(set(&page), json!({ "first": ["gull", "a, b"], "quiet": true }));
    page.keys("enter");
    assert!(page.edits(), "the form stays for what is wrong");
    // Discard is one change more, which can be undone too.
    page.keys("cmd-alt-z");
    assert_eq!(page.file(), CONFIG);
    assert_eq!(page.form(|form| form.fields.wrong.len()), 0);
    page.keys("enter cmd-z");
    assert_eq!(set(&page)["quiet"], true);
    page.keys("cmd-z");
    assert_eq!(set(&page), json!({ "first": ["gull", "a, b"] }), "each change is a step");

    page.go("plugin:harbor", "enter");
    page.field("berth");
    page.keys("right");
    page.fill("run", "tow --rope '3 m' {boat}");
    page.shot("settings-plugin-command");
    // Also the last text, before the user rests.
    page.keys("escape");
    let harbor = set(&page);
    assert_eq!(harbor["berth"], "buoy", "a choice, also behind a reference");
    assert_eq!(harbor["run"], json!(["tow", "--rope", "3 m", "{boat}"]));
    // Another program changes it while the form is open. Discard leaves that.
    page.keys("enter");
    page.field("quiet");
    page.keys("space");
    let theirs = page.file().replace("berth = \"buoy\"", "berth = \"pier\"");
    page.saved_elsewhere(&theirs, true);
    page.keys("cmd-alt-z enter");
    assert_eq!((&set(&page)["berth"], &set(&page)["quiet"]), (&json!("pier"), &Value::Null));

    page.go("add:plugin", "enter");
    page.text("Tide table");
    page.keys("enter");
    let manifest = page.world.read(Place::Config, "plugins/tide-table/plugin.toml");
    assert!(manifest.expect("readable").is_some());
    assert_eq!(page.effects().len(), 1, "its folder opens");
    page.keys("enter");
    page.text("tide-table");
    page.keys("enter");
    assert!(page.edits(), "there is one with this name");
}

/// Every form that keeps "Add" or "Save".
pub fn drafts(_: &mut Ui) {
    let config =
        format!("{CONFIG}\n[[previews]]\nid = \"log\"\ntitle = \"Log\"\nrun = [\"log\"]\n");
    let saved = |page: &Settings| page.file();
    for (section, row, field) in [
        (Section::Sources, "add:harbor", "path"),
        (Section::Sources, "source:1", "path"),
        (Section::Rules, "add:rule", "when"),
        (Section::Rules, "rule:0", "tags"),
        (Section::Actions, "add:action", "run"),
        (Section::Actions, "action:0", "label"),
        (Section::Previews, "add:preview", "title"),
        (Section::Previews, "preview:0", "title"),
        (Section::Plugins, "add:plugin", "id"),
        (Section::App, "app.terminal", "terminal"),
    ] {
        let mut page = with(&config, section);
        page.go(row, "enter");
        let typed = |page: &mut Settings| {
            page.update(|page, _, cx| {
                page.editor.as_ref().expect("a form").read(cx).fields.typed(cx)
            })
        };
        let first = typed(&mut page);
        page.field(field);
        page.keys("cmd-a");
        page.text("reef");
        let changed = typed(&mut page);
        // It waits after Esc, in another section and with the page closed.
        for way in ["escape", "section", "close"] {
            match way {
                "escape" => page.keys("escape"),
                "section" => page.open(Section::Look),
                _ => page.command(Command::Back),
            }
            assert!(way == "close" || page.toast().contains("Not saved yet"), "{row}, {way}");
            page.open(section);
            page.go(row, "enter");
            assert_eq!(typed(&mut page), changed, "{row}, {way}");
        }
        if row == "action:0" {
            page.shot("settings-draft");
        }
        assert_eq!(saved(&page), config, "{row}: nothing is saved");
        page.keys("cmd-alt-z");
        assert_eq!(typed(&mut page), first, "{row}");
        page.keys("escape enter");
        assert_eq!(typed(&mut page), first, "{row}: what is discarded is gone");
    }
    // What is saved is no draft, and the keys of an action wait too.
    let mut page = at(Section::Actions);
    page.go("action:0", "enter");
    page.field("#keys");
    page.keys("enter cmd-u escape enter");
    page.field("#keys");
    page.keys("cmd-enter");
    page.field("label");
    page.keys("enter");
    assert_eq!(page.bound(), ["cmd+j tests", "cmd+u tests"]);
    page.keys("enter");
    assert!(!page.update(|page, _, cx| {
        page.hinted(cx).iter().any(|(command, _)| *command == Command::Discard)
    }));
}

pub fn in_its_file(_: &mut Ui) {
    let more = "\n[shortcuts]\n\"alt+h\" = \"lang:rust\"\n\n[look]\nmode = \"dark\"\n\n\
                [plugins.harbor]\nquiet = true\n\n[[preview.layouts]]\nwhen = \"is:worktree\"\n";
    let text = format!("{CONFIG}{more}").replace("when = \"lang:rust\"\n", "");
    let mut page = with(&text, Section::Look);
    let opened = |page: &mut Settings| match &page.effects()[..] {
        [Effect::Edit { path, line }] => {
            let name = path.rsplit('/').next().unwrap_or_default();
            format!("{name}:{}", line.map_or("", |line| text.lines().nth(line - 1).unwrap_or("?")))
        }
        other => panic!("{other:?}"),
    };
    for (section, row, at) in [
        (Section::Look, "look.mode", "config.toml:mode = \"dark\""),
        (Section::Sources, "source:1", "config.toml:[[sources]]"),
        (Section::Rules, "rule:0", "config.toml:[[rules]]"),
        (Section::Actions, "action:0", "config.toml:[[actions]]"),
        (Section::Previews, "layout:0", "config.toml:[[preview.layouts]]"),
        (Section::Plugins, "plugin:harbor", "config.toml:[plugins.harbor]"),
        (Section::Plugins, "plugin:raft", "plugin.toml:"),
        (Section::Keys, "yours:key:action/tests", "config.toml:\"cmd+j\" = \"tests\""),
        (Section::Keys, "shortcut:alt+h", "config.toml:\"alt+h\" = \"lang:rust\""),
        // These have their default.
        (Section::App, "app.hotkey", "config.toml:"),
        (Section::List, "views", "config.toml:"),
    ] {
        page.open(section);
        page.go(row, "cmd-o");
        assert_eq!(opened(&mut page), at, "{row}");
    }
    let said = page.toast();
    assert_eq!(said, "views is not in the config file, so it has its default");
    page.shot("settings-in-its-file");
    // In a form too, and not for what no file says.
    page.open(Section::Plugins);
    page.go("plugin:harbor", "enter cmd-o");
    assert_eq!(opened(&mut page), "config.toml:[plugins.harbor]");
    page.keys("escape");
    page.go("add:plugin", "cmd-o");
    assert!(page.effects().is_empty());
    page.open(Section::App);
    page.go("app.cache", "cmd-o");
    assert!(page.effects().is_empty());
    // Each row that could, has its place in the config.
    let schema = Config::json_schema();
    for section in Section::ALL {
        page.open(section);
        page.keys("cmd-shift-right");
        let rows = page.update(|page, _, _| {
            page.parts.iter().filter_map(|part| part.row().cloned()).collect::<Vec<_>>()
        });
        for row in rows {
            if let Some(Spot::Config(path)) = page.update(|page, _, _| page.spot_of(&row)) {
                let known = path.first().is_none_or(|part| !schema["properties"][part].is_null());
                assert!(known, "{} is in no part of the config", row.key);
            }
        }
    }
    // The menu of all actions: one of the user, a built-in one, one of a folder.
    page.keys("escape cmd-k cmd-o");
    assert_eq!(opened(&mut page), "config.toml:[[actions]]");
    page.shot("actions-in-its-file");
    page.keys("down cmd-o");
    assert!(page.effects().is_empty() && page.toast().contains("built in"), "{}", page.toast());
    page.keys("down cmd-o");
    assert_eq!(opened(&mut page), "plugin.toml:");
}

pub fn keys_of_a_plugin(_: &mut Ui) {
    let more = "\"cmd+h\" = \"horn\"\n\n[shortcuts]\n\"force-click\" = \"in:harbor\"\n\
                \"alt+h\" = { run = \"harbor:horn\", on = \"boat:x\" }\n\"alt+t\" = \"lang:rust\"\n";
    let keys = |page: &mut Settings| {
        page.form(|form| {
            let all = form.fields.all.iter().filter(|field| field.plan.key.starts_with("#key-"));
            let all = all.map(|field| format!("{}: {}", field.plan.label, field.plan.hint));
            all.collect::<Vec<_>>()
        })
    };
    for off in ["", "off = [\"harbor\"]\n"] {
        let mut page = with(&format!("{off}{CONFIG}{more}"), Section::Plugins);
        page.go("plugin:harbor", "enter");
        page.field("#key-0");
        page.shot(if off.is_empty() { "settings-plugin-keys" } else { "settings-plugin-keys-off" });
        let wanted = [
            "⌘H: Sound the horn, in the panel",
            "⌥H: Sound the horn: boat:x, in every app",
            "force click: Search in:harbor, in every app",
            "Add a key…: For an action of this plugin, in the panel or in every app",
        ];
        let count = if off.is_empty() { 4 } else { 3 };
        assert_eq!(keys(&mut page), wanted[..count], "a plugin that is off gets no new key");
        // Enter leads to the row of the key, where it can change and go.
        page.keys("enter");
        assert_eq!(
            (page.section(), page.selected()),
            (Section::Keys, "yours:key:action/horn".into())
        );
        page.keys("escape");
        assert_eq!((page.section(), page.selected()), (Section::Plugins, "plugin:harbor".into()));
        page.open(Section::Keys);
        page.text("keys harbor");
        let rows = page.rows();
        for key in ["key:action/horn", "shortcut:force-click", "shortcut:alt+h"] {
            assert!(rows.iter().any(|row| row == key), "{key} is not in {rows:?}");
        }
        assert!(!rows.iter().any(|row| row == "shortcut:alt+t"), "{rows:?}");
    }
    let mut page = at(Section::Plugins);
    page.go("plugin:harbor", "enter");
    page.field("#key-0");
    page.keys("enter");
    assert_eq!(page.rows(), ["key:action/horn"], "what can get one");
    page.shot("settings-plugin-add-key");
    page.keys("enter cmd-h");
    assert_eq!(page.bound(), ["cmd+h horn", "cmd+j tests"]);
    // The other answer to the one question: in every app, on the selected item.
    page.go("key:action/horn", "cmd-k");
    assert_eq!(page.picked(), "Key for every app…");
    page.keys("enter");
    page.keys("cmd-alt-h");
    let on = page.update(|page, _, _| page.item.as_ref().expect("a repo").id.to_string());
    let does = json!(page.config().shortcuts);
    assert_eq!(does, json!({ "cmd+alt+h": { "run": "horn", "on": on } }));
    assert_eq!(page.selected(), "shortcut:cmd+alt+h");
    page.shot("settings-plugin-every-app");
    page.keys("escape");
    assert_eq!(page.selected(), "plugin:harbor", "back where it began");

    // Tab goes to each field and round, and each one is in sight.
    let mut page = sized(CONFIG, 1000., 460.);
    page.open(Section::Plugins);
    page.go("plugin:harbor", "enter");
    let count = page.form(|form| form.fields.all.len());
    for at in (1..count).chain([0]) {
        page.keys("tab");
        assert_eq!(page.form(|form| form.fields.active), at);
        page.shot(&format!("settings-plugin-tab-{at}"));
    }
    page.keys("up");
    assert_eq!(page.form(|form| form.fields.active), count - 1);
    page.keys("escape");
    assert_eq!(page.selected(), "plugin:harbor");
}

pub fn app(_: &mut Ui) {
    let mut page = at(Section::App);
    page.shot("settings-app");
    let login = |page: &mut Settings| match page.row("app.login").expect("a Mac").control {
        Control::Switch { on, .. } => on,
        _ => panic!("a switch"),
    };
    let before = login(&mut page);
    page.go("app.login", "enter");
    assert_ne!(login(&mut page), before);
    page.keys("enter");
    let size = page.row("app.cache").expect("a cache").value;
    assert!(size.ends_with('B') || size.ends_with("bytes"), "{size}");
    let sources = page.host.catalog().sources.len();
    page.go("app.cache", "enter");
    assert_eq!(page.host.catalog().sources.len(), sources);
    assert!(page.world.size(Place::Cache) > 0, "the lists are saved again");
    for (keys, asks) in [("enter", true), ("up down", false)] {
        page.go("app.sites", keys);
        let about = page.row("app.sites").expect("a row").about;
        assert_eq!(about.contains("cannot be undone"), asks, "it asks once more, after {keys}");
    }
    page.go("app.config", "enter");
    assert_opens(&mut page, "/config.toml");
    page.go("app.terminal", "enter");
    page.text("open -a iTerm {script}");
    page.keys("enter");
    assert_eq!(page.config().app.terminal.as_ref().map(Vec::len), Some(4));
}

pub fn mouse(_: &mut Ui) {
    let mut page = at(Section::Look);
    // The section with the sources, in the column on the left.
    let (left, top, row) = (1280. * 0.38 + 60., 5. + 36.4 + 7.8, 24.5 + 1.1);
    page.click(left, top + row * 2.5);
    assert_eq!(page.section(), Section::Sources);
    page.text("row");
    assert_eq!(page.selected(), "look.density", "the search has the keys");
    page.keys("escape");
    let scroll = ScrollEvent {
        position: point(px(200.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
        ..ScrollEvent::default()
    };
    let window = page.window;
    page.cx.simulate_event(window, scroll);
    assert_eq!(page.above(), "settings", "the list scrolls below them");
    page.with(|shell, window, cx| shell.command(Command::Back, window, cx));
    page.settle();
    assert_eq!(page.above(), "nothing");
}

const OTHER: &str = "[[sources]]\nplugin = \"harbor\"\npath = \"~/other\"\n\n# The harbor";

/// A form, a switch, a removal and a move are for the entry that the user saw,
/// wherever it is by now.
pub fn same_entry(_: &mut Ui) {
    let more = CONFIG.replace("# The harbor", OTHER);
    for (hears, before, keys, after) in [
        (true, "enter tab tab tab tab b", "enter", "name = \"b\"\n\n[[rules]]"),
        (false, "enter tab tab tab tab b", "enter", "name = \"b\"\n\n[[rules]]"),
        (false, "", "right", "off = true\n\n[[rules]]"),
        (false, "", "cmd-backspace", ""),
    ] {
        let mut page = at(Section::Sources);
        page.go("source:1", before);
        page.saved_elsewhere(&more, hears);
        page.keys(keys);
        let now = page.file();
        if after.is_empty() {
            assert!(now.contains("~/other") && !now.contains("~/harbor"), "{now}");
        } else {
            assert_eq!(now, more.replace("\n\n[[rules]]", &format!("\n{after}")), "{keys}");
            assert_eq!(page.selected(), "source:2", "the selection stays on it");
        }
    }
    // The same for a rule, which has no name either.
    let mut page = at(Section::Rules);
    page.go("rule:0", "");
    let first = "[[rules]]\nwhen = \"@acorn\"\nhide = true\n\n[[rules]]";
    page.saved_elsewhere(&CONFIG.replacen("[[rules]]", first, 1), false);
    page.keys("cmd-backspace");
    let left = page.config().rules.iter().map(|rule| rule.when.clone()).collect::<Vec<_>>();
    assert_eq!(left, ["@acorn".into()]);
}

/// Without the entry, or with two of them, nothing is written.
pub fn lost_entry(_: &mut Ui) {
    for now in [
        CONFIG.replace("~/harbor", "~/other"),
        CONFIG.replace("# The harbor", &OTHER.replace("other", "harbor")),
        "[[sources]]\nplugin = \"demo\"\n".to_string(),
    ] {
        // Its form, its switch, its removal and its place in the list.
        for (before, keys) in [
            ("enter tab tab tab tab b", "enter"),
            ("", "right"),
            ("", "cmd-backspace"),
            ("", "alt-up"),
        ] {
            let mut page = at(Section::Sources);
            page.go("source:1", before);
            page.saved_elsewhere(&now, false);
            page.keys(keys);
            assert_eq!(page.file(), now, "{keys}");
            assert!(!page.problem().is_empty(), "{keys}");
            // The row goes a moment later. The reason stays in sight.
            page.saved_elsewhere(&now, true);
            assert!(!page.problem().is_empty(), "{keys}");
            if let Some((at, _)) = page.update(|page, _, _| page.problem.clone()) {
                assert!(page.row(&at).is_some(), "it hangs at {at}");
            }
        }
    }
}

/// Up past an entry that is no neighbor by now.
pub fn another_order(_: &mut Ui) {
    let mut page = at(Section::Sources);
    page.go("source:1", "");
    let more = CONFIG.replace("# The harbor", OTHER);
    page.saved_elsewhere(&more, false);
    page.keys("alt-up");
    assert_eq!(page.file(), more);
    assert!(page.problem().contains("order"), "{}", page.problem());
    // Once the app hears of it, the selection is where its entry is.
    page.saved_elsewhere(&more, true);
    assert_eq!(page.selected(), "source:2");

    // The app knows of another neighbor, but the rows on the screen do not.
    let mut page = at(Section::Sources);
    page.go("source:1", "");
    let other = CONFIG.replacen("plugin = \"demo\"", "plugin = \"harbor\"\npath = \"~/other\"", 1);
    page.saved_elsewhere(&other, false);
    page.host.reload_config().expect("valid");
    page.keys("alt-up");
    assert_eq!(page.file(), other);
}

pub fn keys_of_others(_: &mut Ui) {
    let add = |page: &mut Settings, line: &str| {
        let now = page.file().replace("[keys]\n", &format!("[keys]\n{line}\n"));
        page.saved_elsewhere(&now, false);
        now
    };
    let mut page = all_keys();
    page.go("key:themes", "enter");
    add(&mut page, "\"cmd+9\" = \"actions\"");
    page.keys("cmd-8");
    assert_eq!(page.bound(), ["cmd+8 themes", "cmd+9 actions", "cmd+j tests"]);

    // The key itself went to something else, which the user has not seen.
    page.keys("enter");
    let now = add(&mut page, "\"cmd+7\" = \"sort\"");
    page.keys("cmd-7");
    assert_eq!(page.file(), now);
    assert!(page.problem().contains("Sort"), "{}", page.problem());
    let now = add(&mut page, "\"cmd+t\" = \"sort\"");
    page.keys("cmd-backspace");
    assert_eq!(page.file(), now, "another command has the key by now");

    // The form of an action changes the same part of the file.
    let mut page = at(Section::Actions);
    page.go("action:0", "enter");
    page.field("#keys");
    page.keys("enter cmd-8");
    add(&mut page, "\"cmd+9\" = \"actions\"");
    page.keys("tab enter");
    assert_eq!(page.bound(), ["cmd+8 tests", "cmd+9 actions", "cmd+j tests"]);
    // The last one goes with Backspace, unless somebody else has it by now.
    page.keys("enter");
    page.field("#keys");
    page.keys("backspace tab enter");
    assert_eq!(page.bound(), ["cmd+8 tests", "cmd+9 actions"]);
    // Removing the action takes its keys along, and no others.
    add(&mut page, "\"cmd+6\" = \"sort\"");
    page.keys("cmd-backspace");
    assert_eq!(page.bound(), ["cmd+6 sort", "cmd+9 actions"]);
}

/// Shift with = is + on many keyboards, which is a key of its own.
pub fn both_names_of_a_key(_: &mut Ui) {
    let mut page = all_keys();
    page.go("key:themes", "enter cmd-shift-=");
    assert_eq!(page.bound(), ["cmd+j tests"], "it asks first");
    page.shot("settings-key-other-name");
    page.keys("enter");
    assert_eq!(page.bound(), ["cmd++ themes", "cmd+j tests"]);
    assert_eq!(page.chords("key:bigger"), ["cmd+="]);
    page.keys("escape cmd-shift-=");
    assert_eq!(page.above(), "themes");
}

/// Every group folds, and stays as the user left it while the app runs.
pub fn folds(_: &mut Ui) {
    let mut page = at(Section::Keys);
    let headings = ["fold:always", "fold:list", "fold:preview", "fold:menu", "fold:form"];
    let first = page.rows();
    assert_eq!(first[..3], ["keys.find", "fold:yours", "yours:key:action/tests"]);
    assert_eq!(first[3..8], headings, "the rest is folded: {first:?}");
    let list = page.row("fold:list").expect("a heading");
    assert!(list.value.contains(" commands, ") && list.value.contains(" keys"), "{}", list.value);
    page.shot("settings-keys");
    // Right unfolds, left goes to the heading first and then folds it.
    page.go("fold:list", "right");
    assert!(page.row("key:open").is_some() && page.row("key:themes").is_none());
    page.keys("down down left");
    assert_eq!(page.selected(), "fold:list");
    page.keys("left");
    assert!(page.row("key:open").is_none());
    page.keys("enter");
    assert!(page.row("key:open").is_some(), "Enter does both");
    page.shot("settings-keys-unfolded");
    // It is still there after the page closed.
    page.keys("escape cmd-,");
    page.open(Section::Keys);
    assert!(page.row("key:open").is_some());
    page.keys("cmd-shift-right");
    assert!(page.row("key:undo").is_some() && page.row("key:action/horn").is_some());
    page.go("key:undo", "cmd-shift-left");
    assert_eq!(page.selected(), "fold:settings", "the selection is on what is left");
    assert_eq!(page.rows().len(), 9, "{:?}", page.rows());
    page.keys("cmd-up");
    assert_eq!(page.selected(), "keys.find");
    page.keys("cmd-down");
    assert_eq!(page.selected(), "fold:actions");

    // A search sees through folds and leaves them alone.
    page.text("undo");
    assert_eq!(page.selected(), "key:undo", "this section comes first");
    assert_eq!(page.row("key:undo").expect("found").value, "In the settings");
    page.keys("escape");
    assert!(page.row("key:undo").is_none());
    // What leads to a folded row unfolds it.
    page.open(Section::Plugins);
    assert!(page.row("plugin:harbor").is_some(), "other sections start unfolded");
    page.go("fold:plugins", "left");
    assert!(page.row("plugin:harbor").is_none());
}

/// From a name to its key, another one and back, without the mouse.
pub fn keys_by_keyboard(_: &mut Ui) {
    let mut page = at(Section::Keys);
    page.text("themes");
    page.go("key:themes", "enter cmd-k enter");
    assert_eq!(page.chords("key:themes"), ["cmd+k", "cmd+t"]);
    page.keys("escape");
    let lost = page.row("yours:key:actions").expect("it lost a key");
    assert_eq!(lost.about, "⌘K does “Themes” now");
    page.shot("settings-keys-yours");
    page.go("yours:key:themes", "cmd-shift-backspace");
    assert_eq!(page.bound(), ["cmd+j tests"]);
    assert!(page.row("yours:key:actions").is_none(), "its key came back by itself");
}

/// Each button of each row, without the mouse.
pub fn by_keyboard(_: &mut Ui) {
    let mut page = at(Section::Plugins);
    page.keys("cmd-shift-right");
    page.go("plugin:harbor", "enter");
    assert!(page.edits(), "Enter configures it");
    page.shot("settings-configure");
    page.keys("escape");
    page.go("plugin:harbor", "cmd-k");
    assert_eq!(page.picked(), "Turn off");
    page.shot("settings-pick");
    page.keys("escape");
    assert_eq!((page.above(), &*page.picked()), ("settings", ""), "one step back");
    page.keys("cmd-k enter");
    assert_eq!(page.config().off, ["harbor"]);
    page.keys("cmd-k enter");
    assert!(page.config().off.is_empty(), "and on again");
    // A plugin without settings says so, and Enter leaves it.
    page.go("plugin:raft", "enter");
    let about = page.form(|form| form.about.clone());
    assert_eq!(about[0], ("Settings", "This plugin has none".to_string()));
    let hints = page.update(|page, _, cx| page.hinted(cx));
    assert_eq!(hints[0], (Command::Confirm, "Show it".into()), "only a new key is left to add");
    page.shot("settings-configure-nothing");
    page.keys("escape");
    assert!(!page.edits());
    // The arrows go around, and a letter goes on with the search.
    page.open(Section::Look);
    page.go("look.theme", "cmd-k");
    assert_eq!(page.picked(), "Copy as a new theme");
    page.keys("right");
    assert_eq!(page.picked(), "Open in its file");
    page.keys("right");
    assert_eq!(page.picked(), "Copy as a new theme", "and round at the end");
    page.keys("d");
    assert!(page.picked().is_empty() && page.update(|page, _, _| page.searches()));

    // Every row of every section: whatever has a button can be picked.
    page.keys("escape");
    for section in Section::ALL {
        page.open(section);
        page.keys("cmd-shift-right");
        for key in page.rows() {
            let row = page.row(&key).expect("it is there");
            let wanted = row.more.iter().map(|(name, _)| name.to_string());
            let wanted = wanted.collect::<Vec<_>>();
            let offers = page.update(|page, _, _| {
                let at =
                    page.parts.iter().position(|part| part.row().is_some_and(|row| row.key == key));
                page.at = at.expect("it is there");
                page.offers().into_iter().map(|(name, _)| name.to_string()).collect::<Vec<_>>()
            });
            assert!(wanted.iter().all(|name| offers.contains(name)), "{key}: {offers:?}");
            let mut names = offers.clone();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), offers.len(), "{key}: two with one name");
            // What only a control shows has a key of its own.
            if let Control::Button(_) = row.control {
                assert!(row.main().is_some(), "{key}: Enter does nothing");
            }
        }
    }
}

/// What the schema of the config knows, the page has too.
pub fn every_key(_: &mut Ui) {
    let more =
        "\n[shortcuts]\n\"alt+h\" = \"lang:rust\"\n\n[[preview.layouts]]\nwhen = \"is:worktree\"\n";
    let mut page = with(&format!("{CONFIG}{more}"), Section::Look);
    let mut rows = Vec::new();
    for section in Section::ALL {
        page.open(section);
        page.keys("cmd-shift-right");
        rows.append(&mut page.rows());
    }
    // What is a list or a table has a row for each entry.
    let entries = [
        ("sources", "source:0"),
        ("rules", "rule:0"),
        ("actions", "action:0"),
        ("previews", "add:preview"),
        ("keys", "key:open"),
        ("shortcuts", "shortcut:alt+h"),
        ("plugins", "plugin:harbor"),
        ("off", "plugin:harbor"),
        ("preview.off", "tab:harbor/cargo"),
        // The order and the rows of the tabs are set with the + beside them.
        ("preview.top", "tab:harbor/cargo"),
        ("preview.bottom", "tab:harbor/cargo"),
        ("preview.layouts", "layout:0"),
    ];
    let schema = Config::json_schema();
    let named = |part: &Value| {
        let part = if part["$ref"].is_null() { &part["allOf"][0] } else { part };
        let name = part["$ref"].as_str().and_then(|name| name.strip_prefix('#'));
        name.and_then(|name| schema.pointer(name)).cloned().unwrap_or_default()
    };
    let mut keys = Vec::new();
    for (key, part) in schema["properties"].as_object().expect("keys") {
        match named(part)["properties"].as_object() {
            Some(inside) => keys.extend(inside.keys().map(|inside| format!("{key}.{inside}"))),
            None => keys.push(key.clone()),
        }
    }
    assert!(keys.contains(&"app.input".to_string()) && keys.len() > 20, "{keys:?}");
    for key in keys {
        let entry = entries.iter().find(|(have, _)| *have == key);
        let row = entry.map_or(&*key, |(_, row)| row);
        assert!(rows.iter().any(|have| have == row), "{key} has no row");
        page.open(Section::Look);
        page.keys("cmd-a backspace");
        let section = Section::ALL.into_iter().find(|section| {
            page.open(*section);
            page.keys("cmd-shift-right");
            page.row(row).is_some()
        });
        let label = page.row(row).expect("a section has it").label.to_string();
        assert!(section.is_some());
        page.text(&label);
        assert!(page.row(row).is_some(), "the search for {label:?} does not find {row}");
        page.keys("escape");
    }
}

pub fn layout_and_lines(_: &mut Ui) {
    let mut page = at(Section::App);
    page.go("app.input", "right");
    assert_eq!(page.config().app.input.as_deref(), Some("com.apple.keylayout.ABC"));
    page.shot("settings-layout");
    page.keys("left");
    assert_eq!(page.file(), CONFIG, "yours stays, so there is nothing to say");
    page.open(Section::List);
    page.go("list.split", "enter");
    assert!(page.config().list.split);
    assert!(page.with(|shell, _, cx| shell.list.read(cx).ask.split), "the list has it at once");
    page.shot("settings-list");
    // One that is not turned on keeps its place.
    let mut page = with(&format!("[app]\ninput = \"com.reef.Tide\"\n\n{CONFIG}"), Section::App);
    let Control::Choice { all, on } = page.row("app.input").expect("a row").control else {
        panic!("a choice")
    };
    assert!(all[on].0.contains("not turned on"), "{}", all[on].0);
}

/// Also while a text has the keyboard.
pub fn remove_in_the_form(_: &mut Ui) {
    let mut page = at(Section::Rules);
    page.go("rule:0", "enter");
    page.shot("settings-form-remove");
    page.keys("cmd-shift-backspace");
    assert!(!page.edits() && page.config().rules.is_empty());
    page.keys("cmd-z");
    assert_eq!(page.file(), CONFIG);
    // A new one is not there yet.
    page.go("add:rule", "enter");
    page.keys("cmd-shift-backspace");
    assert!(page.edits());
}

/// The keys that work in every app stand on the same page.
pub fn shortcuts(_: &mut Ui) {
    let more = "\n[shortcuts]\n\"cmd+t\" = \"lang:rust\"\n\"alt+h\" = { run = \"harbor:horn\" }\n";
    let mut page = with(&format!("{CONFIG}{more}"), Section::Keys);
    let label = |page: &mut Settings, key: &str| page.row(key).expect(key).label.to_string();
    assert_eq!(label(&mut page, "shortcut:cmd+t"), "Search lang:rust");
    page.shot("settings-shortcuts");
    page.keys("cmd-shift-right");
    let themes = page.row("key:themes").expect("unfolded").about;
    assert!(themes.contains("every app"), "{themes}");
    page.go("shortcut:cmd+t", "enter alt-h");
    assert!(page.problem().contains("taken"), "{}", page.problem());
    page.keys("enter x");
    assert!(page.problem().contains("needs"), "{}", page.problem());
    page.keys("enter alt-r");
    assert_eq!(page.selected(), "shortcut:alt+r");
    let keys = |page: &Settings| page.config().shortcuts.keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&page), ["alt+h", "alt+r"]);
    page.keys("cmd-backspace");
    assert_eq!(keys(&page), ["alt+h"]);
    page.keys("cmd-z cmd-z");
    assert_eq!(keys(&page), ["alt+h", "cmd+t"]);
    // Pressing it says so too.
    page.go("keys.find", "enter alt-h");
    assert_eq!(page.rows()[1..], ["shortcut:alt+h"]);
}

/// What takes long is asked behind the page, which shows without it.
pub fn waits_for_nothing(_: &mut Ui) {
    let jobs = Arc::new(Mutex::new(Vec::<Job>::new()));
    let line = Arc::clone(&jobs);
    let world = Memory::new(move |job| line.lock().unwrap().push(job));
    let world = Arc::new(world.of(&navgator_product::PRODUCT).with(Place::Config, FILE, CONFIG));
    let plugins: Vec<Arc<dyn Plugin>> = vec![Arc::new(Demo::default()), Arc::new(Harbor)];
    let host = Host::start(Arc::clone(&world) as _, plugins);
    let ui = Ui::on(host, Handle::default(), size(px(1280.), px(800.)));
    let mut page = Settings { ui, world };
    let work = |page: &mut Settings| {
        // Each job can bring others.
        loop {
            let some = std::mem::take(&mut *jobs.lock().unwrap());
            if some.is_empty() {
                break;
            }
            some.into_iter().for_each(|job| job());
        }
        page.settle();
    };
    work(&mut page);
    page.open(Section::Rules);
    let rule = page.row("rule:0").expect("the rule shows before its count");
    assert!(rule.loading && rule.value.is_empty(), "{}", rule.value);
    work(&mut page);
    let rule = page.row("rule:0").expect("it is still there");
    assert!(!rule.loading && rule.value.ends_with("items"), "{}", rule.value);

    page.open(Section::Previews);
    assert!(page.row("tab:harbor/site").is_none(), "nobody has answered");
    work(&mut page);
    assert!(page.row("tab:harbor/site").is_some());
    // The next page knows it at once.
    page.keys("escape cmd-,");
    page.open(Section::Previews);
    assert!(page.row("tab:harbor/site").is_some());
    page.host.tell(&Change::Actions);
    page.settle();
    assert!(page.row("tab:harbor/site").is_some(), "the old answer holds until the new one");
    page.open(Section::Rules);
    assert!(page.row("rule:0").is_some_and(|rule| !rule.loading));
}

/// The settings use the keys of a menu, and their own ones win there.
pub fn menu_key_in_the_settings(_: &mut Ui) {
    let mut page = all_keys();
    page.go("key:menu-up", "enter cmd-z");
    assert_eq!(page.bound(), ["cmd+j tests"], "it says so first");
    page.shot("settings-key-in-the-settings");
    page.keys("enter");
    assert_eq!(page.bound(), ["cmd+j tests", "cmd+z menu-up"]);
    page.keys("cmd-z");
    assert_eq!(page.bound(), ["cmd+j tests"], "undo has it here");

    // Where a key does something else, no hint shows it.
    let config = CONFIG.replace("[keys]\n", "[keys]\n\"cmd+z\" = \"menu-pick\"\n");
    with(&config, Section::Look).shot("settings-hint-of-the-settings");
}

pub fn hints_of_a_form(_: &mut Ui) {
    let hints = |page: &mut Settings| {
        let hints = page.update(|page, _, cx| page.hinted(cx));
        hints.into_iter().map(|(_, label)| label).collect::<Vec<_>>().join(", ")
    };
    let mut page = at(Section::Sources);
    page.go("add:harbor", "enter");
    page.text("doc");
    assert_eq!(hints(&mut page), "Save, Next field, Discard, Close");
    page.keys("down");
    assert_eq!(hints(&mut page), "Take it, Back to the text");
    page.shot("settings-hint-suggestion");
    page.keys("enter");
    assert_eq!(hints(&mut page), "Save, Next field, Discard, Close");
    page.keys("escape");
    page.open(Section::Actions);
    page.go("action:0", "enter");
    page.field("#keys");
    assert_eq!(hints(&mut page), "Record a key, Next field, Close, In its file");
    page.keys("enter");
    assert_eq!(hints(&mut page), "Stop", "each key is recorded");
}

/// The names of the sections scroll, and the one that is open is in sight.
pub fn low_sidebar(_: &mut Ui) {
    for (width, height) in [(480., 350.), (980., 360.)] {
        let mut page = sized(CONFIG, width, height);
        page.keys("cmd-,");
        page.shot(&format!("settings-{width}"));
        page.keys(&["cmd-="; 12].join(" "));
        for _ in Section::ALL {
            page.keys("ctrl-tab");
            let (at, list, one) = page.update(|page, _, _| {
                let one = page.sidebar.bounds_for_item(page.section as usize);
                let one = one.expect("it is drawn") + page.sidebar.offset();
                (page.section, page.sidebar.bounds(), one)
            });
            assert!(list.bottom() < px(height - 30.), "above the footer: {list:?}");
            let inside = one.top() >= list.top() && one.bottom() <= list.bottom();
            assert!(inside, "{at:?}: {one:?} in {list:?}");
            if at == Section::Actions {
                page.shot(&format!("settings-low-{width}"));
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
    let mut page = sized(&config, 1280., 800.);
    for one in Section::ALL {
        page.open(one);
        let name = format!("{name}-settings-{}", one.title().to_lowercase());
        page.picture(&name);
        if one == Section::Keys {
            page.keys("cmd-shift-right");
        }
        // The form of a source takes a suggestion.
        let (key, keys) = match one {
            Section::Sources => ("add:harbor", vec!["enter", "down enter"]),
            Section::Rules => ("rule:0", vec!["enter"]),
            Section::Actions => ("action:0", vec!["enter"]),
            Section::Plugins => ("plugin:harbor", vec!["enter tab"]),
            Section::Keys => ("key:open-page", vec!["enter cmd-k"]),
            _ => continue,
        };
        page.go(key, "");
        keys.into_iter().for_each(|keys| page.keys(keys));
        page.picture(&format!("{name}-open"));
        page.keys("escape");
    }
}

/// Space, Tab, Home and End mean the same on the page and in a form.
pub fn one_meaning(_: &mut Ui) {
    let mut page = at(Section::List);
    page.go("list.group", "space");
    assert!(page.config().list.group, "Space switches");
    page.keys("space");
    assert!(!page.config().list.group);
    page.keys("home");
    assert_eq!(page.selected(), "list.sort");
    page.keys("end");
    assert_eq!(page.selected(), "views");
    page.keys("tab");
    assert_eq!(page.selected(), "list.sort", "round at the end");
    page.text("row");
    page.keys("space");
    page.text("h");
    assert!(page.update(|page, _, cx| page.search.read(cx).value() == "row h"), "a text goes on");
    page.keys("escape");

    // The buttons of a row are stops between it and the next one.
    page.open(Section::Plugins);
    page.go("plugin:harbor", "tab");
    assert_eq!((page.selected(), page.picked()), ("plugin:harbor".into(), "Turn off".into()));
    page.keys("space");
    assert_eq!(page.config().off, ["harbor"]);
    page.keys("shift-tab shift-tab");
    let before = page.selected();
    page.keys("tab");
    assert!(before != "plugin:harbor" && page.selected() != before || !page.picked().is_empty());

    // A number takes the arrows and digits.
    page.open(Section::Sources);
    page.go("add:harbor", "enter");
    page.field("depth");
    let depth = |page: &mut Settings| page.form(|form| form.fields.field().unwrap().value.clone());
    for (keys, want) in [
        ("1 2", json!(12)),
        ("right", json!(13)),
        ("backspace", json!(1)),
        ("7", json!(17)),
        ("left 4", json!(4)),
        ("backspace", Value::Null),
    ] {
        page.keys(keys);
        assert_eq!(depth(&mut page), want, "{keys}");
    }
    page.keys("ctrl-tab");
    assert_eq!(page.section(), Section::Rules, "also out of a form");

    // What was not found leaves two ways on.
    page.text("zzqx");
    page.shot("settings-not-found");
    page.keys("enter");
    assert!(!page.update(|page, _, _| page.searches()));
}

/// A row says what it does. How stands below the rows, for the one that counts.
pub fn says_how(_: &mut Ui) {
    let mut page = at(Section::Look);
    let how = |page: &mut Settings| {
        page.update(|page, _, cx| page.how(cx).unwrap_or_default().to_string())
    };
    page.go("look.mode", "");
    assert_eq!(how(&mut page), "NSAppearance");
    let row = page.row("look.mode").expect("it is there");
    assert_eq!(row.says().0, "Like the system follows the appearance of the window");
    // The mouse asks without taking the keyboard, until the next key.
    let over = |page: &mut Settings, key: Option<&str>| {
        page.update(|page, _, cx| {
            page.over = page
                .parts
                .iter()
                .position(|part| part.row().is_some_and(|row| Some(&*row.key) == key));
            cx.notify();
        });
    };
    page.go("look.density", "");
    assert_eq!(how(&mut page), "");
    over(&mut page, Some("look.mode"));
    assert_eq!((how(&mut page), page.selected()), ("NSAppearance".into(), "look.density".into()));
    page.keys("down");
    assert_ne!(how(&mut page), "NSAppearance");
    page.open(Section::Plugins);
    page.go("plugin:harbor", "enter");
    page.field("berth");
    assert!(how(&mut page).contains("Pier: At the shore."), "{}", how(&mut page));
}

/// A search is picked word by word, and its text says the same.
pub fn picks_a_search(_: &mut Ui) {
    let mut page = at(Section::Rules);
    page.go("add:rule", "enter");
    let labels = |page: &mut Settings| {
        page.form(|form| {
            let all = form.fields.suggestions.all.iter();
            all.map(|one| (one.label.clone(), one.about.clone())).collect::<Vec<_>>()
        })
    };
    let text = |page: &mut Settings| {
        page.update(|page, _, cx| {
            let editor = page.editor.as_ref().expect("a form is open").read(cx);
            editor.fields.all[0].text(cx)
        })
    };
    let pick = |page: &mut Settings, name: &str| {
        let all = labels(page);
        let at = all.iter().position(|(label, _)| label == name);
        let at = at.unwrap_or_else(|| panic!("no {name} in {all:?}"));
        page.keys(&["down"; 40][..=at].join(" "));
        page.keys("enter");
    };
    page.shot("settings-search-starts");
    pick(&mut page, "State");
    assert!(labels(&mut page).contains(&("Archived".into(), "2 items".into())));
    page.shot("settings-search-values");
    pick(&mut page, "Archived");
    assert_eq!(text(&mut page), "is:archived ");
    assert_eq!(page.form(|form| form.matches.as_ref().unwrap().count), 2);
    for name in ["Not…", "Changed", "Not changed in the last 7 days"] {
        if name.starts_with("Not changed") {
            assert!(labels(&mut page).iter().all(|(_, about)| about.contains(" item")));
        }
        pick(&mut page, name);
    }
    assert_eq!(text(&mut page), "is:archived !changed:<7d ");
    let all = labels(&mut page);
    assert!(all.iter().any(|(label, about)| label == "Kind" && !about.is_empty()), "{all:?}");
    page.shot("settings-search-picked");
    // Out with the first part: the rest stays as it was.
    page.update(|page, window, cx| {
        page.editor.clone().unwrap().update(cx, |editor, cx| {
            editor.did(Did::Drop(0, 0), window, cx);
        });
    });
    assert_eq!(text(&mut page), "!changed:<7d ");
}
