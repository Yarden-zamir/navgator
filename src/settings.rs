//! The settings panel: read and edit the user config file. A form edit
//! rewrites only the values that change, so the comments and the layout of
//! every other value stay.

use crate::config::{config_file_paths, config_schema_json, default_user_config_path};
use crate::engine::Engine;
use crate::model::keybindings::{
    default_keymap, target_is_compatible, BindingContext, BindingTarget, CoreAction,
};
use figment::{
    providers::{Format, Toml},
    Figment,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike};

/// Only one edit at a time reads, writes and reloads the config file.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    /// The JSON schema of the config file (`navgator config-schema`).
    #[cfg_attr(test, ts(type = "Record<string, unknown>"))]
    pub schema: Value,
    /// The file that the panel edits.
    pub file: String,
    pub text: String,
    /// The file as JSON. Keys that the file does not set are absent.
    #[cfg_attr(test, ts(type = "Record<string, unknown>"))]
    pub values: Value,
    /// Other config files that navgator also loads.
    pub other_files: Vec<String>,
    pub contexts: Vec<ContextTargets>,
    /// Ids of the configured actions, for keybindings and the picker list.
    pub action_ids: Vec<String>,
}

/// The core actions that a keybinding context accepts.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ContextTargets {
    pub context: BindingContext,
    pub core_actions: Vec<CoreAction>,
    pub configured_actions: bool,
    /// The built-in bindings, which a config chord for the same key replaces.
    pub defaults: Vec<DefaultBinding>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct DefaultBinding {
    pub chord: String,
    pub target: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum SettingsUpdate {
    /// The whole file as JSON, as `SettingsView.values` has it.
    Values {
        #[cfg_attr(test, ts(type = "Record<string, unknown>"))]
        values: Value,
        /// The values that the edit started from. With it, changes that
        /// another program made to the file meanwhile stay.
        #[serde(default)]
        #[cfg_attr(test, ts(optional, type = "Record<string, unknown>"))]
        base: Option<Value>,
    },
    /// The whole file as TOML text.
    Text {
        text: String,
        /// The text that the edit started from.
        #[serde(default)]
        #[cfg_attr(test, ts(optional))]
        base: Option<String>,
    },
}

/// Write the file, then reload the config. When the new config does not
/// load, put the old file back and return the load error.
pub fn update(engine: &Arc<Engine>, update: SettingsUpdate) -> Result<SettingsView, String> {
    let _guard = WRITE_LOCK
        .lock()
        .expect("navgator settings write lock is poisoned");
    let path = edited_file()?;
    let previous = read_file(&path)?;
    let next = match update {
        SettingsUpdate::Values { values, base: None } => apply_values(&previous, &values)?,
        SettingsUpdate::Values {
            values,
            base: Some(base),
        } => {
            let current = toml_to_json(&previous)?;
            apply_values(&previous, &rebase(&base, &current, &values)?)?
        }
        SettingsUpdate::Text { base, .. }
            if base.as_ref().is_some_and(|base| *base != previous) =>
        {
            return Err(format!(
                "{} changed on disk after you opened it. Copy your text, then open the settings again.",
                path.display()
            ));
        }
        SettingsUpdate::Text { text, .. } => text,
    };
    write_file(&path, &next)?;
    if let Err(error) = engine.reload() {
        write_file(&path, &previous)?;
        return Err(error);
    }
    view(engine)
}

pub fn view(engine: &Engine) -> Result<SettingsView, String> {
    let home = home_dir()?;
    let path = default_user_config_path(&home);
    let text = read_file(&path)?;
    let schema = config_schema_json().map_err(|error| error.to_string())?;
    let schema = serde_json::from_str(&schema)
        .map_err(|error| format!("the config schema is not JSON: {error}"))?;
    let defaults = default_keymap();
    let contexts = BindingContext::ORDERED
        .iter()
        .map(|&context| ContextTargets {
            defaults: defaults
                .bindings_for_context(context)
                .iter()
                .map(|binding| DefaultBinding {
                    chord: binding.chord.to_string(),
                    target: binding.target.as_str().to_string(),
                })
                .collect(),
            context,
            core_actions: CoreAction::ALL
                .into_iter()
                .filter(|&action| target_is_compatible(context, &BindingTarget::Core(action)))
                .collect(),
            configured_actions: target_is_compatible(
                context,
                &BindingTarget::Configured(String::new()),
            ),
        })
        .collect();
    let action_ids = engine
        .settings()
        .actions
        .items
        .iter()
        .filter_map(|action| action.id.clone())
        .collect();
    Ok(SettingsView {
        schema,
        file: path.display().to_string(),
        values: toml_to_json(&text)?,
        text,
        other_files: config_file_paths(&home)
            .into_iter()
            .filter(|other| other != &path && other.is_file())
            .map(|other| other.display().to_string())
            .collect(),
        contexts,
        action_ids,
    })
}

/// The file that the panel edits: `$NAVGATOR_CONFIG`, else the user config.
fn edited_file() -> Result<PathBuf, String> {
    Ok(default_user_config_path(&home_dir()?))
}

fn home_dir() -> Result<PathBuf, String> {
    gator::config::home_dir().map_err(|error| format!("cannot find the home folder: {error}"))
}

/// The file text, or an empty text when the file does not exist.
fn read_file(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("cannot read {}: {error}", path.display())),
    }
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    fs::write(path, text).map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn toml_to_json(text: &str) -> Result<Value, String> {
    Figment::from(Toml::string(text))
        .extract()
        .map_err(|error| format!("the config file is not valid TOML: {error}"))
}

