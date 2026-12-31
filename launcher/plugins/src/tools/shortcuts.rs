//! What the user made in Apple's Shortcuts app.

use super::{item, list, plain, unknown, COMMAND, COMMAND_SIGN};
use crate::run;
use navgator_core::{
    item::{Icon, Item},
    plugin::{Action, Batch, Effect, Info, Kind, Outcome, Plugin, Scan, Sink, Step, Values},
};

const ID: &str = "shortcuts";
const PROGRAM: &str = "/usr/bin/shortcuts";

#[derive(Default)]
pub struct Shortcuts;

fn name(item: &Item) -> Option<&str> {
    item.id.as_str().strip_prefix("shortcut:")
}

impl Plugin for Shortcuts {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Apple Shortcuts".to_string(),
            about: "Runs what you made in the Shortcuts app (/usr/bin/shortcuts run)".to_string(),
            icon: Some(Icon::App("com.apple.shortcuts".to_string())),
            source: plain(),
            kinds: vec![Kind::new(COMMAND, "Command", COMMAND_SIGN)],
            slow: true,
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        match run::output(PROGRAM, &["list".to_string()], None, &sink.cancel) {
            Err(problem) => sink.done(Err(problem)),
            Ok(said) => {
                let names = said.lines().map(str::trim).filter(|name| !name.is_empty());
                let items = names.map(|name| {
                    let mut item = item(format!("shortcut:{name}"), COMMAND, name, "");
                    item.icon = Some(Icon::App("com.apple.shortcuts".to_string()));
                    item.about = Some("Apple Shortcut".to_string());
                    item
                });
                list(items.collect(), &sink);
            }
        }
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if name(item).is_none() {
            return Vec::new();
        }
        vec![
            Action::new("run", "Run it", "\u{f04b}").rank(1000),
            Action::new("edit", "Edit it in Shortcuts", "\u{f044}").rank(500),
        ]
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let effect = item.and_then(name).map(|name| Effect::Launch {
            program: PROGRAM.to_string(),
            args: vec![if action == "edit" { "view" } else { "run" }.to_string(), name.to_string()],
            folder: None,
        });
        sink.finish(effect.map(|effect| Outcome::default().then(effect)).ok_or_else(unknown));
    }
}
