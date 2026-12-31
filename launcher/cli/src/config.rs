use crate::{Result, Said};
use navgator_core::{
    config::{Config, FILE},
    host::start_over,
    problem::Problem,
    world::{Place, World},
};
use navgator_mac::world::Mac;
use navgator_product::PRODUCT;
use serde_json::Value as Json;
use toml_edit::{Array, ArrayOfTables, DocumentMut, Item, Table, TableLike, Value};

fn value(s: &str) -> Value {
    s.parse::<Value>().unwrap_or_else(|_| Value::from(s))
}

fn set(doc: &mut DocumentMut, key: &str, mut v: Value) -> Result<()> {
    if key.split('.').any(str::is_empty) {
        return Err("empty key".into());
    }
    let mut table: &mut dyn TableLike = doc.as_table_mut();
    let (parents, last) = key.rsplit_once('.').map_or(("", key), |(parents, last)| (parents, last));
    for part in parents.split('.').filter(|part| !part.is_empty()) {
        let entry = table.entry(part).or_insert(Item::Table(Table::new()));
        table = entry.as_table_like_mut().ok_or("expected a table in key path")?;
    }
    if let Some(old) = table.get(last) {
        let old = old.as_value().ok_or("cannot replace a whole table")?;
        *v.decor_mut() = old.decor().clone();
    }
    table.insert(last, Item::Value(v));
    Ok(())
}

fn edit(doc: &mut DocumentMut, key: &str, op: &str, args: &[String]) -> Result<()> {
    if !doc.contains_key(key) {
        let mut defaults = PRODUCT.defaults.parse::<DocumentMut>()?;
        doc[key] =
            defaults.remove(key).unwrap_or_else(|| Item::ArrayOfTables(ArrayOfTables::new()));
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
            match section.as_array_of_tables_mut() {
                Some(rows) => rows.push(row),
                None => {
                    let rows = section.as_array_mut().ok_or("expected an array")?;
                    rows.push(row.into_inline_table())
                }
            }
        }
        ("remove", [index]) => {
            let i = index.parse::<usize>()?.checked_sub(1).ok_or("positions start at 1")?;
            let array = section.as_array().map(Array::len);
            let count = section.as_array_of_tables().map(ArrayOfTables::len).or(array);
            if i >= count.ok_or("expected an array")? {
                return Err("position out of range".into());
            }
            match section.as_array_of_tables_mut() {
                Some(rows) if rows.len() == 1 => *section = toml_edit::value(Array::new()),
                Some(rows) => drop(rows.remove(i)),
                None => drop(section.as_array_mut().map(|rows| rows.remove(i))),
            }
        }
        _ => return Err("use list, add NAME [key=value ...], or remove POSITION (from 1)".into()),
    }
    Ok(())
}

pub fn command(mac: &Mac, cmd: &str, args: &[String]) -> Said {
    let (op, args) = args.split_first().ok_or("missing subcommand")?;
    // These work also when the old config cannot be read.
    match (cmd, op.as_str(), args) {
        ("config", "path", []) => return Ok(mac.path(Place::Config, FILE)),
        ("config", "fresh", []) => {
            return Ok(start_over(mac)?.map(|name| format!("The old config is in {name}")))
        }
        ("config", "schema", []) => return Ok(Some(Config::json_schema().to_string())),
        _ => (),
    }
    navgator_mac::first_config(mac)?;
    let config = Config::parse(&mac.read(Place::Config, FILE)?.unwrap_or_default(), &PRODUCT)?;
    let data = serde_json::to_value(config)?;
    let key = format!("{cmd}s");
    match (cmd, op.as_str(), args) {
        ("config", "check", []) => return Ok(Some("OK".into())),
        ("config", "get", []) => return Ok(Some(data.to_string())),
        ("config", "get", [path]) => return Ok(Some(at(&data, path)?.to_string())),
        ("config", "set", [_, _]) => (),
        ("config", ..) => return Err("use config path|check|schema|get [KEY]|set KEY VALUE".into()),
        (_, "list", []) => return Ok(Some(data[&key].to_string())),
        _ => (),
    }
    // From what is saved now: another program can change the config too.
    mac.change(Place::Config, FILE, &mut |text| {
        let text = text.unwrap_or_default();
        Config::parse(&text, &PRODUCT)?;
        changed(&text, cmd, &key, op, args).map_err(|e| Problem::new(e.to_string()))
    })?;
    Ok(None)
}

/// The value at a path such as `sources.0.path`.
fn at<'a>(data: &'a Json, path: &str) -> Result<&'a Json> {
    let mut node = data;
    for part in path.split('.') {
        let next = match node {
            Json::Array(rows) => rows.get(part.parse::<usize>()?),
            _ => node.get(part),
        };
        node = next.ok_or_else(|| format!("no config key {path}"))?;
    }
    Ok(node)
}

fn changed(text: &str, cmd: &str, key: &str, op: &str, args: &[String]) -> Result<String> {
    let mut doc = text.parse::<DocumentMut>()?;
    match (cmd, args) {
        ("config", [path, v]) => set(&mut doc, path, value(v))?,
        _ => edit(&mut doc, key, op, args)?,
    }
    let text = doc.to_string();
    Config::parse(&text, &PRODUCT)?;
    Ok(text)
}
