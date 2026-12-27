//! Edit a TOML config file in place while preserving comments, formatting and
//! key order. Pure string/JSON transforms so it works on native and wasm32.

use crate::problem::Problem;
use serde_json::{Map, Value};
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike};

/// Parse TOML text into a JSON value.
pub fn toml_to_json(text: &str) -> Result<Value, Problem> {
    toml::from_str::<Value>(text)
        .map_err(|error| Problem::new("The config file is not valid TOML").because(error))
}

/// Rewrite `text` so that it holds `values`. Values that do not change keep
/// their text, comments and position.
pub fn apply_values(text: &str, values: &Value) -> Result<String, Problem> {
    let Value::Object(new) = values else {
        return Err(Problem::new("Settings values must be a table"));
    };
    let mut document: DocumentMut = text
        .parse()
        .map_err(|error| Problem::new("The config file is not valid TOML").because(error))?;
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

/// Set (or remove, when `value` is `Value::Null`) a single dotted key path such
/// as `"look.theme"` or `"app.hotkey"`, keeping all other values and comments.
pub fn set_path(text: &str, path: &str, value: &Value) -> Result<String, Problem> {
    let parts: Vec<&str> = path.split('.').filter(|part| !part.is_empty()).collect();
    if parts.is_empty() {
        return Err(Problem::new("The setting path is empty"));
    }
    let mut values = toml_to_json(text)?;
    let Some(root) = values.as_object_mut() else {
        return Err(Problem::new("The config file must be a table"));
    };
    let mut current = root;
    for &key in &parts[..parts.len() - 1] {
        let entry = current
            .entry(key.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        current = entry
            .as_object_mut()
            .expect("inserted or replaced with object");
    }
    let leaf = parts[parts.len() - 1];
    if value.is_null() {
        current.remove(leaf);
        for depth in (1..parts.len()).rev() {
            if !has_comment(text, &parts[..depth])? {
                prune(&mut values, &parts[..depth]);
            }
        }
    } else {
        current.insert(leaf.to_string(), value.clone());
    }
    apply_values(text, &values)
}

/// Take out a table that has nothing in it any more.
fn prune(values: &mut Value, path: &[&str]) {
    let Some((leaf, parents)) = path.split_last() else {
        return;
    };
    let parent = parents
        .iter()
        .try_fold(values, |table, key| table.get_mut(*key));
    if let Some(parent) = parent.and_then(Value::as_object_mut) {
        let is_empty = |value: &Value| value.as_object().is_some_and(Map::is_empty);
        if parent.get(*leaf).is_some_and(is_empty) {
            parent.remove(*leaf);
        }
    }
}

/// The user wrote a comment at this value or table, which goes when it goes.
pub fn has_comment(text: &str, path: &[&str]) -> Result<bool, Problem> {
    let document: DocumentMut = text
        .parse()
        .map_err(|error| Problem::new("The config file is not valid TOML").because(error))?;
    let Some((leaf, parents)) = path.split_last() else {
        return Ok(false);
    };
    let mut table: &dyn TableLike = document.as_table();
    for key in parents {
        match table.get(key).and_then(Item::as_table_like) {
            Some(child) => table = child,
            None => return Ok(false),
        }
    }
    let Some((key, item)) = table.get_key_value(leaf) else {
        return Ok(false);
    };
    let own = match item {
        Item::Table(table) => Some(table.decor()),
        Item::Value(value) => Some(value.decor()),
        _ => None,
    };
    let around = own.into_iter().chain([key.leaf_decor()]);
    let mut around = around.flat_map(|decor| [decor.prefix(), decor.suffix()]);
    Ok(around.any(|text| {
        let text = text.and_then(|text| text.as_str());
        text.is_some_and(|text| text.contains('#'))
    }))
}

/// Take back the change from `before` to `after` in the text of now. What
/// another program wrote since then stays.
pub fn undo(before: &str, after: &str, now: &str) -> Result<String, Problem> {
    if now == after {
        return Ok(before.to_string());
    }
    let values = rebase(
        &toml_to_json(after)?,
        &toml_to_json(now)?,
        &toml_to_json(before)?,
    )?;
    apply_values(now, &values)
}

/// Move the edit from `base` to `edited` onto `current`. Tables merge key by
/// key, and one that is not there is an empty one. Any other value that changed
/// on both sides is a conflict.
pub fn rebase(base: &Value, current: &Value, edited: &Value) -> Result<Value, Problem> {
    merge(base, current, edited, "", &|at| {
        Err(Problem::new(format!("{at} changed on disk")).because(
            "It changed after you opened the settings, and you changed it too. Open the settings again to see the new value.",
        ))
    })
}

/// As [`rebase`], but on a conflict the edit wins. For an open form, which
/// shows the result to the user before it is saved.
pub fn rebase_draft(base: &Value, current: &Value, draft: &Value) -> Value {
    merge(base, current, draft, "", &|_| Ok(())).expect("no conflict is an error")
}

fn merge(
    base: &Value,
    current: &Value,
    edited: &Value,
    at: &str,
    clash: &dyn Fn(&str) -> Result<(), Problem>,
) -> Result<Value, Problem> {
    if base == current || current == edited {
        return Ok(edited.clone());
    }
    if base == edited {
        return Ok(current.clone());
    }
    let none = Map::new();
    let table = |value| match value {
        &Value::Null => Some(&none),
        value => Value::as_object(value),
    };
    let gone = current.is_null() || edited.is_null();
    let (Some(base), Some(current), Some(edited)) = (table(base), table(current), table(edited))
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
    if gone && merged.is_empty() {
        return Ok(Value::Null);
    }
    Ok(Value::Object(merged))
}

/// `inline` is true inside an inline table or array, where TOML allows only
/// inline values.
fn merge_table(
    table: &mut dyn TableLike,
    old: &Map<String, Value>,
    new: &Map<String, Value>,
    inline: bool,
) -> Result<(), Problem> {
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
        let was_empty = old.get(key).and_then(Value::as_array);
        if !inline && old.get(key) != Some(value) && was_empty.is_some_and(Vec::is_empty) {
            // An empty list says nothing about how the user writes tables, and
            // its place among the first keys is wrong for them.
            table.remove(key);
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

fn merge_item(item: &mut Item, old: &Value, new: &Value, inline: bool) -> Result<(), Problem> {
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
                // Without its last table, nothing would be left in the file, and
                // a missing list means the default one. That needs a `[]`.
                if tables.len() == old_items.len() && !new_items.is_empty() {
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
) -> Result<(), Problem> {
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
            return Err(Problem::new("A list of tables can hold only tables"));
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
fn new_item(value: &Value, inline: bool) -> Result<Item, Problem> {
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

fn toml_value(value: &Value) -> Result<toml_edit::Value, Problem> {
    Ok(match value {
        Value::Null => return Err(Problem::new("A list cannot hold an empty value")),
        Value::Bool(value) => (*value).into(),
        Value::Number(number) => match number.as_i64() {
            Some(integer) => integer.into(),
            None => number
                .as_f64()
                .ok_or_else(|| Problem::new(format!("{number} is not a TOML number")))?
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
    use super::{apply_values, has_comment, rebase, rebase_draft, set_path, toml_to_json, undo};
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
    fn set_path_updates_and_removes_one_value() {
        let text = set_path(CONFIG, "look.theme", &json!("catppuccin")).expect("set");
        assert!(text.contains("# My navgator config"));
        assert!(text.contains("theme = \"catppuccin\""));

        let removed = set_path(&text, "sort.default", &json!(null)).expect("remove");
        assert!(!removed.contains("recents"));
        assert!(removed.contains("theme = \"catppuccin\""));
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
        assert!(
            error.title.starts_with("ui.theme changed on disk"),
            "{error}"
        );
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
    fn a_list_can_get_empty_and_full_again() {
        let text = "# Mine\n[look]\nsize = 14\n\n[[rules]]\nwhen = \"a\"\nhide = true\n";
        let empty = set_path(text, "rules", &json!([])).expect("the edit applies");
        assert_eq!(
            toml_to_json(&empty).expect("valid")["rules"],
            json!([]),
            "a missing list would mean the default one: {empty}"
        );
        let rules = json!([{ "when": "b", "hide": true }]);
        let full = set_path(&empty, "rules", &rules).expect("the edit applies");
        assert_eq!(toml_to_json(&full).expect("valid")["rules"], rules);
        assert!(full.contains("[[rules]]"), "{full}");
        assert!(full.starts_with("# Mine"), "{full}");
    }

    #[test]
    fn undo_leaves_the_work_of_others_alone() {
        let after = set_path(CONFIG, "sort.default", &json!("name")).expect("set");
        assert_eq!(undo(CONFIG, &after, &after).expect("undo"), CONFIG);
        let later = format!("{after}\n# Later\n[app]\nhotkey = \"off\"\n");
        let back = undo(CONFIG, &after, &later).expect("undo");
        assert!(back.contains("default = \"recents\""), "{back}");
        assert!(back.contains("# Later\n[app]"), "{back}");
        let clash = set_path(&after, "sort.default", &json!("match")).expect("set");
        assert!(undo(CONFIG, &after, &clash).is_err(), "it changed again");
    }

    #[test]
    fn undo_of_a_new_section_keeps_what_others_put_there() {
        let after = set_path("", "look.density", &json!("compact")).expect("set");
        let now = format!("{after}mode = \"dark\"\n");
        let back = undo("", &after, &now).expect("undo");
        let values = toml_to_json(&back).expect("valid");
        assert_eq!(values, json!({ "look": { "mode": "dark" } }), "{back}");
        // Again, with the other setting still there.
        let again = undo(&after, "", &back).expect("redo");
        let values = toml_to_json(&again).expect("valid");
        assert_eq!(values["look"]["density"], "compact");
        assert_eq!(values["look"]["mode"], "dark");
        // The same value of both is still a conflict.
        let clash = now.replace("compact", "roomy");
        assert!(undo("", &after, &clash).is_err());
        // Without anything of others, the section goes too.
        let noted = format!("{after}\n# Later\n[app]\nhotkey = \"off\"\n");
        let back = undo("", &after, &noted).expect("undo");
        assert!(!back.contains("[look]"), "{back}");
    }

    #[test]
    fn an_empty_section_goes_unless_it_has_a_comment() {
        let gone = |text: &str| set_path(text, "look.mode", &json!(null)).expect("it goes");
        assert_eq!(gone("[look]\nmode = \"dark\"\n"), "");
        let own = gone("# Mine\n[look]\nmode = \"dark\"\n");
        assert!(own.contains("# Mine"), "{own}");
        assert!(gone("[look]\nmode = \"dark\"\nsize = 12\n").contains("[look]"));
        let text = "[look]\n# At night\nmode = \"dark\"\nsize = 12 # small\ntheme = \"x\"\n";
        for (path, has) in [("mode", true), ("size", true), ("theme", false)] {
            assert_eq!(has_comment(text, &["look", path]).expect("valid"), has);
        }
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
