use crate::{session::Session, Result, Said};
use navgator_core::{
    host::Host,
    item::Item,
    plugin::{Action, Effect, Event, Hand, Outcome, Step, Values},
};
use navgator_mac::board;
use std::{collections::BTreeMap, ffi::OsString, process::Command, sync::mpsc};

/// Give it to the clipboard. A test has a file for it, because nobody may touch
/// the clipboard of the user.
fn copy(what: &Hand) -> Result<()> {
    let Some(file) = std::env::var_os("NAVGATOR_CLIPBOARD") else {
        return Ok(board::write(what)?);
    };
    let texts = board::texts(what).into_iter().collect::<BTreeMap<_, _>>();
    Ok(std::fs::write(file, serde_json::to_string(&texts)?)?)
}

fn perform(effect: Effect) -> Result<()> {
    let (program, args, folder) = match effect {
        Effect::Copy(text) => return copy(&Hand::Text(text)),
        // There is no app behind a terminal, so nothing is pasted, and a file
        // is its path.
        Effect::Hand { what, .. } => {
            return copy(&match what {
                Hand::Files(paths) => Hand::Text(paths.join("\n")),
                Hand::Picture(path) => Hand::Text(path),
                text => text,
            })
        }
        Effect::OpenUrl(url) => ("open".into(), vec!["--".to_string(), url], None),
        Effect::Launch { program, args, folder } => (program.into(), args, folder),
        Effect::Terminal { program, args, folder } => {
            let shell = || std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
            (program.map_or_else(shell, OsString::from), args, folder)
        }
        Effect::Search(text) => return Err(format!("only the app can show {text}").into()),
        // `go` did it.
        Effect::Set { .. } => return Ok(()),
        Effect::Action(action) => return Err(format!("{} cannot follow here", action.label).into()),
    };
    let mut command = Command::new(program);
    command.args(args);
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    let status = command.status()?;
    if !status.success() {
        return Err(format!("action failed ({status})").into());
    }
    Ok(())
}

/// What can be done with an item or, without one, on its own. Something that is
/// an action and a way to create comes once, with the values it starts with.
pub fn all(host: &Host, item: Option<&Item>) -> Vec<Action> {
    let creators = host.creators(item);
    let mut all = item.map(|item| host.actions(item)).unwrap_or_default();
    all.retain(|action| {
        !creators.iter().any(|one| one.plugin == action.plugin && one.id == action.id)
    });
    all.extend(creators);
    all
}

pub fn run(session: &Session, item: Option<&Item>, id: &str, args: &[String], yes: bool) -> Said {
    let actions = all(&session.host, item);
    let mut found =
        actions.iter().filter(|one| one.id == id || format!("{}:{}", one.plugin, one.id) == id);
    let action = match (found.next(), found.next()) {
        (Some(action), None) => action,
        (None, _) => return Err("unknown action, use actions ID".into()),
        _ => return Err("ambiguous action, use PLUGIN:ACTION".into()),
    };
    let mut given = Values::new();
    for arg in args {
        let (key, value) = arg.split_once('=').ok_or("expected key=value")?;
        given.insert(key.into(), value.into());
    }
    go(session, item, action, &given, yes, 0)
}

/// The command that starts an action with these values, for a shell.
fn command_for(item: Option<&Item>, action: &Action, given: &Values) -> String {
    let id = item.map_or("-", |item| item.id.as_str());
    let name = format!("{}:{}", action.plugin, action.id);
    let mut words = vec![quoted(id), quoted(&name)];
    words.extend(given.iter().map(|(k, v)| quoted(&format!("{k}={v}"))));
    // Only what looks like an option needs the marker.
    let end = if id.starts_with("--") { "-- " } else { "" };
    format!("{end}{}", words.join(" "))
}

fn quoted(word: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=@,+".contains(c);
    if !word.is_empty() && word.chars().all(plain) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// Run an action with the values that were given for it, and the one it hands
/// over to. That one gets what the action before it handed over and nothing
/// else, and `yes` is no answer to a question that nobody saw yet.
fn go(
    session: &Session,
    item: Option<&Item>,
    action: &Action,
    given: &Values,
    yes: bool,
    turns: usize,
) -> Said {
    let host = &session.host;
    let values = action.with(given);
    if let Some(field) = action.lacks(&values).next() {
        let mut text = format!("missing {}=... ({})", field.id, field.label);
        if turns > 0 {
            let mut given = given.clone();
            given.remove(&field.id);
            let command = command_for(item, action, &given);
            text += &format!("\nGo on with: navgator run {command} {}=...", field.id);
        }
        return Err(text.into());
    }
    if let Some(question) = action.confirm.as_ref().filter(|_| !yes) {
        let command = command_for(item, action, given);
        return Err(match turns {
            0 => format!("{question} Pass --yes to confirm."),
            _ => format!("{question}\nTo confirm: navgator run --yes {command}"),
        }
        .into());
    }
    let (tx, rx) = mpsc::channel();
    host.run(item, action, &values, move |e| {
        if let Event::Item(Step::Say(text)) = &e {
            tell!("{text}");
        }
        let _ = tx.send(e);
    });
    session.drain();
    let mut outcome = Outcome::default();
    loop {
        match rx.recv()? {
            Event::Item(Step::Say(_)) => (),
            Event::Item(Step::Finished(end)) => outcome = end,
            Event::Done(done) => {
                done?;
                break;
            }
        }
    }
    match outcome.then {
        Some(Effect::Action(_)) if turns == 4 => {
            return Err("these actions hand over to each other without an end".into())
        }
        Some(Effect::Action(next)) => {
            // The next one can stop with a question or fail.
            match outcome.say.as_str() {
                "" => tell!("{}: done", action.label),
                say => tell!("{say}"),
            }
            let whole = host.complete(item, &next);
            let whole = whole
                .ok_or_else(|| format!("no plugin offers {}:{} here", next.plugin, next.id))?;
            return go(session, item, &whole, &next.values, false, turns + 1);
        }
        Some(Effect::Set { name, value }) => {
            host.set_config(&format!("plugins.{}.{name}", action.plugin), &value)?;
        }
        Some(effect) => perform(effect)?,
        None => (),
    }
    Ok(Some(crate::shown::lines(&outcome.say)).filter(|say| !say.is_empty()))
}