/// Move the edit from `base` to `edited` onto `current`. Tables merge key by
/// key; any other value that changed on both sides is a conflict.
fn rebase(base: &Value, current: &Value, edited: &Value) -> Result<Value, String> {
    merge(base, current, edited, "", &|at| {
        Err(format!(
            "{at} changed on disk after you opened the settings, and you changed it too. Open the settings again to see the new value."
        ))
    })
}

/// As `rebase`, but on a conflict the edit wins. For an open form, which shows
/// the result to the user before it is saved.
pub fn rebase_draft(base: &Value, current: &Value, draft: &Value) -> Value {
    merge(base, current, draft, "", &|_| Ok(())).expect("no conflict is an error")
}

fn merge(
    base: &Value,
    current: &Value,
    edited: &Value,
    at: &str,
    clash: &dyn Fn(&str) -> Result<(), String>,
) -> Result<Value, String> {
    if base == current || current == edited {
        return Ok(edited.clone());
    }
    if base == edited {
        return Ok(current.clone());
    }
    let (Value::Object(base), Value::Object(current), Value::Object(edited)) =
        (base, current, edited)
    else {
        clash(at)?;
        return Ok(edited.clone());
    };
    let mut merged = Map::new();
    let keys = current
        .keys()
        .chain(edited.keys().filter(|key| !current.contains_key(*key)));
    for key in keys {
        let side = |map: &Map<String, Value>| map.get(key).cloned().unwrap_or(Value::Null);
        let at = if at.is_empty() {
            key.clone()
        } else {
            format!("{at}.{key}")
        };
        let value = merge(&side(base), &side(current), &side(edited), &at, clash)?;
        if !value.is_null() {
            merged.insert(key.clone(), value);
        }
    }
    Ok(Value::Object(merged))
}

/// Rewrite `text` so that it holds `values`. Values that do not change keep
/// their text, comments and position.
fn apply_values(text: &str, values: &Value) -> Result<String, String> {
    let Value::Object(new) = values else {
        return Err("settings values must be a table".to_string());
    };
    let mut document: DocumentMut = text
        .parse()
        .map_err(|error| format!("the config file is not valid TOML: {error}"))?;
    let old = toml_to_json(text)?;
    let empty = Map::new();
    merge_table(
        document.as_table_mut(),
        old.as_object().unwrap_or(&empty),
        new,
        false,
    )?;
    Ok(document.to_string())
}

