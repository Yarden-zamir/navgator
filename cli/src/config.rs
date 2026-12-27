use crate::Result;
use navgator_core::{
    config::{Config, FILE},
    host::put_aside,
    problem::Problem,
    world::{Place, World},
};
use navgator_local::world::Mac;
use serde_json::Value as Json;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike, Value};

fn value(s: &str) -> Value {
    s.parse::<Value>().unwrap_or_else(|_| Value::from(s))
}

fn set(doc: &mut DocumentMut, key: &str, v: Value) -> Result<()> {
    let mut path = key.split('.').peekable();
    let mut table: &mut dyn TableLike = doc.as_table_mut();
    while let Some(part) = path.next() {
        if part.is_empty() {
            return Err("empty key".into());
        }
        if path.peek().is_none() {
            let mut v = v;
            if let Some(old) = table.get(part) {
                let old = old.as_value().ok_or("cannot replace a whole table")?;
                *v.decor_mut() = old.decor().clone();
            }
            table.insert(part, Item::Value(v));
            break;
        }
        table = table
            .entry(part)
            .or_insert(Item::Table(Table::new()))
            .as_table_like_mut()
            .ok_or("expected a table in key path")?;
    }
    Ok(())
}

fn edit(doc: &mut DocumentMut, key: &str, op: &str, args: &[String]) -> Result<()> {
    if !doc.contains_key(key) {
        let mut defaults = include_str!("../../core/src/default.toml").parse::<DocumentMut>()?;
        doc[key] = defaults
            .remove(key)
            .unwrap_or_else(|| Item::ArrayOfTables(ArrayOfTables::new()));
    }
    let section = &mut doc[key];
    match (op, args) {
        ("add", [first, rest @ ..]) => {
            let mut row = Table::new();
            let name = match key {
                "sources" => "plugin",
                "rules" => "when",
                _ => "id",
            };
            row.insert(name, toml_edit::value(first.as_str()));
            for arg in rest {
                let (k, v) = arg.split_once('=').ok_or("expected key=value")?;
                if k.is_empty() || row.contains_key(k) {
                    return Err(format!("invalid or duplicate key {k}").into());
                }
                row.insert(k, Item::Value(value(v)));
            }
            if key == "rules" && rest.is_empty() {
                return Err("specify a rule effect such as hide=true".into());
            }
            if let Some(rows) = section.as_array_of_tables_mut() {
                rows.push(row)
            } else {
                section
                    .as_array_mut()
                    .ok_or("expected an array")?
                    .push(row.into_inline_table())
            }
        }
        ("remove", [index]) => {
            let i = index
                .parse::<usize>()?
                .checked_sub(1)
                .ok_or("positions start at 1")?;
            if let Some(rows) = section.as_array_of_tables_mut() {
                if i >= rows.len() {
                    return Err("position out of range".into());
                }
                rows.remove(i);
                if rows.is_empty() {
                    *section = toml_edit::value(toml_edit::Array::new())
                }
            } else {
                let rows = section.as_array_mut().ok_or("expected an array")?;
                if i >= rows.len() {
                    return Err("position out of range".into());
                }
                rows.remove(i);
            }
        }
        _ => return Err("use list, add NAME [key=value ...], or remove POSITION (from 1)".into()),
    }
    Ok(())
}

pub fn command(mac: &Mac, cmd: &str, args: &[String]) -> Result<()> {
    let (op, args) = args.split_first().ok_or("missing subcommand")?;
    match (cmd, op.as_str(), args) {
        ("config", "path", []) => {
            say!("{}", mac.folder(Place::Config).join(FILE).display());
            return Ok(());
        }
        // Works also when the old one cannot be read.
        ("config", "fresh", []) => {
            let new = mac.first_config()?;
            let mut old = None;
            if mac.read(Place::Config, FILE).is_err() {
                // Nobody can be in the middle of an edit of it.
                old = put_aside(mac)?;
                mac.write(Place::Config, FILE, &new)?;
            } else {
                mac.change(Place::Config, FILE, &mut |_| {
                    old = put_aside(mac)?;
                    Ok(new.clone())
                })?;
            }
            if let Some(name) = old {
                say!("The old config is in {name}");
            }
            return Ok(());
        }
        ("config", "schema", []) => {
            say!("{}", Config::json_schema());
            return Ok(());
        }
        _ => (),
    }
    navgator_local::first::config(mac)?;
    let text = mac.read(Place::Config, FILE)?.unwrap_or_default();
    let config = Config::parse(&text)?;
    let key = format!("{cmd}s");
    match (cmd, op.as_str(), args) {
        ("config", "check", []) => {
            say!("OK");
            return Ok(());
        }
        ("config", "get", [] | [_]) => {
            let data = serde_json::to_value(config)?;
            let mut node = &data;
            if let Some(path) = args.first() {
                for part in path.split('.') {
                    node = match node {
                        Json::Array(a) => a.get(part.parse::<usize>()?),
                        _ => node.get(part),
                    }
                    .ok_or_else(|| format!("no config key {path}"))?;
                }
            }
            say!("{node}");
            return Ok(());
        }
        ("config", "set", [_, _]) => (),
        ("config", _, _) => {
            return Err("use config path|check|schema|get [KEY]|set KEY VALUE".into())
        }
        (_, "list", []) => {
            say!("{}", serde_json::to_value(config)?[&key]);
            return Ok(());
        }
        _ => (),
    }
    // From what is saved now: another program can change the config too.
    mac.change(Place::Config, FILE, &mut |text| {
        let text = text.unwrap_or_default();
        Config::parse(&text)?;
        changed(&text, cmd, &key, op, args).map_err(|e| Problem::new(e.to_string()))
    })?;
    Ok(())
}

fn changed(text: &str, cmd: &str, key: &str, op: &str, args: &[String]) -> Result<String> {
    let mut doc = text.parse::<DocumentMut>()?;
    match (cmd, args) {
        ("config", [path, v]) => set(&mut doc, path, value(v))?,
        _ => edit(&mut doc, key, op, args)?,
    }
    let text = doc.to_string();
    Config::parse(&text)?;
    Ok(text)
}
