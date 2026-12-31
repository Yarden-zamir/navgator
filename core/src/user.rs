//! The actions, previews and recipes that the user wrote in the config, as a
//! plugin like any other.

use crate::{
    config::{self, Config, Recipe, UserAction, UserPreview},
    doc::Doc,
    host::Host,
    item::{Item, ItemId},
    plugin::{Action, Effect, Info, Outcome, Outlook, Plugin, Sink, Step, Suggestion, Tab, Values},
    problem::Problem,
    user_preview,
};
use std::sync::{Arc, Weak};

pub use crate::user_preview::{new_preview, NEW_PREVIEW};

pub const ID: &str = "yours";

/// The host has the config, runs programs and knows the time.
pub(crate) struct Yours(pub(crate) Weak<Host>);

impl Yours {
    fn host(&self) -> Result<Arc<Host>, Problem> {
        self.0.upgrade().ok_or_else(|| Problem::new("The app is about to end"))
    }

    fn config(&self) -> Arc<Config> {
        self.host().map(|host| host.config()).unwrap_or_default()
    }

    fn applies(&self, when: &str, item: &Item) -> bool {
        let now = self.host().map_or(0, |host| host.world().now());
        config::when(when).matches(item, now)
    }

    fn outcome(&self, item: Option<&Item>, id: &str, values: &Values) -> Result<Outcome, Problem> {
        if id == NEW_PREVIEW {
            return user_preview::add(&self.host()?, values);
        }
        let config = self.config();
        let action = config.actions.iter().find(|action| action.id == id);
        if let (Some(action), Some(item)) = (action, item) {
            let missing = || Problem::new(format!("{} does not fit this item", action.label));
            return Ok(Outcome::default().then(action.effect(item).ok_or_else(missing)?));
        }
        let recipe = config.create.iter().find(|recipe| recipe.id == id);
        let recipe = recipe.ok_or_else(|| Problem::new(format!("There is no action {id:?}")))?;
        let fill = |text: &String| try_fill(text, item, values);
        let mut parts = recipe.run.iter().map(fill).collect::<Result<Vec<_>, _>>()?.into_iter();
        let folder = recipe.folder.as_ref().map(fill).transpose()?;
        let empty = || Problem::new(format!("{} has nothing to run", recipe.label));
        let program = parts.next().ok_or_else(empty)?;
        let result = recipe.result(item, values);
        Ok(Outcome {
            select: result.as_deref().map(ItemId::path),
            changed: result.into_iter().collect(),
            then: Some(Effect::Launch { program, args: parts.collect(), folder }),
            ..Outcome::default()
        })
    }
}

/// Put the values of an item, and of a form, in place of `{name}`. `None` when
/// a value is missing: then the action does not apply.
pub fn fill(text: &str, item: Option<&Item>, values: &Values) -> Option<String> {
    try_fill(text, item, values).ok()
}

