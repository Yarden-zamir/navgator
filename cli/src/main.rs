/// `println!`, which fails and never panics when the reader left.
macro_rules! say {
    ($($text:tt)*) => { crate::say(format_args!($($text)*))? };
}
/// `eprintln!`. Nobody is left to hear that this one failed.
macro_rules! tell {
    ($($text:tt)*) => {{
        let _ = std::io::Write::write_fmt(
            &mut std::io::stderr(),
            format_args!("{}\n", format_args!($($text)*)),
        );
    }};
}

mod action;
mod config;
mod plugins;
mod remote;
mod session;

use navgator_core::{
    host::Host,
    item::ItemId,
    list::{Ask, Row, View},
    remote::Request,
};
use navgator_local::world::Mac;
use serde_json::{json, Value};
use session::Session;
use std::{
    fmt,
    io::{ErrorKind, Write},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// The program that reads the output ended, as `head` does. It is an error for
/// a script, and nobody has to read about it.
#[derive(Debug)]
struct NoReader;

impl fmt::Display for NoReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("nobody reads the output")
    }
}

impl std::error::Error for NoReader {}

fn say(text: fmt::Arguments) -> Result<()> {
    match writeln!(std::io::stdout(), "{text}") {
        Err(e) if e.kind() == ErrorKind::BrokenPipe => Err(NoReader.into()),
        done => Ok(done?),
    }
}

const HELP: &str = "Usage: navgator list [QUERY] [--json|--tsv]
         show ID | actions ID | run ID [PLUGIN:]ACTION [key=value ...] [--yes]
         actions - | run - CREATOR [key=value ...]
         open ID | pick [QUERY] | create [TEXT]
         tag ID [+TAG|-TAG ...] | note ID [TEXT] | hide ID [true|false]
         source add PLUGIN [key=value ...] | rule add QUERY EFFECT=VALUE ...
         action add ID label=LABEL run='[\"program\",\"{path}\"]'
         source|rule|action list | remove POSITION
         config get [KEY] | set KEY VALUE | path | check | schema | fresh
         plugin list | new ID | check DIR
         --fresh asks slow sources such as GitHub again. Without it you see
         what they brought last.";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    let count = args.len();
    // In a note it is only a word.
    let mut at = 0;
    let note = args.first().is_some_and(|first| first == "note");
    args.retain(|arg| {
        at += 1;
        arg != "--fresh" || note && at > 1
    });
    let fresh = args.len() < count;
    match command(&args, fresh) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if !e.is::<NoReader>() {
                tell!("navgator: {e}");
            }
            ExitCode::FAILURE
        }
    }
}

