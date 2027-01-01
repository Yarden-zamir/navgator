//! The harbor, for the settings.

use navgator_core::{
    item::{Icon, Item, ItemId},
    plugin::{typed, Action, Batch, Info, Plugin, Scan, Sink, Suggestion, Tab, Values},
    problem::Problem,
};
use navgator_demo::NOW;
use serde_json::{json, Value};

pub const CONFIG: &str = r#"# Mine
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
pub struct Harbor;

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
        match first.filter_map(Value::as_str).any(|boat| boat == "wreck") {
            true => Err(Problem::new("The wreck cannot come first")),
            false => Ok(()),
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        let path = scan.options["path"].as_str().unwrap_or_default();
        if path.contains("nowhere") {
            let problem = Problem::new(format!("There is no {path}"));
            return sink.done(Err(problem.because("Nothing has this name.").try_again()));
        }
        let boats = [
            ("gull", 3, "remote"),
            ("pelican", 200, "remote"),
            ("cormorant", 300, "remote"),
            ("wreck", 900, "remote archived"),
            ("puffin", 40, "remote"),
            ("tern", 60, "remote mine"),
        ];
        let boats = boats.map(|(name, days, flags)| Item {
            prefix: Some("harbor-labs/".to_string()),
            flags: flags.split(' ').map(str::to_string).collect(),
            changed: Some(NOW - days * 86_400),
            ..Item::new(ItemId::new(format!("boat:{path}/{name}")), "repo", name)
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
        let text = typed(values, "path");
        let all = [("~/harbor", "6 repos"), ("~/docks", "3 repos")].into_iter();
        let fit = all.filter(|(path, _)| path.contains(text) && *path != text);
        let fit = fit.map(|(path, about)| Suggestion::new(path).about(about).icon("\u{f07b}"));
        sink.end(Ok(fit.collect()));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let site = item.site.is_some().then(|| Tab::new("site", &item.name, ""));
        [Tab::new("cargo", "Cargo", "")].into_iter().chain(site).collect()
    }

    fn actions(&self, _: &Item) -> Vec<Action> {
        vec![Action::new("horn", "Sound the horn", "\u{f0a1}")]
    }
}

/// A plugin with a mistake in its file.
pub struct Raft;

impl Plugin for Raft {
    /// As many as the scripts of real projects.
    fn actions(&self, _: &Item) -> Vec<Action> {
        let all = (0..30).map(|at| Action::new(&format!("row-{at}"), &format!("Row {at}"), "x"));
        all.collect()
    }

    fn info(&self) -> Info {
        let problem = Problem::new("Cannot load the plugin Raft");
        let why = "plugin.toml line 3: unknown field `nme`, expected `name`";
        Info {
            id: "raft".to_string(),
            name: "Raft".to_string(),
            folder: Some("/demo/config/plugins/raft".to_string()),
            problem: Some(problem.because(why)),
            ..Info::default()
        }
    }
}