/// Like [`fill`], but says which value is missing.
fn try_fill(text: &str, item: Option<&Item>, values: &Values) -> Result<String, Problem> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}').map(|end| start + end) else {
            break;
        };
        let key = &rest[start + 1..end];
        out.push_str(&rest[..start]);
        if key.is_empty() || !key.chars().all(|ch| ch.is_ascii_alphanumeric() || "_-".contains(ch))
        {
            // Braces of a shell or of JSON stay.
            out.push_str(&rest[start..=end]);
        } else {
            let missing = || {
                Problem::new(format!("{{{key}}} has no value here")).because(match item {
                    Some(item) => format!("{} has none", item.name),
                    None => "Nothing is selected that has one".to_string(),
                })
            };
            out.push_str(&value(key, item, values).ok_or_else(missing)?);
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// All parts of a command.
pub(crate) fn fill_all(parts: &[String], item: Option<&Item>) -> Option<Vec<String>> {
    parts.iter().map(|part| fill(part, item, &Values::new())).collect()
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

impl UserAction {
    pub fn effect(&self, item: &Item) -> Option<Effect> {
        let fill = |text: &String| fill(text, Some(item), &Values::new());
        if let Some(url) = &self.open {
            return Some(Effect::OpenUrl(fill(url)?));
        }
        let mut args = fill_all(&self.run, Some(item))?.into_iter();
        let program = args.next()?;
        let args = args.collect();
        let folder = match &self.folder {
            Some(folder) => Some(fill(folder)?),
            None => item.path.clone(),
        };
        Some(match self.terminal {
            true => Effect::Terminal { program: Some(program), args, folder },
            false => Effect::Launch { program, args, folder },
        })
    }
}

impl Recipe {
    fn result(&self, near: Option<&Item>, values: &Values) -> Option<String> {
        fill(self.result.as_ref()?, near, values)
    }
}

fn action(id: &str, label: &str, icon: Option<&String>) -> Action {
    Action { icon: icon.map(|icon| config::icon(icon)), ..Action::new(id, label, "") }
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
        let config = self.config();
        let previews = config.previews.iter();
        let fit = previews.filter(|own| self.applies(&own.when, item) && own.fits(item));
        let tabs = fit.map(|own| Tab {
            icon: own.icon.as_deref().map(config::icon),
            rank: own.rank.unwrap_or(0),
            promote: own.site.is_some(),
            ..Tab::new(&own.id, &own.title, "")
        });
        tabs.collect()
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        let config = self.config();
        let own = config.previews.iter().find(|own: &&UserPreview| own.id == tab);
        let doc = own
            .ok_or_else(|| Problem::new("This preview is not in the config any more"))
            .and_then(|own| own.look(item, self.host()?.world().as_ref(), &sink.cancel));
        sink.end(doc);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let config = self.config();
        // Before those of the plugins, in the order of the file.
        let ranks = (1_001..=1_000 + config.actions.len() as i32).rev();
        let all = config.actions.iter().zip(ranks);
        let fit =
            all.filter(|(own, _)| self.applies(&own.when, item) && own.effect(item).is_some());
        let actions = fit.map(|(own, rank)| Action {
            rank: own.rank.unwrap_or(rank),
            confirm: own.confirm.clone(),
            ..action(&own.id, &own.label, own.icon.as_ref())
        });
        actions.collect()
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        let config = self.config();
        let fit = config.create.iter().filter(|own| {
            own.when.is_empty() || near.is_some_and(|item| self.applies(&own.when, item))
        });
        let actions = fit
            .map(|own| action(&own.id, &own.label, own.icon.as_ref()).fields(own.fields.clone()));
        actions.collect()
    }

    fn run(&self, item: Option<&Item>, id: &str, values: &Values, sink: Sink<Step>) {
        sink.finish(self.outcome(item, id, values));
    }

    fn suggest(
        &self,
        item: Option<&Item>,
        id: &str,
        field: &str,
        _: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        if let (NEW_PREVIEW, "when", Some(item)) = (id, field, item) {
            sink.put(user_preview::places(item));
        }
        sink.done(Ok(()));
    }

    fn outlook(&self, item: Option<&Item>, id: &str, values: &Values) -> Outlook {
        if id == NEW_PREVIEW {
            return user_preview::outlook(item, values);
        }
        let config = self.config();
        let recipe = config.create.iter().find(|recipe| recipe.id == id);
        let result = recipe.and_then(|recipe| recipe.result(item, values)).unwrap_or_default();
        Outlook { result, ..Outlook::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{memory::Memory, world::Place};

    // spec: docs/specs/forms.md#7
    #[test]
    fn texts_take_the_values_of_the_item() {
        let mut item = Item::new(ItemId::path("/c/tide"), "repo", "tide");
        item.path = Some("/c/tide".to_string());
        item.facts.insert("host".to_string(), "api-1".to_string());
        let fill = |text: &str| fill(text, Some(&item), &Values::new());
        assert_eq!(fill("code {path} {name}").as_deref(), Some("code /c/tide tide"));
        assert_eq!(fill("ssh {host}").as_deref(), Some("ssh api-1"));
        assert_eq!(fill("{url}"), None, "it has no page");
        assert_eq!(fill("a { b } {\"x\": 1} {}").as_deref(), Some("a { b } {\"x\": 1} {}"));
    }

    #[test]
    fn an_action_shows_only_where_it_works() {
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
        let world = Memory::new(|job| job()).with(Place::Config, config::FILE, text);
        let host = Host::start(Arc::new(world), Vec::new());
        let mut item = Item::new(ItemId::path("/c/tide"), "repo", "tide");
        item.path = Some("/c/tide".to_string());
        let ids = |item: &Item| {
            let actions = host.actions(item);
            actions.into_iter().map(|action| action.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&item), ["code"]);
        item.url = Some("https://x.dev".to_string());
        item.facts.insert("lang".to_string(), "Rust".to_string());
        assert_eq!(ids(&item), ["code", "page", "cargo"]);
    }
}
