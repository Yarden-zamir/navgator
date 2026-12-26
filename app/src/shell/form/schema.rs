//! Fields from a JSON schema, for the sources and the settings of a plugin.

use super::plan::{on_off, Pair, Plan, Shape};
use gpui::SharedString;
use serde_json::{json, Map, Value};

/// A schema that refers to itself must end.
const DEEPEST: usize = 8;

/// What a part of the schema says when nobody has to look elsewhere for it.
#[derive(Default)]
struct Part {
    keys: Map<String, Value>,
    /// It may be left out by writing nothing.
    optional: bool,
    /// The values that it can have, and what each one means.
    values: Vec<(Value, String)>,
}

impl Part {
    /// Follow the references, and join what stands in several places. What
    /// stands nearer wins.
    fn of(root: &Value, part: &Value, depth: usize) -> Self {
        let mut found = Self::default();
        if depth == DEEPEST {
            return found;
        }
        let further = |schema: &Value| Self::of(root, schema, depth + 1);
        let named = part["$ref"]
            .as_str()
            .and_then(|name| name.strip_prefix('#'));
        let named = named.and_then(|name| root.pointer(name));
        for schema in named.into_iter().chain(each(&part["allOf"])) {
            let more = further(schema);
            found.keys.extend(more.keys);
            found.optional |= more.optional;
            found.values.extend(more.values);
        }
        let ways = each(&part["anyOf"]).chain(each(&part["oneOf"]));
        let ways = ways.map(further).collect::<Vec<_>>();
        let is_null = |way: &Self| way.keys.get("type").is_some_and(|kind| kind == "null");
        found.optional |= ways.iter().any(|way| is_null(way) || way.optional);
        let ways = ways.into_iter().filter(|way| !is_null(way));
        let ways = ways.collect::<Vec<_>>();
        if ways.len() == 1 || ways.iter().all(|way| !way.values.is_empty()) {
            for way in ways {
                let about = match way.keys.get("description") {
                    Some(Value::String(about)) if way.values.len() == 1 => about.clone(),
                    _ => String::new(),
                };
                let values = way.values.into_iter();
                found.values.extend(values.map(|(value, own)| {
                    let own = if own.is_empty() { about.clone() } else { own };
                    (value, own)
                }));
                let mut keys = way.keys;
                keys.remove("description");
                keys.remove("title");
                found.keys.extend(keys);
            }
        } else if !ways.is_empty() {
            // Such as a text or an object: no field can hold both.
            found.keys.insert("type".to_string(), json!("mixed"));
        }
        for (key, value) in part.as_object().into_iter().flatten() {
            match (key.as_str(), value) {
                ("type", Value::Array(kinds)) => {
                    found.optional |= kinds.iter().any(|kind| kind == "null");
                    let mut some = kinds.iter().filter(|kind| *kind != "null");
                    let kind = match (some.next(), some.next()) {
                        (Some(only), None) => only.clone(),
                        _ => json!("mixed"),
                    };
                    found.keys.insert("type".to_string(), kind);
                }
                ("enum", Value::Array(all)) => {
                    found.optional |= all.iter().any(Value::is_null);
                    let all = all.iter().filter(|value| !value.is_null());
                    found.values = all.map(|value| (value.clone(), String::new())).collect();
                }
                ("const", value) => found.values = vec![(value.clone(), String::new())],
                _ => {
                    found.keys.insert(key.clone(), value.clone());
                }
            }
        }
        found
    }

    fn text(&self, key: &str) -> Option<String> {
        self.keys.get(key)?.as_str().map(str::to_string)
    }

    fn is(&self, key: &str) -> bool {
        self.keys.get(key).is_some_and(|value| value == true)
    }

    fn unset(&self) -> Value {
        self.keys.get("default").cloned().unwrap_or_default()
    }

    fn pairs(&self) -> Vec<Pair> {
        let values = self.values.iter();
        values
            .map(|(value, _)| (value.clone(), name(value)))
            .collect()
    }

