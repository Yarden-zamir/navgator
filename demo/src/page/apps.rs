//! Opens things in apps that a page does not have. The page says what the Mac
//! would do.

use super::play::{End, Play};
use navgator_core::{
    item::Item,
    plugin::{Action, Effect, Outcome, Values},
    problem::Problem,
};

pub struct Apps;

impl Play for Apps {
    fn offers(&self, item: &Item, action: &Action) -> bool {
        action.id != "site" || item.site.is_some()
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values) -> Result<End, Problem> {
        let folder = item.and_then(|item| item.path.clone());
        let launch = |program: &str| Effect::Launch {
            program: program.to_string(),
            args: folder.iter().cloned().collect(),
            folder: None,
        };
        let site = item.and_then(|item| item.site.clone());
        let then = match (action, site) {
            ("editor", _) => launch("your editor"),
            ("finder", _) => launch("open"),
            ("terminal", _) => Effect::Terminal { program: None, args: Vec::new(), folder },
            ("site", Some(site)) => Effect::OpenUrl(site.url),
            _ => return Err(Problem::new("This action does not fit the item")),
        };
        Ok(Box::new(|| Outcome::default().then(then)))
    }
}
