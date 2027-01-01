//! What the user made in Apple's Shortcuts app.

use super::{item, unknown, COMMAND, COMMAND_SIGN};
use crate::run;
use navgator_core::{
    item::{Icon, Item},
    plugin::{Action, Batch, Effect, Info, Kind, Plugin, Scan, Sink, Step, Values},
};

const PROGRAM: &str = "/usr/bin/shortcuts";

#[derive(Default)]
pub struct Shortcuts;

fn icon() -> Option<Icon> {
    Some(Icon::App("com.apple.shortcuts".to_string()))
}

fn name(item: &Item) -> Option<&str> {
    item.id.as_str().strip_prefix("shortcut:")
}

impl Plugin for Shortcuts {
    fn info(&self) -> Info {
        let info = Info::new("shortcuts", "Apple Shortcuts", icon())
            .about("Runs what you made in the Shortcuts app (/usr/bin/shortcuts run)")
            .brings([Kind::new(COMMAND, "Command", COMMAND_SIGN)]);
        Info { slow: true, ..info }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let said = run::output(PROGRAM, &["list"], None, &sink.cancel);
        sink.list(said.map(|said| {
            let names = said.lines().map(str::trim).filter(|name| !name.is_empty());
            let items = names.map(|name| {
                let mut item = item(format!("shortcut:{name}"), COMMAND, name, "");
                item.icon = icon();
                item.about = Some("Apple Shortcut".to_string());
                item
            });
            items.collect()
        }));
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
        let effect = item.and_then(name).map(|name| {
            Effect::launch(PROGRAM, [if action == "edit" { "view" } else { "run" }, name])
        });
        sink.finish(effect.ok_or_else(unknown));
    }
}