/// `inline` is true inside an inline table or array, where TOML allows only
/// inline values.
fn merge_table(
    table: &mut dyn TableLike,
    old: &Map<String, Value>,
    new: &Map<String, Value>,
    inline: bool,
) -> Result<(), String> {
    let removed = table
        .iter()
        .map(|(key, _)| key.to_string())
        .filter(|key| new.get(key).is_none_or(Value::is_null))
        .collect::<Vec<_>>();
    for key in removed {
        table.remove(&key);
    }
    for (key, value) in new {
        if value.is_null() {
            continue;
        }
        match (table.get_mut(key), old.get(key)) {
            (Some(item), Some(old_value)) => merge_item(item, old_value, value, inline)?,
            _ => {
                table.insert(key, new_item(value, inline)?);
            }
        }
    }
    Ok(())
}

fn merge_item(item: &mut Item, old: &Value, new: &Value, inline: bool) -> Result<(), String> {
    if old == new {
        return Ok(());
    }
    let inline = inline || item.is_value();
    match (old, new) {
        (Value::Object(old_map), Value::Object(new_map)) => {
            if let Some(table) = item.as_table_like_mut() {
                return merge_table(table, old_map, new_map, inline);
            }
        }
        (Value::Array(old_items), Value::Array(new_items)) => {
            if let Some(tables) = item.as_array_of_tables_mut() {
                if tables.len() == old_items.len() {
                    return merge_array_of_tables(tables, old_items, new_items);
                }
            }
        }
        _ => {}
    }
    let mut replacement = new_item(new, inline)?;
    // Keep a comment after the old value, for example `key = 1 # note`.
    if let (Some(old_value), Item::Value(new_value)) = (item.as_value(), &mut replacement) {
        *new_value.decor_mut() = old_value.decor().clone();
    }
    *item = replacement;
    Ok(())
}

/// Reuse an old table for each new element, so its comments move with it:
/// an equal old element first, then one with the same `id`, then the one at
/// the same position.
fn merge_array_of_tables(
    tables: &mut ArrayOfTables,
    old: &[Value],
    new: &[Value],
) -> Result<(), String> {
    let mut unused: Vec<Option<Table>> = tables.iter().cloned().map(Some).collect();
    let mut merged = ArrayOfTables::new();
    // Sure matches first: a new table must not take the place, and with it the
    // comments, of a table that comes later.
    let mut picks: Vec<Option<usize>> = vec![None; new.len()];
    let same_id = |old: &Value, new: &Value| {
        let id = new.get("id").filter(|id| !id.is_null());
        id.is_some() && old.get("id") == id
    };
    let mut claim = |fits: &dyn Fn(usize, usize) -> bool| {
        for index in 0..new.len() {
            if picks[index].is_none() {
                picks[index] = (0..old.len()).find(|candidate| {
                    !picks.contains(&Some(*candidate)) && fits(*candidate, index)
                });
            }
        }
    };
    claim(&|candidate, index| old[candidate] == new[index]);
    claim(&|candidate, index| same_id(&old[candidate], &new[index]));
    claim(&|candidate, index| candidate == index);

    let mut last_pick = None;
    let mut reordered = false;
    for (value, pick) in new.iter().zip(picks) {
        let Value::Object(new_map) = value else {
            return Err("a list of tables can hold only tables".to_string());
        };
        let table = match pick.and_then(|candidate| Some((candidate, unused[candidate].take()?))) {
            Some((candidate, mut table)) => {
                reordered |= last_pick.is_some_and(|last| candidate < last);
                last_pick = Some(candidate);
                let empty = Map::new();
                let old_map = old[candidate].as_object().unwrap_or(&empty);
                merge_table(&mut table, old_map, new_map, false)?;
                table
            }
            None => {
                let mut table = Table::new();
                merge_table(&mut table, &Map::new(), new_map, false)?;
                table
            }
        };
        merged.push(table);
    }
    if reordered {
        // The writer sorts tables by their old place in the file. Put the
        // first one at the start of the list and let the others follow it.
        let start = tables.iter().filter_map(Table::position).min();
        for (index, table) in merged.iter_mut().enumerate() {
            forget_positions(table);
            if index == 0 {
                table.set_position(start);
            }
        }
    }
    *tables = merged;
    Ok(())
}

