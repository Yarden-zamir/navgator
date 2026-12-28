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
         what they brought last. In the text of pick, create and note it is
         only a word. After -- nothing is an option.";

/// Take the options in `known` out of `args`, up to a `--`. The rest are words,
/// whatever they look like.
fn options<'a>(args: &'a [String], known: &[&str]) -> (Vec<&'a str>, Vec<String>) {
    let end = args.iter().position(|arg| arg == "--");
    let (before, after) = match end {
        Some(at) => (&args[..at], &args[at + 1..]),
        None => (args, &[][..]),
    };
    let (found, words) = before
        .iter()
        .partition::<Vec<_>, _>(|arg| known.contains(&arg.as_str()));
    let words = words.into_iter().chain(after).cloned().collect();
    (found.into_iter().map(String::as_str).collect(), words)
}

/// Words that a person wrote. Only a `--` before them is none of them.
fn text(args: &[String]) -> String {
    match args {
        [first, rest @ ..] if first == "--" => rest,
        all => all,
    }
    .join(" ")
}

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let fresh = args.iter().take_while(|arg| *arg == "--fresh").count();
    match command(&args[fresh..], fresh > 0) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if !e.is::<NoReader>() {
                tell!("navgator: {e}");
            }
            ExitCode::FAILURE
        }
    }
}

fn command(args: &[String], mut fresh: bool) -> Result<()> {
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
        ("pick", _) => return remote::send(&mac, Request::Pick { query: text(args) }),
        ("create", _) => {
            // A folder that is gone is no reason to refuse.
            let near = std::env::current_dir().ok();
            return remote::send(
                &mac,
                Request::Make {
                    text: text(args),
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
    let (found, args) = match cmd.as_str() {
        // The text of a note starts after the ID.
        "note" => {
            let id = args.iter().take_while(|arg| *arg == "--fresh").count();
            (vec!["--fresh"; id.min(1)], args[id..].to_vec())
        }
        "list" => {
            let known = ["--fresh", "--json", "--tsv"];
            let mut before = args.iter().take_while(|arg| *arg != "--");
            let odd = |arg: &&String| arg.starts_with("--") && !known.contains(&arg.as_str());
            if let Some(flag) = before.find(odd) {
                return Err(format!("unexpected option {flag}").into());
            }
            options(args, &known)
        }
        "run" => options(args, &["--fresh", "--yes"]),
        _ => options(args, &["--fresh"]),
    };
    fresh |= found.contains(&"--fresh");
    let yes = found.contains(&"--yes");
    if cmd != "list" && args.is_empty() {
        return Err(HELP.into());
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
        list(host, &found, &args)?;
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
            ("run", [name, rest @ ..]) => return action::run(&session, None, name, rest, yes),
            _ => (),
        }
    }
    let entry = catalog
        .get(&ItemId::new(&args[0]))
        .ok_or_else(|| format!("no item with id {}", args[0]))?;
    let item = &entry.item;
    let id = &item.id;
    // Such as the scripts in its files.
    host.learn(item);
    session.drain();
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
        ("run", [name, rest @ ..]) => action::run(&session, Some(item), name, rest, yes)?,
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
        ("note", words) => {
            let text = text(words);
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

fn list(host: &Host, found: &[&str], words: &[String]) -> Result<()> {
    let mut formats = found.iter().filter(|flag| **flag != "--fresh");
    let format = formats.next().copied().unwrap_or_default();
    if let Some(flag) = formats.next() {
        return Err(format!("unexpected option {flag}").into());
    }
    let rows = rows(host, words.join(" "));
    if format == "--json" {
        say!("{}", Value::Array(rows));
        return Ok(());
    }
    // What a command or a script goes on with, and what only tells about it.
    let fields = if format == "--tsv" {
        &[
            ("id", true),
            ("kind", false),
            ("name", false),
            ("path", true),
        ][..]
    } else {
        &[("id", true), ("name", false)][..]
    };
    let breaks = ['\t', '\r', '\n'];
    let mut lines = Vec::new();
    for row in rows {
        let mut line = Vec::new();
        for (key, exact) in fields {
            let text = row[key].as_str().unwrap_or_default();
            if *exact && text.contains(breaks) {
                // With a space instead, it would name something else.
                return Err(format!(
                    "the {key} {text:?} has a tab or a line break, which this list cannot show. Use --json."
                )
                .into());
            }
            line.push(text.replace(breaks, " "));
        }
        lines.push(line.join("\t"));
    }
    for line in lines {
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
