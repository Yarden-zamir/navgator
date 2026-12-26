//! Changes to the config file. The rest of it stays as the user wrote it.

use super::Shell;
use gpui::{Context, Window};
use navgator_core::{
    config::FILE, edit, host::Host, plugin::Values, problem::Problem, world::Place,
};
use serde_json::{json, Map, Value};
use std::sync::Arc;

fn read(host: &Host) -> Result<String, Problem> {
    let text = host.world().read(Place::Config, FILE)?;
    Ok(text.unwrap_or_default())
}

/// `path` is a part and a name, such as `look.theme`.
pub fn set(host: &Arc<Host>, path: &str, value: &Value) -> Result<(), Problem> {
    let text = edit::set_path(&read(host)?, path, value)?;
    host.write_config(&text)
}

/// Add an entry to `[[sources]]`. A file without that part used the default
/// sources, so they come along.
fn add_source(host: &Arc<Host>, source: Map<String, Value>) -> Result<(), Problem> {
    let mut sources = serde_json::to_value(&host.config().sources)
        .map_err(|error| Problem::new("Cannot add the source").because(error))?;
    if let Some(all) = sources.as_array_mut() {
        all.push(Value::Object(source));
    }
    set(host, "sources", &sources)
}

/// The value of a form field in the type that the schema asks for.
fn typed(schema: &Value, text: &str) -> Value {
    let kind = schema.get("type").and_then(Value::as_str);
    match kind {
        Some("boolean") => json!(text == "true"),
        Some("integer" | "number") => serde_json::from_str(text).unwrap_or(json!(text)),
        Some("array") => json!(text
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()),
        _ => json!(text),
    }
}

impl Shell {
    pub(super) fn set(
        &mut self,
        path: &str,
        value: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(problem) = set(&self.host, path, value) {
            self.trouble(problem, window, cx);
        }
    }

    /// Save what the form of a source says. Empty fields keep their default.
    pub(super) fn save_source(&self, plugin: &str, values: &Values) -> Result<(), Problem> {
        let schema = self
            .host
            .plugins()
            .find(|info| info.id == plugin)
            .and_then(|info| info.source.clone())
            .unwrap_or_default();
        let mut source = Map::from_iter([("plugin".to_string(), json!(plugin))]);
        for (key, text) in values {
            if !text.trim().is_empty() {
                let schema = &schema["properties"][key];
                source.insert(key.clone(), typed(schema, text.trim()));
            }
        }
        add_source(&self.host, source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_texts_get_the_type_of_the_schema() {
        let typed = |kind: &str, text: &str| typed(&json!({ "type": kind }), text);
        assert_eq!(typed("string", "~/x"), json!("~/x"));
        assert_eq!(typed("array", "mine, starred,"), json!(["mine", "starred"]));
        assert_eq!(typed("integer", "3"), json!(3));
        assert_eq!(typed("boolean", "true"), json!(true));
    }
}