fn forget_positions(table: &mut Table) {
    table.set_position(None);
    for (_, item) in table.iter_mut() {
        match item {
            Item::Table(child) => forget_positions(child),
            Item::ArrayOfTables(children) => children.iter_mut().for_each(forget_positions),
            _ => {}
        }
    }
}

/// A new TOML item for `value`. Outside inline context, tables become
/// `[table]` sections and lists of tables become `[[table]]` sections.
fn new_item(value: &Value, inline: bool) -> Result<Item, String> {
    if !inline {
        match value {
            Value::Object(map) => {
                let mut table = Table::new();
                merge_table(&mut table, &Map::new(), map, false)?;
                // A table that holds only tables needs no `[header]` line.
                let only_tables = table
                    .iter()
                    .all(|(_, item)| item.is_table() || item.is_array_of_tables());
                table.set_implicit(only_tables);
                return Ok(Item::Table(table));
            }
            Value::Array(items) if !items.is_empty() && items.iter().all(Value::is_object) => {
                let mut tables = ArrayOfTables::new();
                for item in items {
                    let Item::Table(table) = new_item(item, false)? else {
                        unreachable!("a JSON object becomes a table");
                    };
                    tables.push(table);
                }
                return Ok(Item::ArrayOfTables(tables));
            }
            _ => {}
        }
    }
    Ok(Item::Value(toml_value(value)?))
}

