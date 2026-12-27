use crate::{session::Session, Result};
use navgator_core::{
    host::Host,
    item::Item,
    plugin::{Action, Effect, Event, Step, Values},
};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::mpsc,
};

fn perform(effect: Effect) -> Result<()> {
    let mut command = match effect {
        Effect::Copy(text) => {
            let mut child = Command::new("pbcopy").stdin(Stdio::piped()).spawn()?;
            let sent = child.stdin.take().unwrap().write_all(text.as_bytes());
            let status = child.wait()?;
            sent?;
            if !status.success() {
                return Err(format!("pbcopy failed ({status})").into());
            }
            return Ok(());
        }
        Effect::OpenUrl(url) => {
            let mut c = Command::new("open");
            c.arg("--").arg(url);
            c
        }
        Effect::Launch {
            program,
            args,
            folder,
        }
        | Effect::Terminal {
            program: Some(program),
            args,
            folder,
        } => {
            let mut c = Command::new(program);
            c.args(args);
            if let Some(folder) = folder {
                c.current_dir(folder);
            }
            c
        }
        Effect::Terminal {
            program: None,
            args,
            folder,
        } => {
            let mut c = Command::new(std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into()));
            c.args(args);
            if let Some(folder) = folder {
                c.current_dir(folder);
            }
            c
        }
        Effect::Action(action) => return Err(format!("{} cannot follow here", action.label).into()),
    };
    let status = command.status()?;
    if !status.success() {
        return Err(format!("action failed ({status})").into());
    }
    Ok(())
}

/// What can be done with an item or, without one, on its own. Something that is
/// an action and a way to create comes once, with the values it starts with.
pub fn all(host: &Host, item: Option<&Item>) -> Vec<Action> {
    let mut all = host.creators(item);
    let same = |left: &Action, right: &Action| left.plugin == right.plugin && left.id == right.id;
    let actions = item.map(|item| host.actions(item)).unwrap_or_default();
    let actions = actions
        .into_iter()
        .filter(|action| !all.iter().any(|have| same(have, action)))
        .collect::<Vec<_>>();
    all.splice(0..0, actions);
    all
}

pub fn run(
    session: &Session,
    item: Option<&Item>,
    id: &str,
    args: &[String],
    yes: bool,
) -> Result<()> {
    let actions = all(&session.host, item);
    let matches = actions
        .iter()
        .filter(|a| a.id == id || format!("{}:{}", a.plugin, a.id) == id)
        .collect::<Vec<_>>();
    let [action] = matches.as_slice() else {
        return Err(if matches.is_empty() {
            "unknown action, use actions ID"
        } else {
            "ambiguous action, use PLUGIN:ACTION"
        }
        .into());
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
) -> Result<()> {
    let host = &session.host;
    let mut values = Values::new();
    for field in &action.fields {
        if !field.value.is_empty() {
            values.insert(field.id.clone(), field.value.clone());
        }
    }
    values.extend(action.values.clone());
    values.extend(given.clone());
    for field in &action.fields {
        if field.required
            && field
                .only
                .as_ref()
                .is_none_or(|(k, v)| values.get(k) == Some(v))
            && values.get(&field.id).is_none_or(|v| v.trim().is_empty())
        {
            let mut text = format!("missing {}=... ({})", field.id, field.label);
            if turns > 0 {
                let mut given = given.clone();
                given.remove(&field.id);
                let command = command_for(item, action, &given);
                text += &format!("\nGo on with: navgator run {command} {}=...", field.id);
            }
            return Err(text.into());
        }
    }
    if let Some(question) = action.confirm.as_ref().filter(|_| !yes) {
        return Err(if turns == 0 {
            format!("{question} Pass --yes to confirm.")
        } else {
            let command = command_for(item, action, given);
            format!("{question}\nTo confirm: navgator run --yes {command}")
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
    let mut result = None;
    loop {
        match rx.recv()? {
            Event::Item(Step::Say(_)) => (),
            Event::Item(Step::Finished(outcome)) => result = Some(outcome),
            Event::Done(done) => {
                done?;
                break;
            }
        }
    }
    if let Some(outcome) = result {
        if let Some(effect) = outcome.then {
            match effect {
                Effect::Action(_) if turns == 4 => {
                    return Err("these actions hand over to each other without an end".into())
                }
                Effect::Action(next) => {
                    // The next one can stop with a question or fail.
                    if outcome.say.is_empty() {
                        tell!("{}: done", action.label)
                    } else {
                        tell!("{}", outcome.say)
                    }
                    let given = next.values.clone();
                    let next = host.complete(item, &next).ok_or_else(|| {
                        format!("no plugin offers {}:{} here", next.plugin, next.id)
                    })?;
                    return go(session, item, &next, &given, false, turns + 1);
                }
                effect => perform(effect)?,
            }
        }
        if !outcome.say.is_empty() {
            say!("{}", outcome.say)
        }
    }
    Ok(())
}
