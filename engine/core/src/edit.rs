//! Edit a TOML config file in place while preserving comments, formatting and
//! key order. Pure string/JSON transforms so it works on native and wasm32.

// spec: docs/specs/settings.md

use crate::problem::Problem;
use serde_json::{json, Map, Value};
use std::fmt::Display;
use toml_edit::{
    Array, ArrayOfTables, Decor, Document, DocumentMut, InlineTable, Item, Table, TableLike,
};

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

fn find<'a>(document: &'a DocumentMut, path: &[&str]) -> Option<&'a Item> {
    path.iter().try_fold(document.as_item(), |table, key| table.get(*key))
}

/// The line of this value, table or entry, from 1. A number is a place in a
/// list. `None` when the text does not have it.
pub fn line_of(text: &str, path: &[String]) -> Option<usize> {
    let document = Document::parse(text).ok()?;
    let (mut item, mut at) = (document.as_item(), Some(0));
    for part in path {
        (item, at) = match part.parse::<usize>() {
            Ok(place) if !item.is_table_like() => {
                let one = item.get(place)?;
                (one, one.span().map(|span| span.start))
            }
            _ => {
                let (key, one) = item.as_table_like()?.get_key_value(part)?;
                (one, key.span().or(one.span()).map(|span| span.start))
            }
        };
    }
    Some(text.get(..at?)?.matches('\n').count() + 1)
}

/// It has a `[header]` of its own and is no value behind a `=`.
pub fn is_section(text: &str, path: &str) -> Result<bool, Problem> {
    let document = text.parse::<DocumentMut>().map_err(not_toml)?;
    let found = find(&document, &path.split('.').collect::<Vec<_>>());
    Ok(found.is_some_and(|item| item.is_table() || item.is_array_of_tables()))
}

/// The user wrote a comment at this value or table, which goes when it goes.
pub fn has_comment(text: &str, path: &[&str]) -> Result<bool, Problem> {
    let document = text.parse::<DocumentMut>().map_err(not_toml)?;
    let Some((leaf, parents)) = path.split_last() else {
        return Ok(false);
    };
    let parent = find(&document, parents);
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
    let [before, after, current] = [before, after, now].map(toml_to_json);
    apply_values(now, &merge(&after?, &current?, &before?, "")?)
}

/// Move the edit from `base` to `edited` onto `current`. Tables merge key by
/// key, and one that is not there is an empty one. Any other value that changed
/// on both sides is a conflict. `at` is the path of the value.
fn merge(base: &Value, current: &Value, edited: &Value, at: &str) -> Result<Value, Problem> {
    if base == edited {
        return Ok(current.clone());
    }
    if base == current || current == edited {
        return Ok(edited.clone());
    }
    let sides = [base, current, edited];
    if !sides.iter().all(|side| side.is_object() || side.is_null()) {
        return Err(Problem::new(format!("{at} changed on disk")).because(
            "It changed after you opened the settings, and you changed it too. Open the settings again to see the new value.",
        ));
    }
    let mut merged = Map::new();
    for key in [current, edited].into_iter().filter_map(Value::as_object).flat_map(Map::keys) {
        let at = if at.is_empty() { key.clone() } else { format!("{at}.{key}") };
        let [base, current, edited] = sides.map(|side| side.get(key).unwrap_or(&Value::Null));
        if !merged.contains_key(key) {
            let value = merge(base, current, edited, &at)?;
            merged.insert(key.clone(), value);
        }
    }
    merged.retain(|_, value| !value.is_null());
    if merged.is_empty() && (current.is_null() || edited.is_null()) {
        return Ok(Value::Null);
    }
    Ok(Value::Object(merged))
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
    if let (Some(array), Value::Array(old), Value::Array(new)) = (item.as_array_mut(), old, new) {
        return change_array(array, old, new);
    }
    let mut new = new_item(new, inline)?;
    // Keep a comment after the old value, for example `key = 1 # note`.
    if let (Some(old), Some(new)) = (item.as_value(), new.as_value_mut()) {
        *new.decor_mut() = old.decor().clone();
    }
    *item = new;
    Ok(())
}

