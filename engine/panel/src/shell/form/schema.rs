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
        let named = part["$ref"].as_str().and_then(|name| name.strip_prefix('#'));
        let named = named.and_then(|name| root.pointer(name));
        for schema in named.into_iter().chain(each(&part["allOf"])) {
            found.join(further(schema));
        }
        let ways = each(&part["anyOf"]).chain(each(&part["oneOf"])).map(further);
        let is_null = |way: &Self| way.keys.get("type").is_some_and(|kind| kind == "null");
        let (nulls, ways) = ways.partition::<Vec<_>, _>(is_null);
        found.optional |= !nulls.is_empty() || ways.iter().any(|way| way.optional);
        if ways.len() == 1 || ways.iter().all(|way| !way.values.is_empty()) {
            for mut way in ways {
                way.keys.remove("title");
                // What stands at the only value says what that one means.
                if let (Some(Value::String(about)), [(_, own)]) =
                    (way.keys.remove("description"), &mut way.values[..])
                {
                    if own.is_empty() {
                        *own = about;
                    }
                }
                found.join(way);
            }
        } else {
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

    fn join(&mut self, more: Self) {
        self.keys.extend(more.keys);
        self.optional |= more.optional;
        self.values.extend(more.values);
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
        values.map(|(value, _)| (value.clone(), name(value))).collect()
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
            Some("integer" | "number") => self.steps().unwrap_or(Shape::Number),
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
                    None | Some("string") if self.is("keys") => Shape::Pressed,
                    None | Some("string") if self.is("suggest") => Shape::Picked,
                    None | Some("string") => Shape::List,
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    /// A number that says how far one step goes, and where it ends.
    fn steps(&self) -> Option<Shape> {
        let number = |key: &str| {
            let value = self.keys.get(key)?;
            value.as_i64().or_else(|| value.as_f64().map(|value| value as i64))
        };
        let by = number("step").filter(|by| *by > 0)?;
        let (least, most) = (number("minimum")?, number("maximum")?);
        (least <= most).then_some(Shape::Step { least, most, by })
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

/// Fields for the properties of an object. The required ones come first, then
/// those that `order` names.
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
                columns: part.keys.get("columns").and_then(Value::as_u64).unwrap_or(0) as usize,
                ..Plan::new(key, "", shape)
            })
        })
        .collect::<Vec<_>>();
    let order = each(&schema["order"]).filter_map(Value::as_str).collect::<Vec<_>>();
    let place = |key: &str| order.iter().position(|one| *one == key).unwrap_or(order.len());
    plans.sort_by_key(|plan| (!plan.required, place(&plan.key)));
    plans
}

/// Each field of the form for a schema and what it takes, in words. A product
/// can test with it that no schema of its plugins ends as a blank text field.
pub fn in_words(schema: &Value) -> Vec<String> {
    let shape = |shape: &Shape| match shape {
        Shape::One(all) => format!("one of {}", all.len()),
        Shape::Many(all) => format!("any of {}", all.len()),
        Shape::Step { least, most, by } => format!("{least} to {most} by {by}"),
        shape => format!("{shape:?}").to_lowercase(),
    };
    plans(schema).iter().map(|plan| format!("{}: {}", plan.key, shape(&plan.shape))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/forms.md#8
    #[test]
    fn a_schema_says_the_order_and_the_steps() {
        let wide = json!({
            "type": ["integer", "null"], "step": 10, "minimum": 0.0, "maximum": 50
        });
        let schema = json!({
            "required": ["dock"],
            "order": ["wide", "at"],
            "properties": {
                "at": { "enum": ["a", "b", "c", "d"], "default": "a", "columns": 2 },
                "beam": { "type": "integer", "step": 1 },
                "dock": { "type": "string" },
                "wide": wide
            }
        });
        let plans = plans(&schema);
        assert_eq!(
            plans.iter().map(|plan| &*plan.key).collect::<Vec<_>>(),
            ["dock", "wide", "at", "beam"]
        );
        assert_eq!(plans[1].shape, Shape::Step { least: 0, most: 50, by: 10 });
        assert_eq!(plans[2].columns, 2);
        assert_eq!(plans[3].shape, Shape::Number, "it has no end");
    }

    // spec: docs/specs/forms.md#6,9
    #[test]
    fn a_schema_becomes_fields() {
        let layout = json!({ "$ref": "#/definitions/Layout" });
        let schema = json!({
            "required": ["path"],
            "definitions": {
                "Layout": { "oneOf": [
                    { "description": "Files and .git.", "enum": ["clone"], "type": "string" },
                    { "description": "One folder for each.", "enum": ["bare"], "type": "string" }
                ] },
                "Loop": { "$ref": "#/definitions/Loop" }
            },
            "properties": {
                "deep": { "type": "boolean" },
                "depth": { "type": ["integer", "null"], "default": null },
                "either": { "anyOf": [{ "type": "string" }, { "type": "integer" }] },
                "hide": { "type": "array", "items": { "type": "string" } },
                "layout": {
                    "allOf": [layout], "default": "clone", "description": "How to make it."
                },
                "limit": { "anyOf": [{ "type": "integer" }, { "type": "null" }] },
                "loop": { "$ref": "#/definitions/Loop" },
                "many": { "type": "array", "items": layout },
                "maybe": { "anyOf": [layout, { "type": "null" }] },
                "name": { "type": "string" },
                "numbers": { "type": "array", "items": { "type": "integer" } },
                "path": { "type": "string", "title": "Folder", "suggest": true },
                "pick": { "type": "array", "items": { "type": "string" }, "suggest": true },
                "press": { "type": "array", "items": { "type": "string" }, "keys": true },
                "run": { "type": "array", "items": { "type": "string" }, "command": true },
                "size": { "enum": ["big", "not_big"] },
                "table": { "type": "object" }
            }
        });
        let plans = plans(&schema);
        assert_eq!(plans[0].label, "Folder", "the required one comes first");
        assert!(plans[0].required && plans[0].suggests);
        let plan = |key: &str| plans.iter().find(|plan| plan.key == key);
        let pairs = |names: &[(&str, &str)]| {
            let pair = |(value, name): &(&str, &str)| {
                (if value.is_empty() { Value::Null } else { json!(value) }, name.to_string().into())
            };
            names.iter().map(pair).collect::<Vec<Pair>>()
        };
        let (none, clone, bare) = (("", "Not set"), ("clone", "Clone"), ("bare", "Bare"));
        for (key, shape) in [
            ("deep", Some(on_off())),
            ("depth", Some(Shape::Number)),
            ("hide", Some(Shape::List)),
            ("layout", Some(Shape::One(pairs(&[clone, bare])))),
            ("limit", Some(Shape::Number)),
            ("loop", Some(Shape::Text)),
            ("many", Some(Shape::Many(pairs(&[clone, bare])))),
            ("maybe", Some(Shape::One(pairs(&[none, clone, bare])))),
            ("pick", Some(Shape::Picked)),
            ("press", Some(Shape::Pressed)),
            ("run", Some(Shape::Words)),
            ("size", Some(Shape::One(pairs(&[none, ("big", "Big"), ("not_big", "Not big")])))),
            // The page asks for the name itself, and no field can hold these.
            ("name", None),
            ("either", None),
            ("numbers", None),
            ("table", None),
        ] {
            assert_eq!(plan(key).map(|plan| plan.shape.clone()), shape, "{key}");
        }
        assert_eq!(
            plan("layout").expect("a field").hint,
            "How to make it. Clone: Files and .git. Bare: One folder for each."
        );
    }
}
