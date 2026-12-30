//! The places of the Dock, each with a key if the user wants. `dockctl` shows
//! which one it goes to.

use super::{item, list, plain, unknown};
use crate::run::{self, End, Task};
use navgator_core::{
    item::{Icon, Item},
    plugin::{Action, Batch, Effect, Info, Kind, Outcome, Plugin, Scan, Sink, Step, Values},
    problem::Problem,
};
use serde::Deserialize;
use std::{process::Command, time::Duration};

const ID: &str = "dock";
const PLACE: &str = "dock";
const PROGRAM: &str = "dockctl";

#[derive(Default)]
pub struct Dock;

#[derive(Deserialize)]
struct Slot {
    slot: u32,
    name: String,
    #[serde(default)]
    path: Option<String>,
}

impl Plugin for Dock {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Dock".to_string(),
            about: "Goes to the apps of the Dock by their place, with dockctl".to_string(),
            icon: Some(Icon::App("com.apple.dock".to_string())),
            source: plain(),
            kinds: vec![Kind::new(PLACE, "Place in the Dock", "")],
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let mut command = Command::new(PROGRAM);
        command.args(["list", "--json"]);
        let said = match Task::new(command, Duration::from_secs(10)).run() {
            Ok(said) => said,
            // Without the program there is nothing to bring, and nothing wrong.
            Err(End::Missing) => return list(Vec::new(), &sink),
            Err(_) => return sink.done(Err(Problem::new("dockctl does not list the Dock"))),
        };
        let slots = serde_json::from_slice::<Vec<Slot>>(&said);
        let slots = match slots {
            Ok(slots) => slots,
            Err(error) => {
                return sink.done(Err(Problem::new("Cannot read what dockctl says").because(error)))
            }
        };
        let items = slots.into_iter().map(|slot| {
            let name = format!("Dock {}", slot.slot);
            let mut item = item(format!("dock:{}", slot.slot), PLACE, &name, "\u{f108}");
            item.icon = slot.path.map(Icon::App).or(item.icon);
            item.about = Some(slot.name);
            item
        });
        list(items.collect(), &sink);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.kind != PLACE {
            return Vec::new();
        }
        let label = format!("Go to {}", item.about.as_deref().unwrap_or(&item.name));
        vec![Action::new("go", &label, "\u{f08e}").rank(1000)]
    }

    fn run(&self, item: Option<&Item>, _: &str, _: &Values, sink: Sink<Step>) {
        let place = item.and_then(|item| item.id.as_str().strip_prefix("dock:"));
        let program = run::find(PROGRAM);
        let effect = place.zip(program).map(|(place, program)| Effect::Launch {
            program: program.to_string_lossy().into_owned(),
            args: vec!["switch".to_string(), place.to_string()],
            folder: None,
        });
        sink.finish(effect.map(|effect| Outcome::default().then(effect)).ok_or_else(unknown));
    }
}