fn command(args: &[String], fresh: bool) -> Result<()> {
    let Some((cmd, args)) = args.split_first() else {
        say!("{HELP}");
        return Ok(());
    };
    let mac = Mac::new();
    match (cmd.as_str(), args) {
        ("--help" | "-h" | "help", _) => {
            say!("{HELP}");
            return Ok(());
        }
        ("config" | "source" | "rule" | "action", _) => return config::command(&mac, cmd, args),
        ("pick", _) => {
            return remote::send(
                &mac,
                Request::Pick {
                    query: args.join(" "),
                },
            )
        }
        ("create", _) => {
            // A folder that is gone is no reason to refuse.
            let near = std::env::current_dir().ok();
            return remote::send(
                &mac,
                Request::Make {
                    text: args.join(" "),
                    path: near.map(|near| near.to_string_lossy().into_owned()),
                },
            );
        }
        ("open", [id]) => {
            return remote::send(
                &mac,
                Request::Open {
                    id: ItemId::new(id),
                },
            )
        }
        ("plugin", [op]) if op == "list" => {
            let session = Session::start(mac, false)?;
            say!(
                "{}",
                serde_json::to_string(&session.host.plugins().collect::<Vec<_>>())?
            );
            return Ok(());
        }
        ("plugin", _) => return plugins::command(&mac, args),
        ("list", _) | ("show" | "actions" | "hide" | "tag" | "note" | "run", [_, ..]) => (),
        _ => return Err(HELP.into()),
    }
    let session = Session::start(mac, fresh)?;
    session.drain();
    let host = &session.host;
    let catalog = host.catalog();
    let mut failed = false;
    for source in &catalog.sources {
        if let Some(e) = &source.problem {
            failed = true;
            tell!("{}: {e}", source.source)
        }
    }
    if cmd == "list" {
        list(host, args)?;
        if failed {
            return Err("some sources failed, results may be stale".into());
        }
        return Ok(());
    }
    if args[0] == "-" {
        match (cmd.as_str(), &args[1..]) {
            ("actions", []) => {
                say!("{}", serde_json::to_string(&host.creators(None))?);
                return Ok(());
            }
            ("run", [name, rest @ ..]) => return action::run(&session, None, name, rest),
            _ => (),
        }
    }
    let entry = catalog
        .get(&ItemId::new(&args[0]))
        .ok_or_else(|| format!("no item with id {}", args[0]))?;
    let item = &entry.item;
    let id = &item.id;
    match (cmd.as_str(), &args[1..]) {
        ("show", []) => {
            let mut data = json!(item);
            data["note"] = json!(entry.note);
            data["hidden"] = json!(entry.hidden);
            data["sources"] = json!(entry.sources);
            say!("{data}")
        }
        ("actions", []) => {
            let actions = action::all(host, Some(item));
            say!("{}", serde_json::to_string(&actions)?)
        }
        ("run", [name, rest @ ..]) => action::run(&session, Some(item), name, rest)?,
        ("tag", []) => say!("{}", json!(item.tags)),
        ("tag", changes) => {
            let name = |change: &str| change.trim_start_matches(['+', '-', '#']).to_string();
            if changes.iter().any(|change| name(change).is_empty()) {
                return Err("empty tag".into());
            }
            host.mark(id, |mark| {
                // From what is saved now: another program can add tags too.
                let tags = mark.tags.get_or_insert_with(|| item.tags.clone());
                for change in changes {
                    let tag = name(change);
                    if change.starts_with('-') {
                        tags.retain(|have| *have != tag)
                    } else if !tags.contains(&tag) {
                        tags.push(tag)
                    }
                }
            })?;
        }
        ("note", []) => say!("{}", entry.note.as_deref().unwrap_or_default()),
        ("note", text) => {
            let text = text.join(" ");
            host.mark(id, |m| m.note = (!text.is_empty()).then_some(text))?
        }
        ("hide", [] | [_]) => {
            let hide = args.get(1).map_or(Ok(true), |s| s.parse::<bool>())?;
            host.mark(id, |m| m.hidden = Some(hide))?
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}

fn rows(host: &Host, text: String) -> Vec<Value> {
    let catalog = host.catalog();
    let ask = Ask {
        text,
        sort: host.config().list.sort,
        group: true,
        now: host.world().now(),
        open: catalog
            .entries
            .iter()
            .map(|e| (e.item.id.clone(), true))
            .collect(),
        ..Ask::default()
    };
    let query = navgator_core::query::Query::parse(&ask.text);
    View::of(&catalog, &ask)
        .rows
        .into_iter()
        .filter_map(|row| {
            let Row::Item(row) = row else { return None };
            let e = &catalog.entries[row.entry];
            (query.filters(&e.item, e.around(ask.now)) && (!e.hidden || !query.is_empty()))
                .then(|| json!(&e.item))
        })
        .collect()
}

fn list(host: &Host, args: &[String]) -> Result<()> {
    let mut format = "";
    let mut words = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--json" | "--tsv" if format.is_empty() => format = arg,
            flag if flag.starts_with("--") => {
                return Err(format!("unexpected option {flag}").into())
            }
            word => words.push(word),
        }
    }
    let rows = rows(host, words.join(" "));
    if format == "--json" {
        say!("{}", Value::Array(rows));
        return Ok(());
    }
    for row in rows {
        let fields = if format == "--tsv" {
            &["id", "kind", "name", "path"][..]
        } else {
            &["id", "name"][..]
        };
        let line = fields
            .iter()
            .map(|k| {
                row[k]
                    .as_str()
                    .unwrap_or("")
                    .replace(['\t', '\r', '\n'], " ")
            })
            .collect::<Vec<_>>()
            .join("\t");
        say!("{line}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn demo_projects_use_the_same_search() {
        let host = navgator_demo::host(|job| job());
        let items = super::rows(&host, "tide".into());
        assert!(items.iter().any(|i| i["id"] == "path:/code/acorn/tidepool"));
    }
}
