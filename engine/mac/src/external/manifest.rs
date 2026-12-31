use crate::paths::now;
use navgator_core::{
    config,
    item::{Icon, Item},
    plugin::{Action, Info, Kind, Outlook, Tab, Values, PROTOCOL},
    query::Query,
    starter::{is_reserved, valid_id},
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
    #[serde(default)]
    kinds: Vec<Kind>,
    /// Facts that are names too.
    #[serde(default)]
    names: Vec<String>,
    pub source: Option<Map<String, Value>>,
    settings: Option<Map<String, Value>>,
    #[serde(default)]
    pub previews: Vec<Entry<Tab>>,
    #[serde(default)]
    pub actions: Vec<Entry<Action>>,
    #[serde(default)]
    pub create: Vec<Entry<Action>>,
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
    /// Only for something to create: what comes of it.
    result: Option<String>,
    #[serde(flatten)]
    pub value: T,
}

/// What applies to an item. Without one, only what asks for nothing.
pub(super) fn fitting<'a, T: Clone + 'a>(
    entries: impl IntoIterator<Item = &'a Entry<T>>,
    item: Option<&Item>,
) -> Vec<T> {
    let fits = |when: &Query| when.is_empty() || item.is_some_and(|item| when.matches(item, now()));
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
        if is_reserved(&m.id) {
            return Err(format!("the app has the id {:?} for itself", m.id));
        }
        let mut results = m.previews.iter().map(|tab| &tab.result);
        if results.any(Option::is_some) || m.actions.iter().any(|action| action.result.is_some()) {
            return Err("unknown field `result`, which only [[create]] has".into());
        }
        let actions = m.actions.iter().chain(&m.create);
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
            kinds: self.kinds.clone(),
            names: self.names.clone(),
            ..Info::default()
        }
    }

    pub fn outlook(&self, item: Option<&Item>, id: &str, values: &Values) -> Outlook {
        let mut entries = self.create.iter().chain(&self.actions);
        let Some(entry) = entries.find(|entry| entry.value.id == id) else {
            return Outlook::default();
        };
        let all = entry.value.with(values);
        let lacks = entry.value.lacks(&all);
        let wrong = lacks.map(|field| (field.id.clone(), format!("{} is required", field.label)));
        let wrong = wrong.collect();
        let result =
            entry.result.as_ref().and_then(|text| fill(text, item, &all)).unwrap_or_default();
        Outlook { result, wrong }
    }
}
