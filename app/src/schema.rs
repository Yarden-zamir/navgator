//! Read the config JSON schema for the settings form, and edit JSON values
//! by path. No UI code.

use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Seg {
    Key(String),
    Index(usize),
}

impl Seg {
    pub fn key(name: &str) -> Self {
        Seg::Key(name.to_string())
    }
}

/// A stable id for the value at `path`.
pub fn id(path: &[Seg]) -> String {
    path.iter()
        .map(|seg| match seg {
            Seg::Key(key) => key.clone(),
            Seg::Index(index) => index.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/")
}

pub fn get<'a>(root: &'a Value, path: &[Seg]) -> Option<&'a Value> {
    path.iter().try_fold(root, |node, seg| match seg {
        Seg::Key(key) => node.get(key),
        Seg::Index(index) => node.get(index),
    })
}

/// Set the value at `path`. `None` removes it, together with the tables and
/// lists above it that become empty, so the file keeps no empty sections.
pub fn set(node: &mut Value, path: &[Seg], value: Option<Value>) {
    let Some((first, rest)) = path.split_first() else {
        return;
    };
    let removes = value.is_none();
    match first {
        Seg::Key(key) => {
            if !node.is_object() {
                *node = Value::Object(Map::new());
            }
            let map = node.as_object_mut().expect("the node is an object");
            if rest.is_empty() {
                match value {
                    Some(value) => {
                        map.insert(key.clone(), value);
                    }
                    None => {
                        map.remove(key);
                    }
                }
                return;
            }
            let child = map.entry(key.clone()).or_insert_with(|| match rest[0] {
                Seg::Key(_) => Value::Object(Map::new()),
                Seg::Index(_) => Value::Array(Vec::new()),
            });
            set(child, rest, value);
            if removes && is_empty(child) {
                map.remove(key);
            }
        }
        Seg::Index(index) => {
            let Some(items) = node.as_array_mut() else {
                return;
            };
            if !rest.is_empty() {
                if let Some(child) = items.get_mut(*index) {
                    set(child, rest, value);
                }
                return;
            }
            match value {
                Some(value) if *index < items.len() => items[*index] = value,
                Some(value) => items.push(value),
                None if *index < items.len() => {
                    items.remove(*index);
                }
                None => {}
            }
        }
    }
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

/// Follow `$ref` and drop the `null` option of optional values. The outer
/// title and description win over the referenced ones.
pub fn resolve(schema: &Value, root: &Value) -> Value {
    let mut current = schema.as_object().cloned().unwrap_or_default();
    for wrapper in ["anyOf", "allOf"] {
        let options = current
            .get(wrapper)
            .and_then(Value::as_array)
            .map(|options| {
                options
                    .iter()
                    .filter(|option| option.get("type") != Some(&Value::from("null")))
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if let [Value::Object(only)] = options.as_slice() {
            current.remove(wrapper);
            current = overlay(only.clone(), current);
        }
    }
    let reference = current
        .remove("$ref")
        .and_then(|reference| reference.as_str().map(str::to_string));
    if let Some(name) = reference
        .as_deref()
        .and_then(|path| path.rsplit('/').next())
    {
        let target = &root["definitions"][name];
        if let Value::Object(target) = resolve(target, root) {
            current = overlay(target, current);
        }
    }
    let types = current.get("type").and_then(Value::as_array).map(|types| {
        types
            .iter()
            .filter(|name| *name != &Value::from("null"))
            .cloned()
            .collect::<Vec<_>>()
    });
    if let Some([only]) = types.as_deref() {
        current.insert("type".to_string(), only.clone());
    }
    Value::Object(current)
}

fn overlay(mut base: Map<String, Value>, outer: Map<String, Value>) -> Map<String, Value> {
    base.extend(outer);
    base
}

pub fn text<'a>(schema: &'a Value, key: &str) -> Option<&'a str> {
    schema.get(key).and_then(Value::as_str)
}

pub fn properties(schema: &Value) -> Vec<(String, Value)> {
    schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn is_required(schema: &Value, key: &str) -> bool {
    schema
        .get("required")
        .and_then(Value::as_array)
        .is_some_and(|keys| keys.iter().any(|candidate| candidate == key))
}

/// The options of an enum. schemars writes documented enums as `oneOf`.
pub fn enum_options(schema: &Value) -> Vec<String> {
    let strings = |value: &Value| {
        value
            .get("enum")
            .and_then(Value::as_array)
            .map(|options| {
                options
                    .iter()
                    .filter_map(|option| option.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let own = strings(schema);
    if !own.is_empty() {
        return own;
    }
    match schema.get("oneOf").and_then(Value::as_array) {
        Some(options) if options.iter().all(|option| option.get("enum").is_some()) => {
            options.iter().flat_map(strings).collect()
        }
        _ => Vec::new(),
    }
}

/// The variants of a tagged union, such as the kinds of an action: the value
/// of `type` and the schema of its keys.
pub fn variants(schema: &Value) -> Vec<(String, Value)> {
    schema
        .get("oneOf")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|variant| {
            let name = variant["properties"]["type"]["enum"][0].as_str()?;
            Some((name.to_string(), variant.clone()))
        })
        .collect()
}

/// A starting value with every required key.
pub fn initial(schema: &Value, root: &Value) -> Value {
    let schema = resolve(schema, root);
    if let Some(first) = enum_options(&schema).into_iter().next() {
        return Value::from(first);
    }
    match text(&schema, "type") {
        Some("boolean") => Value::Bool(false),
        Some("integer" | "number") => schema.get("minimum").cloned().unwrap_or(Value::from(0)),
        Some("array") => Value::Array(Vec::new()),
        Some("object") => {
            let mut value = Map::new();
            let first = variants(&schema)
                .into_iter()
                .next()
                .map(|(_, schema)| schema);
            for source in [Some(schema), first].into_iter().flatten() {
                for (key, child) in properties(&source) {
                    if is_required(&source, &key) {
                        value.insert(key, initial(&child, root));
                    }
                }
            }
            Value::Object(value)
        }
        _ => Value::from(""),
    }
}

/// Switch a tagged value to another variant: keep the shared keys, drop the
/// keys of the old variant and add the required ones of the new.
pub fn switch_variant(value: &Value, name: &str, schema: &Value, root: &Value) -> Value {
    let shared = properties(schema);
    let mut next = value
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| shared.iter().any(|(name, _)| name == *key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<Map<_, _>>();
    if let Some((_, variant)) = variants(schema).into_iter().find(|(kind, _)| kind == name) {
        for (key, child) in properties(&variant) {
            if is_required(&variant, &key) {
                next.insert(key, initial(&child, root));
            }
        }
    }
    next.insert("type".to_string(), Value::from(name));
    Value::Object(next)
}

/// True when the key, title or description of this value or of one below it
/// contains `filter`.
pub fn matches(name: &str, schema: &Value, root: &Value, filter: &str, depth: usize) -> bool {
    if filter.is_empty() {
        return true;
    }
    let schema = resolve(schema, root);
    let own = format!(
        "{name} {} {}",
        text(&schema, "title").unwrap_or_default(),
        text(&schema, "description").unwrap_or_default()
    );
    if own.to_lowercase().contains(filter) {
        return true;
    }
    if depth > 4 {
        return false;
    }
    let mut children = properties(&schema);
    for (_, variant) in variants(&schema) {
        children.extend(properties(&variant));
    }
    if let Some(items) = schema.get("items") {
        children.push((String::new(), items.clone()));
    }
    children
        .iter()
        .any(|(key, child)| matches(key, child, root, filter, depth + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        serde_json::from_str(&navgator::config::config_schema_json().expect("a schema"))
            .expect("the schema is JSON")
    }

    fn path(text: &str) -> Vec<Seg> {
        text.split('/')
            .map(|part| part.parse().map_or_else(|_| Seg::key(part), Seg::Index))
            .collect()
    }

    #[test]
    fn values_change_by_path_and_leave_no_empty_tables() {
        let mut value = json!({ "sort": { "default": "match" } });
        set(&mut value, &path("ui/theme"), Some(json!("dark")));
        set(
            &mut value,
            &path("paths/index_folders/0"),
            Some(json!("~/a")),
        );
        set(
            &mut value,
            &path("paths/index_folders/1"),
            Some(json!("~/b")),
        );
        assert_eq!(
            value["paths"]["index_folders"],
            json!(["~/a", "~/b"]),
            "a new list grows in order"
        );
        set(&mut value, &path("paths/index_folders/0"), None);
        assert_eq!(
            get(&value, &path("paths/index_folders/0")),
            Some(&json!("~/b"))
        );
        set(&mut value, &path("sort/default"), None);
        set(&mut value, &path("paths/index_folders/0"), None);
        assert_eq!(value, json!({ "ui": { "theme": "dark" } }));
    }

    /// Every setting of the real schema must have a control, so a new config
    /// key cannot show up as something the form cannot edit.
    #[test]
    fn the_form_knows_every_type_of_the_config_schema() {
        fn check(name: &str, schema: &Value, root: &Value, depth: usize) {
            assert!(depth < 12, "{name} nests too deep");
            let schema = resolve(schema, root);
            if !enum_options(&schema).is_empty() {
                return;
            }
            match text(&schema, "type") {
                Some("boolean" | "integer" | "number" | "string") => {}
                Some("array") => check(name, &schema["items"], root, depth + 1),
                Some("object") => {
                    for (key, child) in properties(&schema) {
                        check(&key, &child, root, depth + 1);
                    }
                    for (_, variant) in variants(&schema) {
                        for (key, child) in properties(&variant) {
                            if key != "type" {
                                check(&key, &child, root, depth + 1);
                            }
                        }
                    }
                }
                other => panic!("{name} has no control for {other:?}: {schema}"),
            }
        }
        let root = schema();
        for (name, section) in properties(&root) {
            check(&name, &section, &root, 0);
        }
    }

    #[test]
    fn a_new_action_has_its_required_keys_and_can_change_type() {
        let root = schema();
        let actions = resolve(&root["properties"]["actions"], &root);
        let items = resolve(&actions["properties"]["items"], &root);
        let item = resolve(&items["items"], &root);
        let mut action = initial(&item, &root);
        assert_eq!(action["type"], "navigate");
        action["label"] = json!("Mine");
        let command = switch_variant(&action, "command", &item, &root);
        assert_eq!(
            (&command["type"], &command["label"], &command["command"]),
            (&json!("command"), &json!("Mine"), &json!(""))
        );
        let url = switch_variant(&command, "open-url", &item, &root);
        assert!(url.get("command").is_none() && url.get("url").is_some());
    }

    #[test]
    fn the_filter_finds_nested_settings() {
        let root = schema();
        let section = &root["properties"]["paths"];
        assert!(matches("paths", section, &root, "index", 0));
        assert!(!matches("paths", section, &root, "hotkey", 0));
        assert!(matches(
            "app",
            &root["properties"]["app"],
            &root,
            "hotkey",
            0
        ));
    }
}