    /// `None` for what no field can hold, such as an object. It stays in the
    /// config file, where it is safe from us.
    fn shape(&self, root: &Value, required: bool) -> Option<Shape> {
        let mut all = self.pairs();
        if !all.is_empty() {
            if self.unset().is_null() && !required {
                all.insert(0, (Value::Null, "Not set".into()));
            }
            return Some(Shape::One(all));
        }
        Some(match self.text("type").as_deref() {
            None | Some("string") => Shape::Text,
            Some("integer" | "number") => Shape::Number,
            Some("boolean") if self.optional => Shape::One(vec![
                (Value::Null, "Not set".into()),
                (json!(true), "Yes".into()),
                (json!(false), "No".into()),
            ]),
            Some("boolean") => on_off(),
            Some("array") => {
                let items = self.keys.get("items").unwrap_or(&Value::Null);
                let items = Self::of(root, items, 0);
                match items.text("type").as_deref() {
                    _ if !items.values.is_empty() => Shape::Many(items.pairs()),
                    None | Some("string") if self.is("command") => Shape::Words,
                    None | Some("string") => Shape::List,
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    /// What it is, and what each of its values means.
    fn hint(&self) -> String {
        let about = self.text("description").unwrap_or_default();
        let values = self.values.iter().filter(|(_, about)| !about.is_empty());
        let values = values.map(|(value, about)| format!("{}: {about}", name(value)));
        std::iter::once(about)
            .chain(values)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn each(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

fn sentence(key: &str) -> SharedString {
    let text = key.replace(['_', '-'], " ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()).into(),
        None => SharedString::default(),
    }
}

fn name(value: &Value) -> SharedString {
    match value {
        Value::String(text) => sentence(text),
        other => other.to_string().into(),
    }
}

/// Fields for the properties of an object. The required ones come first.
pub fn plans(schema: &Value) -> Vec<Plan> {
    let properties = schema["properties"].as_object().into_iter().flatten();
    let mut plans = properties
        // The page asks for these itself.
        .filter(|(key, _)| !matches!(key.as_str(), "plugin" | "name" | "off"))
        .filter_map(|(key, part)| {
            let required = each(&schema["required"]).any(|one| one == key);
            let part = Part::of(schema, part, 0);
            let shape = part.shape(schema, required)?;
            Some(Plan {
                label: part.text("title").map_or_else(|| sentence(key), Into::into),
                hint: part.hint().into(),
                required,
                suggests: part.is("suggest"),
                default: part.unset(),
                ..Plan::new(key, "", shape)
            })
        })
        .collect::<Vec<_>>();
    plans.sort_by_key(|plan| !plan.required);
    plans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schema_becomes_fields() {
        let schema = json!({
            "required": ["path"],
            "properties": {
                "depth": { "type": ["integer", "null"], "default": null },
                "hide": { "type": "array", "items": { "type": "string" } },
                "name": { "type": "string" },
                "path": { "type": "string", "title": "Folder", "suggest": true },
                "show": {
                    "type": "array",
                    "items": { "enum": ["mine", "not_mine"] },
                    "default": ["mine"]
                },
                "size": { "enum": ["big", "small"] },
                "deep": { "type": "boolean" }
            }
        });
        let plans = plans(&schema);
        assert_eq!(plans[0].label, "Folder");
        assert!(plans[0].required && plans[0].suggests);
        let shape = |key: &str| {
            let plan = plans.iter().find(|plan| plan.key == key);
            plan.map(|plan| plan.shape.clone())
        };
        assert_eq!(shape("name"), None);
        assert_eq!(shape("depth"), Some(Shape::Number));
        assert_eq!(shape("hide"), Some(Shape::List));
        assert_eq!(shape("deep"), Some(on_off()));
        let Some(Shape::Many(all)) = shape("show") else {
            panic!("any of a few");
        };
        assert_eq!(all[1].1, "Not mine");
        assert!(matches!(shape("size"), Some(Shape::One(all)) if all[0].0.is_null()));
    }

    #[test]
    fn references_lead_to_the_values_and_what_they_mean() {
        let schema = json!({
            "definitions": {
                "Layout": { "oneOf": [
                    { "description": "Files and .git.", "enum": ["clone"], "type": "string" },
                    { "description": "One folder for each.", "enum": ["bare"], "type": "string" }
                ] },
                "Loop": { "$ref": "#/definitions/Loop" }
            },
            "properties": {
                "layout": {
                    "allOf": [{ "$ref": "#/definitions/Layout" }],
                    "default": "clone",
                    "description": "How to make it."
                },
                "maybe": { "anyOf": [{ "$ref": "#/definitions/Layout" }, { "type": "null" }] },
                "many": { "type": "array", "items": { "$ref": "#/definitions/Layout" } },
                "limit": { "anyOf": [{ "type": "integer" }, { "type": "null" }] },
                "run": { "type": "array", "items": { "type": "string" }, "command": true },
                "loop": { "$ref": "#/definitions/Loop" },
                "table": { "type": "object" },
                "either": { "anyOf": [{ "type": "string" }, { "type": "integer" }] },
                "numbers": { "type": "array", "items": { "type": "integer" } }
            }
        });
        let plans = plans(&schema);
        let plan = |key: &str| plans.iter().find(|plan| plan.key == key);
        let shape = |key: &str| plan(key).map(|plan| plan.shape.clone());
        let pairs = vec![
            (json!("clone"), "Clone".into()),
            (json!("bare"), "Bare".into()),
        ];
        assert_eq!(shape("layout"), Some(Shape::One(pairs.clone())));
        assert_eq!(
            plan("layout").map(|plan| plan.hint.to_string()).as_deref(),
            Some("How to make it. Clone: Files and .git. Bare: One folder for each.")
        );
        assert!(matches!(shape("maybe"), Some(Shape::One(all)) if all[0].0.is_null()));
        assert_eq!(shape("many"), Some(Shape::Many(pairs)));
        assert_eq!(shape("limit"), Some(Shape::Number));
        assert_eq!(shape("run"), Some(Shape::Words));
        assert_eq!(shape("loop"), Some(Shape::Text), "it ends");
        for key in ["table", "either", "numbers"] {
            assert_eq!(shape(key), None, "a field would break {key}");
        }
    }

    /// The real ones. A new kind of schema must not end as a blank text field
    /// that nobody looks at.
    #[cfg(target_os = "macos")]
    #[test]
    fn every_built_in_schema_has_its_fields() {
        let world = std::sync::Arc::new(navgator_local::world::Mac::new());
        let infos = navgator_local::plugins(&world).into_iter();
        let infos = infos
            .map(|plugin| plugin.info())
            .filter(|info| info.folder.is_none());
        let mut told = Vec::new();
        for info in infos {
            for (part, schema) in [("source", info.source), ("settings", info.settings)] {
                let schema = schema.unwrap_or_default();
                let plans = plans(&schema);
                let keys = schema["properties"].as_object().map_or(0, Map::len);
                assert_eq!(plans.len(), keys, "{} {part}: {schema}", info.id);
                for plan in plans {
                    let shape = match plan.shape {
                        Shape::One(all) => format!("one of {}", all.len()),
                        Shape::Many(all) => format!("any of {}", all.len()),
                        shape => format!("{shape:?}").to_lowercase(),
                    };
                    told.push(format!("{} {}: {shape}", info.id, plan.key));
                }
            }
        }
        told.sort();
        assert_eq!(
            told,
            [
                "apps first: list",
                "apps hide: list",
                "folders depth: number",
                "folders hide: list",
                "folders path: text",
                "git layout: one of 2",
                "git repos: text",
                "git run: words",
                "git worktrees: text",
                "github active: text",
                "github every: text",
                "github owners: list",
                "github program: text",
                "github show: any of 4",
                "github skip: list",
            ]
        );
    }
}
