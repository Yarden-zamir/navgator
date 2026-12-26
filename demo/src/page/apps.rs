//! Opens things in apps that a page does not have. The page says what the Mac
//! would do.

use super::glyph;
use navgator_core::{
    item::{kind, Item},
    plugin::{Action, Effect, Info, Outcome, Plugin, Sink, Step, Values},
    problem::Problem,
};

pub struct Apps;

impl Plugin for Apps {
    fn info(&self) -> Info {
        Info {
            id: "apps".to_string(),
            name: "Apps".to_string(),
            about: "Opens items in the editors, terminals and browsers of this Mac".to_string(),
            icon: glyph("\u{f2d2}"),
            ..Info::default()
        }
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let ranked = |id: &str, label: &str, icon: &str, rank| Action {
            rank,
            ..Action::new(id, label, icon)
        };
        let mut actions = Vec::new();
        if item.path.is_some() {
            if item.kind != kind::GROUP {
                actions.push(ranked("editor", "Open in the editor", "\u{f044}", 800));
            }
            actions.push(ranked("terminal", "Open a terminal", "\u{f120}", 700));
            actions.push(ranked("finder", "Show in Finder", "\u{f07c}", 600));
        }
        if item.site.is_some() {
            actions.push(ranked("site", "Open the website", "\u{f0ac}", 400));
        }
        actions
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let path = item.and_then(|item| item.path.clone());
        let launch = |program: &str| Effect::Launch {
            program: program.to_string(),
            args: path.clone().into_iter().collect(),
            folder: None,
        };
        let then = match action {
            "editor" => Some(launch("your editor")),
            "finder" => Some(launch("open")),
            "terminal" => Some(Effect::Terminal {
                program: None,
                args: Vec::new(),
                folder: path.clone(),
            }),
            "site" => item
                .and_then(|item| item.site.clone())
                .map(|site| Effect::OpenUrl(site.url)),
            _ => None,
        };
        let Some(then) = then else {
            return sink.done(Err(Problem::new("This action does not fit the item")));
        };
        sink.put(Step::Finished(Outcome {
            then: Some(then),
            ..Outcome::default()
        }));
        sink.done(Ok(()));
    }
}
