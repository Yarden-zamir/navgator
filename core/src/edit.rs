//! Edit a TOML config file in place while preserving comments, formatting and
//! key order. Pure string/JSON transforms so it works on native and wasm32.

use crate::problem::Problem;
use serde_json::{json, Map, Value};
use std::fmt::Display;
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike};

fn not_toml(error: impl Display) -> Problem {
    Problem::new("The config file is not valid TOML").because(error)
}

/// Parse TOML text into a JSON value.
pub fn toml_to_json(text: &str) -> Result<Value, Problem> {
    toml::from_str(text).map_err(not_toml)
}

/// Rewrite `text` so that it holds `values`. Values that do not change keep
/// their text, comments and position. A key that is null goes.
pub fn apply_values(text: &str, values: &Value) -> Result<String, Problem> {
    let new = values.as_object();
    let new = new.ok_or_else(|| Problem::new("Settings values must be a table"))?;
    let mut document = text.parse::<DocumentMut>().map_err(not_toml)?;
    change_table(document.as_table_mut(), &toml_to_json(text)?, new, false)?;
    Ok(document.to_string())
}

/// Set (or remove, when `value` is `Value::Null`) a single dotted key path such
/// as `"look.theme"` or `"app.hotkey"`, keeping all other values and comments.
pub fn set_path(text: &str, path: &str, value: &Value) -> Result<String, Problem> {
    let path = path.split('.').filter(|part| !part.is_empty()).collect::<Vec<_>>();
    if path.is_empty() {
        return Err(Problem::new("The setting path is empty"));
    }
    let mut values = toml_to_json(text)?;
    let mut place = &mut values;
    for key in &path {
        if !place.is_object() {
            *place = json!({});
        }
        place = &mut place[*key];
    }
    *place = value.clone();
    if value.is_null() {
        // Take out the tables that have nothing in them any more.
        for depth in (1..path.len()).rev() {
            let table = path[..depth].iter().fold(&mut values, |table, key| &mut table[*key]);
            let rest = table.as_object().into_iter().flat_map(Map::values);
            if rest.into_iter().all(Value::is_null) && !has_comment(text, &path[..depth])? {
                *table = Value::Null;
            }
        }
    }
    apply_values(text, &values)
}

/// The user wrote a comment at this value or table, which goes when it goes.
pub fn has_comment(text: &str, path: &[&str]) -> Result<bool, Problem> {
    let document = text.parse::<DocumentMut>().map_err(not_toml)?;
    let Some((leaf, parents)) = path.split_last() else {
        return Ok(false);
    };
    let parent = parents.iter().try_fold(document.as_item(), |table, key| table.get(*key));
    let found = parent.and_then(Item::as_table_like).and_then(|table| table.get_key_value(leaf));
    let around = found.into_iter().flat_map(|(key, item)| {
        let value = item.as_value().map(toml_edit::Value::decor);
        [Some(key.leaf_decor()), item.as_table().map(Table::decor), value]
    });
    let mut texts = around.flatten().flat_map(|decor| [decor.prefix(), decor.suffix()]).flatten();
    Ok(texts.any(|text| text.as_str().is_some_and(|text| text.contains('#'))))
}

/// Take back the change from `before` to `after` in the text of now. What
/// another program wrote since then stays.
pub fn undo(before: &str, after: &str, now: &str) -> Result<String, Problem> {
    if now == after {
        return Ok(before.to_string());
    }
    let values = rebase(&toml_to_json(after)?, &toml_to_json(now)?, &toml_to_json(before)?)?;
    apply_values(now, &values)
}

/// Move the edit from `base` to `edited` onto `current`. Tables merge key by
/// key, and one that is not there is an empty one. Any other value that changed
/// on both sides is a conflict.
pub fn rebase(base: &Value, current: &Value, edited: &Value) -> Result<Value, Problem> {
    let mut conflicts = Vec::new();
    let merged = merge(base, current, edited, "", &mut conflicts);
    match conflicts.first() {
        None => Ok(merged),
        Some(at) => Err(Problem::new(format!("{at} changed on disk")).because(
            "It changed after you opened the settings, and you changed it too. Open the settings again to see the new value.",
        )),
    }
}

/// As [`rebase`], but on a conflict the edit wins. For an open form, which
/// shows the result to the user before it is saved.
pub fn rebase_draft(base: &Value, current: &Value, draft: &Value) -> Value {
    merge(base, current, draft, "", &mut Vec::new())
}

fn merge(
    base: &Value,
    current: &Value,
    edited: &Value,
    at: &str,
    conflicts: &mut Vec<String>,
) -> Value {
    if base == edited {
        return current.clone();
    }
    if base == current || current == edited {
        return edited.clone();
    }
    let sides = [base, current, edited];
    if !sides.iter().all(|side| side.is_object() || side.is_null()) {
        conflicts.push(at.to_string());
        return edited.clone();
    }
    let mut merged = Map::new();
    for key in [current, edited].into_iter().filter_map(Value::as_object).flat_map(Map::keys) {
        let at = if at.is_empty() { key.clone() } else { format!("{at}.{key}") };
        let [base, current, edited] = sides.map(|side| side.get(key).unwrap_or(&Value::Null));
        if !merged.contains_key(key) {
            let value = merge(base, current, edited, &at, conflicts);
            merged.insert(key.clone(), value);
        }
    }
    merged.retain(|_, value| !value.is_null());
    if merged.is_empty() && (current.is_null() || edited.is_null()) {
        return Value::Null;
    }
    Value::Object(merged)
}

