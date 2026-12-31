// spec: docs/specs/command-line.md
/// `eprintln!` for a person. Nobody is left to hear that this one failed.
macro_rules! tell {
    ($($text:tt)*) => {{
        let text = $crate::shown::lines(&format!($($text)*));
        let _ = std::io::Write::write_fmt(&mut std::io::stderr(), format_args!("{text}\n"));
    }};
}

mod action;
mod config;
mod plugins;
mod remote;
mod session;
mod shown;

use navgator_core::{
    host::Host,
    item::ItemId,
    list::{Ask, Row, View},
    remote::Request,
};
use navgator_mac::world::Mac;
use serde_json::{json, Value};
use session::Session;
use std::{
    io::{ErrorKind, Write},
    process::ExitCode,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// What a command prints at its end, letter by letter: what comes from others and
/// is for a person went through [`shown`].
type Said = Result<Option<String>>;

/// The program that reads the output ended, as `head` does. It is an error for
/// a script, and nobody has to read about it.
#[derive(Debug)]
struct NoReader;

impl std::fmt::Display for NoReader {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("nobody reads the output")
    }
}

impl std::error::Error for NoReader {}

/// `println!`, which fails and never panics when the reader left.
fn say(text: &str) -> Result<()> {
    writeln!(std::io::stdout(), "{text}").map_err(|error| match error.kind() {
        ErrorKind::BrokenPipe => NoReader.into(),
        _ => error.into(),
    })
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
    let (found, words) = before.iter().partition::<Vec<_>, _>(|arg| known.contains(&arg.as_str()));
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
    if let Some(done) = navgator_plugins::picture_text::helper() {
        return done;
    }
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let fresh = args.iter().take_while(|arg| *arg == "--fresh").count();
    let said = command(&args[fresh..], fresh > 0);
    match said.and_then(|text| text.map_or(Ok(()), |text| say(&text))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if !e.is::<NoReader>() {
                tell!("navgator: {e}");
            }
            ExitCode::FAILURE
        }
    }
}

fn command(args: &[String], fresh: bool) -> Said {
    let Some((cmd, args)) = args.split_first() else {
        return Ok(Some(HELP.into()));
    };
    let mac = navgator_plugins::mac();
    match (cmd.as_str(), args) {
        ("--help" | "-h" | "help", _) => Ok(Some(HELP.into())),
        ("config" | "source" | "rule" | "action", _) => config::command(&mac, cmd, args),
        ("pick", _) => remote::send(&mac, Request::Pick { query: text(args) }),
        ("create", _) => {
            // A folder that is gone is no reason to refuse.
            let near = std::env::current_dir().ok();
            let path = near.map(|near| near.to_string_lossy().into_owned());
            remote::send(&mac, Request::Make { text: text(args), path })
        }
        ("open", [id]) => remote::send(&mac, Request::Open { id: ItemId::new(id) }),
        ("plugin", [op]) if op == "list" => {
            let session = Session::start(mac, false)?;
            let plugins = session.host.plugins().collect::<Vec<_>>();
            Ok(Some(shown::json(&serde_json::to_string(&plugins)?)))
        }
        ("plugin", _) => plugins::command(&mac, args),
        ("list", _) => list(mac, args, fresh),
        ("show" | "actions" | "hide" | "tag" | "note" | "run", [_, ..]) => {
            of_item(mac, cmd, args, fresh)
        }
        _ => Err(HELP.into()),
    }
}

/// Everything that the sources bring, and whether one of them failed.
fn look(mac: Mac, fresh: bool) -> Result<(Session, bool)> {
    let session = Session::start(mac, fresh)?;
    session.drain();
    let catalog = session.host.catalog();
    let failed =
        catalog.sources.iter().filter_map(|one| Some((&one.source, one.problem.as_ref()?)));
    let failed = failed.inspect(|(source, problem)| tell!("{source}: {problem}")).count() > 0;
    Ok((session, failed))
}

