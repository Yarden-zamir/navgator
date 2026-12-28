use crate::files::paths::now;
use navgator_core::{
    config,
    item::{Icon, Item},
    plugin::{Action, Info, Outlook, Tab, Values, PROTOCOL},
    query::{Around, Query},
    starter::valid_id,
    user::fill,
};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    about: String,
    #[serde(default, deserialize_with = "icon")]
    icon: Option<Icon>,
    pub run: Vec<String>,
    protocol: u32,
    #[serde(default = "timeout")]
    pub timeout_ms: u64,
    #[serde(default)]
    slow: bool,
    pub source: Option<Map<String, Value>>,
    settings: Option<Map<String, Value>>,
    #[serde(default)]
    pub previews: Vec<Entry<Tab>>,
    #[serde(default)]
    pub actions: Vec<Entry<Action>>,
    #[serde(default)]
    pub create: Vec<Creator>,
}

fn timeout() -> u64 {
    10_000
}

fn icon<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Icon>, D::Error> {
    match Value::deserialize(d)? {
        Value::String(s) => Ok(Some(config::icon(&s))),
        other => serde_json::from_value(other).map_err(serde::de::Error::custom),
    }
}

fn query<'de, D: Deserializer<'de>>(d: D) -> Result<Query, D::Error> {
    String::deserialize(d).map(|s| Query::parse(&s))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry<T> {
    #[serde(default, deserialize_with = "query")]
    when: Query,
    #[serde(flatten)]
    pub value: T,
}

pub(super) struct Creator {
    result: String,
    pub entry: Entry<Action>,
}

impl<'de> Deserialize<'de> for Creator {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Strip the one creator-only key before validating the action.
        let mut keys = Map::deserialize(d)?;
        let result = keys
            .remove("result")
            .map(serde_json::from_value)
            .transpose()
            .map_err(serde::de::Error::custom)?
            .unwrap_or_default();
        let entry =
            serde_json::from_value(Value::Object(keys)).map_err(serde::de::Error::custom)?;
        Ok(Self { result, entry })
    }
}

/// What applies to an item. Without one, only what asks for nothing.
pub(super) fn fitting<'a, T: Clone + 'a>(
    entries: impl IntoIterator<Item = &'a Entry<T>>,
    item: Option<&Item>,
) -> Vec<T> {
    let around = Around { now: now(), ..Around::default() };
    let fits =
        |when: &Query| when.is_empty() || item.is_some_and(|item| when.matches(item, around));
    let entries = entries.into_iter().filter(|entry| fits(&entry.when));
    entries.map(|entry| entry.value.clone()).collect()
}

fn unique<'a>(what: &str, ids: impl Iterator<Item = &'a String>) -> Result<(), String> {
    let mut seen = HashSet::new();
    match ids.into_iter().find(|id| id.is_empty() || !seen.insert(*id)) {
        Some(id) => Err(format!("empty or duplicate {what} id {id:?}")),
        None => Ok(()),
    }
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Self, String> {
        let m: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        if m.protocol != PROTOCOL {
            return Err(format!("{} needs protocol {}, supported: {PROTOCOL}", m.name, m.protocol));
        }
        if !valid_id(&m.id)
            || m.name.trim().is_empty()
            || m.run.first().is_none_or(|s| s.trim().is_empty())
            || m.timeout_ms == 0
        {
            return Err("provide an id, name, command and positive timeout_ms".into());
        }
        let actions = m.actions.iter().chain(m.create.iter().map(|creator| &creator.entry));
        unique("preview", m.previews.iter().map(|tab| &tab.value.id))?;
        unique("action", actions.map(|action| &action.value.id))?;
        Ok(m)
    }

    pub fn info(&self) -> Info {
        Info {
            id: self.id.clone(),
            name: self.name.clone(),
            about: self.about.clone(),
            icon: self.icon.clone(),
            source: self.source.clone().map(Value::Object),
            settings: self.settings.clone().map(Value::Object),
            slow: self.slow,
            ..Info::default()
        }
    }

    pub fn outlook(&self, item: Option<&Item>, id: &str, values: &Values) -> Outlook {
        let creator = self.create.iter().find(|c| c.entry.value.id == id);
        let action =
            creator.map(|c| &c.entry).or_else(|| self.actions.iter().find(|e| e.value.id == id));
        let Some(entry) = action else {
            return Outlook::default();
        };
        let all = entry.value.with(values);
        let lacks = entry.value.lacks(&all);
        let wrong = lacks.map(|field| (field.id.clone(), format!("{} is required", field.label)));
        let wrong = wrong.collect();
        let result = creator.and_then(|c| fill(&c.result, item, &all)).unwrap_or_default();
        Outlook { result, wrong }
    }
}