/// Which old element each new one comes from, so that its comments go with it:
/// an equal one first, then one with the same `id`, then the one at the same
/// position.
fn pick(old: &[Value], new: &[Value]) -> Vec<Option<usize>> {
    let mut picks = vec![None; new.len()];
    // Sure matches first: a new element must not take the place, and with it the
    // comments, of one that comes later.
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
    picks
}

/// The space and the comments before and after a value.
fn around(decor: &Decor) -> [String; 2] {
    [decor.prefix(), decor.suffix()]
        .map(|text| text.and_then(|text| text.as_str()).unwrap_or_default().to_string())
}

/// What comes after a comment starts on a line of its own.
fn below(behind: &str, next: &str) -> String {
    let open = behind.rsplit('\n').next().is_some_and(|line| line.contains('#'));
    let line = if open && !next.starts_with('\n') { "\n" } else { "" };
    format!("{behind}{line}{next}")
}

/// Each element keeps the lines above it and the comment behind it, on whichever
/// side of the comma that stands.
fn change_array(array: &mut Array, old: &[Value], new: &[Value]) -> Result<(), Problem> {
    let mut parts = array.iter().map(|one| around(one.decor())).collect::<Vec<_>>();
    let mut end = array.trailing().as_str().unwrap_or_default().to_string();
    // Without a comma at the end, the last one has all that follows.
    if let Some([_, after]) = parts.last_mut() {
        let line = after.find('\n').unwrap_or(after.len());
        end.insert_str(0, &after.split_off(line));
    }
    // What follows a comma on its line belongs to the element before it.
    for at in 0..parts.len() {
        let next = parts.get_mut(at + 1).map_or(&mut end, |[above, _]| above);
        let line = next.find('\n').unwrap_or(next.len());
        if next[..line].contains('#') {
            let behind = next.drain(..line).collect::<String>();
            parts[at][1].push_str(&behind);
        }
    }
    // A new one stands as the last one does.
    let like = parts.last().map_or("", |[above, _]| above);
    let like = like.rfind('\n').map_or(" ", |at| &like[at..]).to_string();
    let mut changed = Array::new();
    let mut behind = String::new();
    for (to, (new, from)) in new.iter().zip(pick(old, new)).enumerate() {
        let known = from.and_then(|from| Some((array.get(from)?, &old[from], &parts[from])));
        let (mut value, [above, after]) = match known {
            Some((value, old, around)) => {
                let mut item = Item::Value(value.clone());
                change_item(&mut item, old, new, true)?;
                (
                    item.into_value().map_err(|_| not_toml("a list holds only values"))?,
                    around.clone(),
                )
            }
            None => (new_value(new)?, [like.clone(), String::new()]),
        };
        let above = match (to, above.contains('\n')) {
            (0, false) if behind.is_empty() => above.trim_start().to_string(),
            (_, false) if to > 0 && above.is_empty() => " ".to_string(),
            _ => above,
        };
        *value.decor_mut() = Decor::new(below(&behind, &above), "");
        behind = after;
        changed.push_formatted(value);
    }
    changed.set_trailing(below(&behind, &end));
    changed.set_trailing_comma(array.trailing_comma() && !new.is_empty());
    *array = changed;
    Ok(())
}

