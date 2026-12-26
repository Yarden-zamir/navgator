//! The actions, previews and recipes that the user wrote in the config, as a
//! plugin like any other.

use crate::{
    config::{self, Config, Recipe, UserAction, UserPreview},
    doc::{Block, Doc},
    item::{Item, ItemId, Site},
    plugin::{Action, Effect, Info, Outcome, Outlook, Plugin, Sink, Step, Tab, Values},
    problem::Problem,
    query::{Around, Query},
};
use std::sync::{Arc, RwLock};

pub const ID: &str = "yours";

#[derive(Default)]
pub struct Yours {
    config: RwLock<Arc<Config>>,
}

impl Yours {
    pub fn set(&self, config: Arc<Config>) {
        *self.config.write().expect("the lock is fine") = config;
    }

    fn config(&self) -> Arc<Config> {
        Arc::clone(&self.config.read().expect("the lock is fine"))
    }
}

/// Put the values of an item, and of a form, in place of `{name}`. `None` when
/// a value is missing: then the action does not apply.
pub fn fill(text: &str, item: Option<&Item>, values: &Values) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}').map(|end| start + end) else {
            break;
        };
        let key = &rest[start + 1..end];
        out.push_str(&rest[..start]);
        if key.is_empty()
            || !key
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "_-".contains(ch))
        {
            // Braces of a shell or of JSON stay.
            out.push_str(&rest[start..=end]);
        } else {
            out.push_str(&value(key, item, values)?);
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

fn value(key: &str, item: Option<&Item>, values: &Values) -> Option<String> {
    if let Some(value) = values.get(key) {
        return Some(value.clone());
    }
    let item = item?;
    match key {
        "path" => item.path.clone(),
        "name" => Some(item.name.clone()),
        "url" => item.url.clone(),
        "site" => item.site.as_ref().map(|site| site.url.clone()),
        "id" => Some(item.id.to_string()),
        "about" => item.about.clone(),
        fact => item.facts.get(fact).cloned(),
    }
}

fn applies(when: &str, item: &Item) -> bool {
    Query::parse(when).matches(item, Around::default())
}

impl UserAction {
    pub fn effect(&self, item: &Item) -> Option<Effect> {
        let fill = |text: &str| fill(text, Some(item), &Values::new());
        if let Some(url) = &self.open {
            return Some(Effect::OpenUrl(fill(url)?));
        }
        let mut parts = self.run.iter().map(|part| fill(part));
        let program = parts.next()??;
        let args = parts.collect::<Option<Vec<_>>>()?;
        let folder = match &self.folder {
            Some(folder) => Some(fill(folder)?),
            None => item.path.clone(),
        };
        Some(if self.terminal {
            Effect::Terminal {
                program: Some(program),
                args,
                folder,
            }
        } else {
            Effect::Launch {
                program,
                args,
                folder,
            }
        })
    }
}

impl UserPreview {
    fn tab(&self) -> Tab {
        Tab {
            id: self.id.clone(),
            title: self.title.clone(),
            icon: self.icon.as_deref().map(config::icon),
            rank: self.rank.unwrap_or(0),
            promote: self.site.is_some(),
            ..Tab::default()
        }
    }
}

impl Recipe {
    fn action(&self) -> Action {
        Action {
            id: self.id.clone(),
            label: self.label.clone(),
            icon: self.icon.as_deref().map(config::icon),
            fields: self.fields.clone(),
            ..Action::default()
        }
    }

    fn result(&self, near: Option<&Item>, values: &Values) -> Option<String> {
        fill(self.result.as_ref()?, near, values)
    }
}

impl Plugin for Yours {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Yours".to_string(),
            about: "The actions, previews and recipes of your config".to_string(),
            ..Info::default()
        }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        self.config()
            .previews
            .iter()
            .filter(|preview| applies(&preview.when, item))
            .map(UserPreview::tab)
            .collect()
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        let config = self.config();
        let site = config
            .previews
            .iter()
            .find(|preview| preview.id == tab)
            .and_then(|preview| fill(preview.site.as_ref()?, Some(item), &Values::new()));
        match site {
            Some(url) => {
                sink.put(Doc::of([Block::Site(Site { url, trusted: true })]));
                sink.done(Ok(()));
            }
            // Only the host of a Mac can run a program; it takes these over.
            None => sink.done(Err(Problem::new("This preview needs a program to run"))),
        }
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let config = self.config();
        let count = config.actions.len() as i32;
        config
            .actions
            .iter()
            .enumerate()
            .filter(|(_, action)| applies(&action.when, item) && action.effect(item).is_some())
            .map(|(index, action)| Action {
                id: action.id.clone(),
                label: action.label.clone(),
                icon: action.icon.as_deref().map(config::icon),
                // Before those of the plugins, in the order of the file.
                rank: action.rank.unwrap_or(1_000 + count - index as i32),
                confirm: action.confirm.clone(),
                ..Action::default()
            })
            .collect()
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        self.config()
            .create
            .iter()
            .filter(|recipe| {
                recipe.when.is_empty() || near.is_some_and(|item| applies(&recipe.when, item))
            })
            .map(Recipe::action)
            .collect()
    }

    fn run(&self, item: Option<&Item>, id: &str, values: &Values, sink: Sink<Step>) {
        let config = self.config();
        let action = config.actions.iter().find(|action| action.id == id);
        if let (Some(action), Some(item)) = (action, item) {
            let result = match action.effect(item) {
                Some(effect) => {
                    sink.put(Step::Finished(Outcome {
                        then: Some(effect),
                        ..Outcome::default()
                    }));
                    Ok(())
                }
                None => Err(Problem::new(format!(
                    "{} does not fit this item",
                    action.label
                ))),
            };
            return sink.done(result);
        }
        let Some(recipe) = config.create.iter().find(|recipe| recipe.id == id) else {
            return sink.done(Err(Problem::new(format!("There is no action {id:?}"))));
        };
        let mut parts = recipe.run.iter().map(|part| fill(part, item, values));
        let (Some(Some(program)), args) = (parts.next(), parts.collect::<Option<Vec<_>>>()) else {
            return sink.done(Err(Problem::new(format!(
                "{} has nothing to run",
                recipe.label
            ))));
        };
        let result = recipe.result(item, values);
        sink.put(Step::Finished(Outcome {
            select: result.as_deref().map(ItemId::path),
            changed: result.into_iter().collect(),
            then: Some(Effect::Launch {
                program,
                args: args.unwrap_or_default(),
                folder: recipe
                    .folder
                    .as_ref()
                    .and_then(|folder| fill(folder, item, values)),
            }),
            ..Outcome::default()
        }));
        sink.done(Ok(()));
    }

    fn outlook(&self, item: Option<&Item>, id: &str, values: &Values) -> Outlook {
        let config = self.config();
        let result = config
            .create
            .iter()
            .find(|recipe| recipe.id == id)
            .and_then(|recipe| recipe.result(item, values));
        Outlook {
            result: result.unwrap_or_default(),
            wrong: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_take_the_values_of_the_item() {
        let mut item = Item::new(ItemId::path("/c/tide"), "repo", "tide");
        item.path = Some("/c/tide".to_string());
        item.facts.insert("host".to_string(), "api-1".to_string());
        let fill = |text: &str| fill(text, Some(&item), &Values::new());
        assert_eq!(
            fill("code {path} {name}").as_deref(),
            Some("code /c/tide tide")
        );
        assert_eq!(fill("ssh {host}").as_deref(), Some("ssh api-1"));
        assert_eq!(fill("{url}"), None, "it has no page");
        assert_eq!(
            fill("a { b } {\"x\": 1} {}").as_deref(),
            Some("a { b } {\"x\": 1} {}")
        );
    }

    #[test]
    fn an_action_shows_only_where_it_works() {
        let yours = Yours::default();
        let text = r#"
[[actions]]
id = "code"
label = "Code"
run = ["open", "-a", "Code", "{path}"]
[[actions]]
id = "page"
label = "Page"
open = "{url}"
[[actions]]
id = "cargo"
label = "Test"
when = "lang:rust"
run = ["cargo", "test"]
terminal = true
"#;
        yours.set(Arc::new(Config::parse(text).expect("valid")));
        let mut item = Item::new(ItemId::path("/c/tide"), "repo", "tide");
        item.path = Some("/c/tide".to_string());
        let ids = |item: &Item| {
            let mut actions = yours.actions(item);
            actions.sort_by_key(|action| -action.rank);
            actions
                .into_iter()
                .map(|action| action.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&item), ["code"]);
        item.url = Some("https://x.dev".to_string());
        item.facts.insert("lang".to_string(), "Rust".to_string());
        assert_eq!(ids(&item), ["code", "page", "cargo"]);
    }
}
