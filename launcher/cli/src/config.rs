use crate::{shown, Result, Said};
use navgator_core::{
    config::{
        change::{self, with_value, Now},
        Config, FILE,
    },
    edit::{is_section, toml_to_json},
    host::start_over,
    problem::Problem,
    theme::Themes,
    world::{Place, World},
};
use navgator_mac::world::Mac;
use navgator_product::PRODUCT;
use serde_json::{json, Map, Value};
use std::sync::Arc;

/// What TOML makes of a word, or the word itself.
fn value(word: &str) -> Value {
    let list = toml_to_json(&format!("list = [{word}]")).ok();
    let list = list.and_then(|mut all| all["list"].as_array_mut().map(std::mem::take));
    match list.as_deref() {
        // JSON has no word for a date.
        Some([one]) if one.get("$__toml_private_datetime").is_none() && !one.is_null() => {
            one.clone()
        }
        _ => json!(word),
    }
}

fn set(text: &str, key: &str, word: &str) -> Result<String> {
    if key.split('.').any(str::is_empty) {
        return Err("empty key".into());
    }
    let values = toml_to_json(text)?;
    let mut table = Some(&values);
    for part in key.split('.') {
        if table.is_some_and(|table| !table.is_object()) {
            return Err("expected a table in key path".into());
        }
        table = table.and_then(|table| table.get(part));
    }
    if is_section(text, key)? {
        return Err("cannot replace a whole table".into());
    }
    Ok(with_value(text, key, &value(word), &PRODUCT)?)
}

fn edit(now: &mut Now, key: &str, op: &str, args: &[String]) -> Result<()> {
    let rows = now.list(key)?;
    match (op, args) {
        ("add", [first, rest @ ..]) => {
            let name = match key {
                "sources" => "plugin",
                "rules" => "when",
                _ => "id",
            };
            let mut row = Map::from_iter([(name.to_string(), json!(first))]);
            for arg in rest {
                let (k, v) = arg.split_once('=').ok_or("expected key=value")?;
                if k.is_empty() || row.contains_key(k) {
                    return Err(format!("invalid or duplicate key {k}").into());
                }
                row.insert(k.to_string(), value(v));
            }
            if key == "rules" && rest.is_empty() {
                return Err("specify a rule effect such as hide=true".into());
            }
            rows.push(row.into());
        }
        ("remove", [index]) => {
            let i = index.parse::<usize>()?.checked_sub(1).ok_or("positions start at 1")?;
            if i >= rows.len() {
                return Err("position out of range".into());
            }
            rows.remove(i);
        }
        _ => return Err("use list, add NAME [key=value ...], or remove POSITION (from 1)".into()),
    }
    Ok(())
}

/// It loads, so what is wrong is only a warning.
fn check(config: &Config) {
    let mac = Arc::new(navgator_plugins::mac());
    let mut plugins = navgator_plugins::plugins(&mac);
    plugins.extend(navgator_mac::external::find(&mac, &plugins));
    let ids = plugins.iter().map(|plugin| plugin.info().id).collect::<Vec<_>>();
    for doubt in config.doubts(&ids, &Themes::read(&*mac)) {
        tell!("warning: {doubt}");
    }
}

pub fn command(mac: &Mac, cmd: &str, args: &[String]) -> Said {
    let (op, args) = args.split_first().ok_or("missing subcommand")?;
    // These work also when the old config cannot be read.
    match (cmd, op.as_str(), args) {
        ("config", "path", []) => return Ok(mac.path(Place::Config, FILE).map(shown::exact)),
        ("config", "fresh", []) => {
            return Ok(
                start_over(mac)?.map(|name| shown::lines(&format!("The old config is in {name}")))
            )
        }
        ("config", "schema", []) => return shown::json(&Config::json_schema()),
        _ => (),
    }
    navgator_mac::first_config(mac)?;
    let config = Config::parse(&mac.read(Place::Config, FILE)?.unwrap_or_default(), &PRODUCT)?;
    if let ("config", "check", []) = (cmd, op.as_str(), args) {
        check(&config);
        return Ok(Some(shown::exact("OK")));
    }
    let data = serde_json::to_value(config)?;
    let key = format!("{cmd}s");
    match (cmd, op.as_str(), args) {
        ("config", "get", []) => return shown::json(&data),
        ("config", "get", [path]) => return shown::json(at(&data, path)?),
        ("config", "set", [_, _]) => (),
        ("config", ..) => return Err("use config path|check|schema|get [KEY]|set KEY VALUE".into()),
        (_, "list", []) => return shown::json(&data[&key]),
        _ => (),
    }
    // From what is saved now: another program can change the config too.
    let said = |error: Box<dyn std::error::Error>| Problem::new(error.to_string());
    match (cmd, args) {
        ("config", [path, word]) => {
            change::rewrite(mac, |text| set(text, path, word).map_err(said))?;
        }
        _ => drop(change::edit(mac, |now| edit(now, &key, op, args).map_err(said))?),
    }
    Ok(None)
}

/// The value at a path such as `sources.0.path`.
fn at<'a>(data: &'a Value, path: &str) -> Result<&'a Value> {
    let mut node = data;
    for part in path.split('.') {
        let next = match node {
            Value::Array(rows) => rows.get(part.parse::<usize>()?),
            _ => node.get(part),
        };
        node = next.ok_or_else(|| format!("no config key {path}"))?;
    }
    Ok(node)
}