/// Make a table that held `old` hold `new`. `inline` is true inside an inline
/// table or array, where TOML allows only inline values.
fn change_table(
    table: &mut dyn TableLike,
    old: &Value,
    new: &Map<String, Value>,
    inline: bool,
) -> Result<(), Problem> {
    let keys = table.iter().map(|(key, _)| key.to_string()).collect::<Vec<_>>();
    for key in keys {
        if new.get(&key).is_none_or(Value::is_null) {
            table.remove(&key);
        }
    }
    for (key, value) in new.iter().filter(|(_, value)| !value.is_null()) {
        let old = old.get(key).unwrap_or(&Value::Null);
        if old == value {
            continue;
        }
        if !inline && *old == json!([]) {
            // An empty list says nothing about how the user writes tables, and
            // its place among the first keys is wrong for them.
            table.remove(key);
        }
        match table.get_mut(key) {
            Some(item) => change_item(item, old, value, inline)?,
            None => drop(table.insert(key, new_item(value, inline)?)),
        }
    }
    Ok(())
}

fn change_item(item: &mut Item, old: &Value, new: &Value, inline: bool) -> Result<(), Problem> {
    let inline = inline || item.is_value();
    if let (Some(table), Value::Object(new)) = (item.as_table_like_mut(), new) {
        return change_table(table, old, new, inline);
    }
    if let (Some(tables), Value::Array(old), Value::Array(new)) =
        (item.as_array_of_tables_mut(), old, new)
    {
        // Without its last table, nothing would be left in the file, and a
        // missing list means the default one. That needs a `[]`.
        if !new.is_empty() {
            return change_tables(tables, old, new);
        }
    }
    let mut new = new_item(new, inline)?;
    // Keep a comment after the old value, for example `key = 1 # note`.
    if let (Some(old), Some(new)) = (item.as_value(), new.as_value_mut()) {
        *new.decor_mut() = old.decor().clone();
    }
    *item = new;
    Ok(())
}

/// Reuse an old table for each new element, so its comments move with it:
/// an equal old element first, then one with the same `id`, then the one at
/// the same position.
fn change_tables(tables: &mut ArrayOfTables, old: &[Value], new: &[Value]) -> Result<(), Problem> {
    let mut picks = vec![None; new.len()];
    // Sure matches first: a new table must not take the place, and with it the
    // comments, of a table that comes later.
    let same_id = |from: usize, to: usize| {
        let id = new[to].get("id").filter(|id| !id.is_null());
        id.is_some() && old[from].get("id") == id
    };
    let ways: [&dyn Fn(usize, usize) -> bool; 3] =
        [&|from, to| old[from] == new[to], &same_id, &|from, to| from == to];
    for fits in ways {
        for to in 0..new.len() {
            let mut free = (0..old.len()).filter(|from| !picks.contains(&Some(*from)));
            picks[to] = picks[to].or_else(|| free.find(|from| fits(*from, to)));
        }
    }
    let mut changed = ArrayOfTables::new();
    for (new, pick) in new.iter().zip(&picks) {
        let new = new.as_object();
        let new = new.ok_or_else(|| Problem::new("A list of tables can hold only tables"))?;
        let mut table = pick.and_then(|from| tables.get(from)).cloned().unwrap_or_default();
        let old = pick.map_or(&Value::Null, |from| &old[from]);
        change_table(&mut table, old, new, false)?;
        changed.push(table);
    }
    if !picks.iter().flatten().is_sorted() {
        // The writer sorts tables by their old place in the file. Put the
        // first one at the start of the list and let the others follow it.
        let start = tables.iter().filter_map(Table::position).min();
        changed.iter_mut().for_each(forget_positions);
        if let Some(first) = changed.get_mut(0) {
            first.set_position(start);
        }
    }
    *tables = changed;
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
    match value {
        Value::Object(new) if !inline => {
            let mut table = Table::new();
            change_table(&mut table, &Value::Null, new, false)?;
            // A table that holds only tables needs no `[header]` line.
            let only_tables =
                table.iter().all(|(_, item)| item.is_table() || item.is_array_of_tables());
            table.set_implicit(only_tables);
            Ok(table.into())
        }
        Value::Array(new) if !inline && !new.is_empty() && new.iter().all(Value::is_object) => {
            let mut tables = ArrayOfTables::new();
            change_tables(&mut tables, &[], new)?;
            Ok(tables.into())
        }
        _ => new_value(value).map(Item::Value),
    }
}

fn new_value(value: &Value) -> Result<toml_edit::Value, Problem> {
    Ok(match value {
        Value::Null => return Err(Problem::new("A list cannot hold an empty value")),
        Value::Bool(value) => (*value).into(),
        Value::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(integer), _) => integer.into(),
            (None, float) => float.unwrap_or_default().into(),
        },
        Value::String(text) => text.into(),
        Value::Array(items) => items.iter().map(new_value).collect::<Result<Array, _>>()?.into(),
        Value::Object(map) => {
            let items = map.iter().filter(|(_, item)| !item.is_null());
            let items = items.map(|(key, item)| Ok((key, new_value(item)?)));
            items.collect::<Result<InlineTable, Problem>>()?.into()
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
            values["sort"].as_object_mut().expect("sort table").remove("default");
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
        values["create"]["items"].as_array_mut().expect("items").swap(0, 1);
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
        edited["sort"].as_object_mut().expect("a table").remove("default");
        let merged = rebase(&base, &current, &edited).expect("no conflict");
        assert_eq!(merged["sort"], json!({ "pin_current_project": false }));
        current["ui"]["theme"] = json!("auto");
        let error = rebase(&base, &current, &edited).expect_err("a conflict");
        assert!(error.title.starts_with("ui.theme changed on disk"), "{error}");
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
        assert!(text.contains("# Second\n[[actions.items]]\nid = \"b\""), "{text}");
        assert!(text.contains("# First\n[[actions.items]]\nid = \"a\""), "{text}");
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