/// The commands that begin with the ID of an item.
fn of_item(mac: Mac, cmd: &str, args: &[String], fresh: bool) -> Said {
    // The text of a note starts after the ID.
    let end = args.iter().take_while(|arg| *arg == "--fresh").count();
    let (found, args) = match cmd {
        "note" => (vec!["--fresh"; end.min(1)], args[end..].to_vec()),
        "run" => options(args, &["--fresh", "--yes"]),
        _ => options(args, &["--fresh"]),
    };
    let yes = found.contains(&"--yes");
    let (name, args) = args.split_first().ok_or(HELP)?;
    let (session, _) = look(mac, fresh || found.contains(&"--fresh"))?;
    let host = &session.host;
    match (name.as_str(), cmd, args) {
        ("-", "actions", []) => {
            return Ok(Some(shown::json(&serde_json::to_string(&host.creators(None))?)))
        }
        ("-", "run", [action, rest @ ..]) => return action::run(&session, None, action, rest, yes),
        _ => (),
    }
    let catalog = host.catalog();
    let entry = catalog.get(&ItemId::new(name)).ok_or_else(|| format!("no item with id {name}"))?;
    let item = &entry.item;
    // Such as the scripts in its files.
    host.learn(item);
    session.drain();
    Ok(match (cmd, args) {
        ("show", []) => {
            let mut data = json!(item);
            data["note"] = json!(entry.note);
            data["hidden"] = json!(entry.hidden.is_some());
            Some(shown::json(&data.to_string()))
        }
        ("actions", []) => {
            Some(shown::json(&serde_json::to_string(&action::all(host, Some(item)))?))
        }
        ("run", [action, rest @ ..]) => action::run(&session, Some(item), action, rest, yes)?,
        ("tag", []) => Some(shown::json(&json!(item.tags).to_string())),
        ("tag", changes) => {
            let name = |change: &str| change.trim_start_matches(['+', '-', '#']).to_string();
            if changes.iter().any(|change| name(change).is_empty()) {
                return Err("empty tag".into());
            }
            host.mark(&item.id, |mark| {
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
            None
        }
        ("note", []) => Some(entry.note.clone().unwrap_or_default()),
        ("note", words) => {
            let text = Some(text(words)).filter(|text| !text.is_empty());
            host.mark(&item.id, |mark| mark.note = text)?;
            None
        }
        ("hide", [] | [_]) => {
            let hide = args.first().map_or(Ok(true), |word| word.parse())?;
            host.mark(&item.id, |mark| mark.hidden = Some(hide))?;
            None
        }
        _ => return Err(HELP.into()),
    })
}

fn rows(host: &Host, text: String) -> Vec<Value> {
    let catalog = host.catalog();
    let ask = Ask {
        text,
        sort: host.config().list.sort,
        group: true,
        split: true,
        views: host.config().searches(),
        now: host.world().now(),
        open: catalog.entries.iter().map(|e| (e.item.id.clone(), true)).collect(),
        ..Ask::default()
    };
    let searching = !ask.text.trim().is_empty();
    let rows = View::of(&catalog, &ask).rows.into_iter();
    let entries = rows.filter_map(|row| match row {
        Row::Item(row) => Some(&catalog.entries[row.entry]),
        _ => None,
    });
    entries
        .filter(|e| ask.filters(&e.item) && (e.hidden.is_none() || searching))
        .map(|e| json!(&e.item))
        .collect()
}

fn list(mac: Mac, args: &[String], fresh: bool) -> Said {
    let known = ["--fresh", "--json", "--tsv"];
    let mut before = args.iter().map(String::as_str).take_while(|arg| *arg != "--");
    let mut odd = before.find(|arg| arg.starts_with("--") && !known.contains(arg));
    let (found, words) = options(args, &known);
    let formats = found.iter().filter(|flag| **flag != "--fresh").collect::<Vec<_>>();
    odd = odd.or(formats.get(1).map(|flag| **flag));
    if let Some(flag) = odd {
        return Err(format!("unexpected option {flag}").into());
    }
    let (session, failed) = look(mac, fresh || found.contains(&"--fresh"))?;
    let rows = rows(&session.host, words.join(" "));
    // What a command or a script goes on with has to be exact.
    let text = match formats[..] {
        [&"--json"] => shown::json(&Value::Array(rows).to_string()),
        [_] => table(&rows, &["id", "path"], &["id", "kind", "name", "path"])?,
        _ => table(&rows, &["id"], &["id", "name"])?,
    };
    let text = Some(text).filter(|text| !text.is_empty());
    if failed {
        text.map_or(Ok(()), |text| say(&text))?;
        return Err("some sources failed, results may be stale".into());
    }
    Ok(text)
}

/// One line for each row, with these keys of it.
fn table(rows: &[Value], exact: &[&str], keys: &[&str]) -> Result<String> {
    let mut lines = Vec::new();
    for row in rows {
        let text = |key: &str| row[key].as_str().unwrap_or_default();
        // With a space instead, it would name something else.
        if let Some(key) = exact.iter().find(|key| text(key).contains(char::is_control)) {
            return Err(format!(
                "the {key} {:?} has a tab, a line break or another control character, which this list cannot show. Use --json.",
                text(key)
            )
            .into());
        }
        let cells = keys.iter().map(|key| shown::line(text(key)));
        lines.push(cells.collect::<Vec<_>>().join("\t"));
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    // spec: docs/specs/command-line.md#1
    #[test]
    fn demo_projects_use_the_same_search() {
        let host = navgator_demo::host(|job| job());
        let items = super::rows(&host, "tide".into());
        assert!(items.iter().any(|i| i["id"] == "path:/code/acorn/tidepool"));
    }
}