/// Reuse an old table for each new element, so its comments move with it.
fn change_tables(tables: &mut ArrayOfTables, old: &[Value], new: &[Value]) -> Result<(), Problem> {
    let picks = pick(old, new);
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
    use super::*;

    // spec: docs/specs/settings.md#22
    #[test]
    fn every_entry_has_a_line() {
        let text = "a = 1\nlist = [\n  { b = 1 },\n  { b = 2 },\n]\n\n[look]\nmode = \"dark\"\n\n\
                    [[rules]]\nwhen = \"x\"\n[[rules]]\nwhen = \"y\"\n[plugins.\"a.b\"]\nc = 1\n";
        for (path, line) in [
            ("a", Some(1)),
            ("list 1", Some(4)),
            ("look", Some(7)),
            ("look mode", Some(8)),
            ("rules 0", Some(10)),
            ("rules 1 when", Some(13)),
            ("plugins a.b", Some(14)),
            ("rules 2", None),
            ("look size", None),
        ] {
            let parts = path.split(' ').map(str::to_string).collect::<Vec<_>>();
            assert_eq!(line_of(text, &parts), line, "{path}");
        }
        assert_eq!(line_of("not = toml = x", &["not".to_string()]), None);
    }

    const CONFIG: &str = r#"# My navgator config
[look]
theme = "quiet" # calm

# How to sort
[list]
sort = "recent"

# First action
[[actions]]
id = "one"
label = "One"

[[actions.fields]]
name = "a"

# Second action
[[actions]]
id = "two"
label = "Two"

[[actions.fields]]
name = "b"

[keys]
"cmd+j" = "actions"
"#;

    /// Every edit holds exactly the new values.
    fn edit(change: impl FnOnce(&mut Value)) -> String {
        let mut values = toml_to_json(CONFIG).expect("valid config");
        change(&mut values);
        let text = apply_values(CONFIG, &values).expect("the edit applies");
        assert_eq!(toml_to_json(&text).expect("valid result"), values, "{text}");
        text
    }

    fn set(text: &str, path: &str, value: Value) -> String {
        set_path(text, path, &value).expect("the edit applies")
    }

    fn actions(values: &mut Value) -> &mut Vec<Value> {
        values["actions"].as_array_mut().expect("a list")
    }

    // spec: docs/specs/settings.md#3
    #[test]
    fn an_edit_keeps_the_rest_of_the_text() {
        assert_eq!(edit(|_| {}), CONFIG);
        let new = CONFIG.replace("\"quiet\"", "\"console\"");
        assert_eq!(set(CONFIG, "look.theme", json!("console")), new);
        let own = set(CONFIG, "plugins.tide.deep", json!(true));
        assert!(own.starts_with(CONFIG) && own.contains("[plugins.tide]"), "{own}");
        assert!(!own.contains("[plugins]\n"), "a table of tables needs no header");
    }

    // spec: docs/specs/settings.md#3
    #[test]
    fn comments_move_with_their_entry() {
        let places = |text: &str| {
            let parts =
                ["# First", "id = \"one\"", "name = \"a\"", "# Second", "id = \"two\"", "[keys]"];
            parts.map(|part| text.find(part))
        };
        let swapped = edit(|values| actions(values).swap(0, 1));
        let [first, one, field, second, two, keys] = places(&swapped);
        assert!([second, two, first, one, field, keys].is_sorted(), "{swapped}");
        let doubled = edit(|values| {
            let mut copy = actions(values)[0].clone();
            copy["id"] = json!("copy");
            actions(values).insert(1, copy);
        });
        assert!(doubled.contains("# Second action\n[[actions]]\nid = \"two\""), "{doubled}");
        assert!(places(&doubled).is_sorted(), "{doubled}");
        let less = edit(|values| drop(actions(values).remove(0)));
        assert!(!less.contains("# First") && less.contains("# Second"), "{less}");
    }

    // spec: docs/specs/settings.md#3
    #[test]
    fn comments_in_a_list_stay_with_their_value() {
        let list = "off = [\n  # loud\n  \"horn\", # at night\n  \"buoy\" # far\n]\n";
        let horn = "  # loud\n  \"horn\"";
        for (now, text) in [
            (
                json!(["horn", "buoy", "tide"]),
                format!("[\n{horn}, # at night\n  \"buoy\", # far\n  \"tide\"\n]"),
            ),
            (json!(["buoy", "horn"]), format!("[\n  \"buoy\", # far\n{horn} # at night\n]")),
            (json!(["horn"]), format!("[\n{horn} # at night\n]")),
            (json!(["buoy"]), "[\n  \"buoy\" # far\n]".to_string()),
        ] {
            assert_eq!(set(list, "off", now), format!("off = {text}\n"));
        }
        for (text, now, then) in [
            ("[\"a\", \"b\"]", json!(["b", "c"]), "[\"b\", \"c\"]"),
            ("[]", json!(["a", "b"]), "[\"a\", \"b\"]"),
            ("[\n  1,\n  2, # two\n]", json!([1, 2, 3]), "[\n  1,\n  2, # two\n  3,\n]"),
            ("[\n  1, # one\n]", json!([]), "[\n]"),
        ] {
            assert_eq!(set(&format!("x = {text}"), "x", now), format!("x = {then}\n"));
        }
        let rows = "rules = [\n  { when = \"a\", hide = true }, # why\n]\n";
        let more = json!([{ "when": "a", "hide": false }, { "when": "b" }]);
        let then = "[\n  { when = \"a\", hide = false }, # why\n  { when = \"b\" },\n]";
        assert_eq!(set(rows, "rules", more), format!("rules = {then}\n"));
    }

    #[test]
    fn a_list_can_get_empty_and_full_again() {
        let empty = set(CONFIG, "actions", json!([]));
        // A missing list would mean the default one.
        assert_eq!(toml_to_json(&empty).expect("valid")["actions"], json!([]));
        let full = set(&empty, "actions", json!([{ "id": "b" }]));
        assert!(full.starts_with("# My navgator") && full.contains("[[actions]]"), "{full}");
    }

    #[test]
    fn an_empty_section_goes_unless_it_has_a_comment() {
        let gone = |text: &str| set(text, "look.mode", Value::Null);
        assert_eq!(gone("[look]\nmode = \"dark\"\n"), "");
        assert!(gone("# Mine\n[look]\nmode = \"dark\"\n").contains("# Mine"));
        assert!(gone("[look]\nmode = \"dark\"\nsize = 12\n").contains("[look]"));
        let text = "[look]\n# At night\nmode = \"dark\"\nsize = 12 # small\ntheme = \"x\"\n";
        for (path, has) in [("mode", true), ("size", true), ("theme", false)] {
            assert_eq!(has_comment(text, &["look", path]).expect("valid"), has);
        }
    }

    // spec: docs/specs/settings.md#3
    #[test]
    fn an_edit_keeps_what_another_program_wrote_meanwhile() {
        let base = json!({ "list": { "sort": "name" }, "look": { "mode": "dark" } });
        let edited = json!({ "list": {}, "look": { "mode": "light" } });
        let mut now = json!({ "list": { "sort": "name", "group": true }, "look": { "mode": "dark" }, "app": {} });
        let merged = json!({ "list": { "group": true }, "look": { "mode": "light" }, "app": {} });
        assert_eq!(merge(&base, &now, &edited, "").expect("no conflict"), merged);
        now["look"]["mode"] = json!("auto");
        let error = merge(&base, &now, &edited, "").expect_err("a conflict");
        assert!(error.title.starts_with("look.mode changed on disk"), "{error}");
    }

    // spec: docs/specs/settings.md#5
    #[test]
    fn undo_leaves_the_work_of_others_alone() {
        let values = |text: &str| toml_to_json(text).expect("valid");
        for before in [CONFIG, ""] {
            let after = set(before, "look.density", json!("compact"));
            assert_eq!(undo(before, &after, &after).expect("undo"), before);
            // Also what they put into a section that is new.
            let now = set(&after, "look.mode", json!("dark"));
            let back = undo(before, &after, &now).expect("undo");
            assert_eq!(values(&back), values(&set(before, "look.mode", json!("dark"))));
            let again = undo(&after, before, &back).expect("redo");
            assert_eq!(values(&again), values(&now));
            let clash = set(&after, "look.density", json!("roomy"));
            assert!(undo(before, &after, &clash).is_err(), "it changed again");
        }
        let after = set("", "look.density", json!("compact"));
        let back = undo("", &after, &format!("{after}\n# Later\n[app]\nhotkey = \"off\"\n"));
        let back = back.expect("undo");
        assert!(!back.contains("[look]") && back.contains("# Later\n[app]"), "{back}");
    }
}