fn toml_value(value: &Value) -> Result<toml_edit::Value, String> {
    Ok(match value {
        Value::Null => return Err("a list cannot hold an empty value".to_string()),
        Value::Bool(value) => (*value).into(),
        Value::Number(number) => match number.as_i64() {
            Some(integer) => integer.into(),
            None => number
                .as_f64()
                .ok_or_else(|| format!("{number} is not a TOML number"))?
                .into(),
        },
        Value::String(text) => text.as_str().into(),
        Value::Array(items) => {
            let mut array = Array::new();
            for item in items {
                array.push(toml_value(item)?);
            }
            array.into()
        }
        Value::Object(map) => {
            let mut table = InlineTable::new();
            for (key, item) in map {
                if !item.is_null() {
                    table.insert(key, toml_value(item)?);
                }
            }
            table.into()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{apply_values, rebase, rebase_draft, toml_to_json};
    use serde_json::json;

    const CONFIG: &str = r#"# My navgator config
[paths]
index_folders = ["/a"] # main folder

# Sort settings
[sort]
default = "recents"

# First action
[[actions.items]]
id = "one"
label = "One"
type = "navigate"

# Second action
[[actions.items]]
id = "two"
label = "Two"
type = "navigate"
"#;

    fn edit(change: impl FnOnce(&mut serde_json::Value)) -> String {
        let mut values = toml_to_json(CONFIG).expect("valid config");
        change(&mut values);
        let text = apply_values(CONFIG, &values).expect("edit applies");
        assert_eq!(toml_to_json(&text).expect("valid result"), values);
        text
    }

    #[test]
    fn unchanged_values_keep_the_text() {
        assert_eq!(edit(|_| {}), CONFIG);
    }

    #[test]
    fn a_changed_value_keeps_the_comments() {
        let text = edit(|values| values["paths"]["index_folders"] = json!(["/a", "/b"]));
        assert!(text.contains("# My navgator config"));
        assert!(text.contains("# main folder"));
        assert!(text.contains("# Sort settings"));
    }

    #[test]
    fn null_removes_a_key_and_new_tables_get_sections() {
        let text = edit(|values| {
            values["sort"]
                .as_object_mut()
                .expect("sort table")
                .remove("default");
            values["ui"] = json!({ "theme": "dark" });
        });
        assert!(!text.contains("recents"));
        assert!(text.contains("[ui]"));
    }

    #[test]
    fn a_table_of_tables_gets_no_empty_header() {
        let text = edit(|values| {
            values["keybindings"] = json!({ "navigator": { "ctrl+k": "copy-path" } });
        });
        assert!(text.contains("[keybindings.navigator]"));
        assert!(!text.contains("[keybindings]\n"));
    }

    #[test]
    fn moved_list_tables_keep_their_new_order_and_nested_tables() {
        let config = r#"[sort]
default = "recents"

# First recipe
[[create.items]]
label = "One"
shell = "true"
success_path = "/"

[[create.items.prompts]]
name = "a"
label = "A"

# Second recipe
[[create.items]]
label = "Two"
shell = "true"
success_path = "/"

[[create.items.prompts]]
name = "b"
label = "B"

[ui]
theme = "dark"
"#;
        let mut values = toml_to_json(config).expect("valid config");
        values["create"]["items"]
            .as_array_mut()
            .expect("items")
            .swap(0, 1);
        let text = apply_values(config, &values).expect("the edit applies");
        assert_eq!(toml_to_json(&text).expect("valid result"), values, "{text}");
        let place = |needle: &str| text.find(needle).expect(needle);
        assert!(place("# Second recipe") < place("# First recipe"));
        assert!(place("[sort]") < place("[[create.items]]"));
        assert!(place("# First recipe") < place("[ui]"));
    }

    #[test]
    fn an_edit_keeps_what_another_program_wrote_meanwhile() {
        let base = json!({ "sort": { "default": "match" }, "ui": { "theme": "dark" } });
        let mut edited = base.clone();
        edited["ui"]["theme"] = json!("light");
        let mut current = base.clone();
        current["sort"]["pin_current_project"] = json!(false);
        current["app"] = json!({ "hotkey": "none" });
        assert_eq!(
            rebase(&base, &current, &edited).expect("no conflict"),
            json!({
                "sort": { "default": "match", "pin_current_project": false },
                "ui": { "theme": "light" },
                "app": { "hotkey": "none" },
            })
        );
        // A key that the edit removed goes, and a clash names the setting.
        edited["sort"]
            .as_object_mut()
            .expect("a table")
            .remove("default");
        let merged = rebase(&base, &current, &edited).expect("no conflict");
        assert_eq!(merged["sort"], json!({ "pin_current_project": false }));
        current["ui"]["theme"] = json!("auto");
        let error = rebase(&base, &current, &edited).expect_err("a conflict");
        assert!(error.starts_with("ui.theme changed on disk"), "{error}");
        // In a form, the clash keeps the edit and the rest still merges.
        let draft = rebase_draft(&base, &current, &edited);
        assert_eq!(draft["ui"]["theme"], json!("light"));
        assert_eq!(draft["app"], json!({ "hotkey": "none" }));
    }

    #[test]
    fn a_duplicate_leaves_the_comments_of_the_others_alone() {
        let config = "# First\n[[actions.items]]\nid = \"a\"\nlabel = \"A\"\n\n# Second\n[[actions.items]]\nid = \"b\"\nlabel = \"B\"\n";
        let mut values = toml_to_json(config).expect("valid config");
        let items = values["actions"]["items"].as_array_mut().expect("items");
        let mut copy = items[0].clone();
        copy["id"] = json!("copy");
        items.insert(1, copy);
        let text = apply_values(config, &values).expect("the edit applies");
        assert_eq!(toml_to_json(&text).expect("valid result"), values, "{text}");
        assert!(
            text.contains("# Second\n[[actions.items]]\nid = \"b\""),
            "{text}"
        );
        assert!(
            text.contains("# First\n[[actions.items]]\nid = \"a\""),
            "{text}"
        );
    }

    #[test]
    fn a_removed_list_table_takes_its_comment_along() {
        let text = edit(|values| {
            let items = values["actions"]["items"].as_array_mut().expect("items");
            items.remove(0);
        });
        assert!(!text.contains("# First action"));
        assert!(text.contains("# Second action"));
    }
}
