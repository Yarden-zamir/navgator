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

pub fn run(session: &Session, item: Option<&Item>, id: &str, args: &[String]) -> Result<()> {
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
    go(session, item, action, args, 0)
}

/// Run an action with these arguments, and the one it hands over to.
fn go(
    session: &Session,
    item: Option<&Item>,
    action: &Action,
    args: &[String],
    turns: usize,
) -> Result<()> {
    let host = &session.host;
    if let Some(question) = &action.confirm {
        if !args.iter().any(|a| a == "--yes") {
            return Err(format!("{question} Pass --yes to confirm.").into());
        }
    }
    let mut values = Values::new();
    for field in &action.fields {
        if !field.value.is_empty() {
            values.insert(field.id.clone(), field.value.clone());
        }
    }
    values.extend(action.values.clone());
    for arg in args.iter().filter(|a| *a != "--yes") {
        let (k, v) = arg.split_once('=').ok_or("expected key=value")?;
        values.insert(k.into(), v.into());
    }
    for field in &action.fields {
        if field.required
            && field
                .only
                .as_ref()
                .is_none_or(|(k, v)| values.get(k) == Some(v))
            && values.get(&field.id).is_none_or(|v| v.trim().is_empty())
        {
            return Err(format!("missing {}=... ({})", field.id, field.label).into());
        }
    }
    let (tx, rx) = mpsc::channel();
    host.run(item, action, &values, move |e| {
        if let Event::Item(Step::Say(text)) = &e {
            eprintln!("{text}");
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
                    let next = host.complete(item, &next).ok_or_else(|| {
                        format!("no plugin offers {}:{} here", next.plugin, next.id)
                    })?;
                    return go(session, item, &next, args, turns + 1);
                }
                effect => perform(effect)?,
            }
        }
        if !outcome.say.is_empty() {
            println!("{}", outcome.say)
        }
    }
    Ok(())
}
