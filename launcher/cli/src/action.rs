use crate::{session::Session, Result, Said};
use navgator_core::{
    flow::{Flow, Job, Next},
    host::Host,
    item::Item,
    name::ActionName,
    plugin::{Action, Effect, Event, Hand, Step, Values},
};
use navgator_mac::board;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    process::Command,
    sync::{mpsc, Arc},
};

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
        // The flow has steps of their own for these.
        Effect::Set { .. } | Effect::Action(_) => return Ok(()),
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
    all.retain(|action| !creators.iter().any(|one| one.is(action)));
    all.extend(creators);
    all
}

pub fn run(session: &Session, item: Option<&Item>, id: &str, args: &[String], yes: bool) -> Said {
    let actions = all(&session.host, item);
    let action = match ActionName::from(id).all(&actions)[..] {
        [action] => action,
        [] => return Err("unknown action, use actions ID".into()),
        _ => return Err("ambiguous action, use PLUGIN:ACTION".into()),
    };
    let mut given = Values::new();
    for arg in args {
        let (key, value) = arg.split_once('=').ok_or("expected key=value")?;
        given.insert(key.into(), value.into());
    }
    let item = item.cloned().map(Arc::new);
    let mut job = Job::new(action.clone(), item);
    job.values = given;
    go(session, job, yes)
}

/// The command that starts this, for a shell.
fn command_for(job: &Job) -> String {
    let id = job.item.as_ref().map_or("-", |item| item.id.as_str());
    let mut words = vec![quoted(id), quoted(job.action.name().as_str())];
    words.extend(job.values.iter().map(|(k, v)| quoted(&format!("{k}={v}"))));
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

/// Run an action with the values that were given for it, and what follows it.
/// That gets what the action before it handed over and nothing else, and `yes`
/// is no answer to a question that nobody saw yet.
fn go(session: &Session, mut job: Job, mut yes: bool) -> Said {
    let host = &session.host;
    loop {
        let mut flow = Flow::new(job, &host.config());
        // With what a shell needs to start it once more.
        let given = flow.job().clone();
        if let Err((id, label)) = flow.fill(given.action.with(&given.values)) {
            let mut text = format!("missing {id}=... ({label})");
            if given.follows() {
                let mut given = given;
                given.values.remove(&id);
                text += &format!("\nGo on with: navgator run {} {id}=...", command_for(&given));
            }
            return Err(text.into());
        }
        if let Some(question) = flow.question().filter(|_| !yes) {
            return Err(match given.follows() {
                false => format!("{question} Pass --yes to confirm."),
                true => {
                    let command = command_for(&given);
                    format!("{question}\nTo confirm: navgator run --yes {command}")
                }
            }
            .into());
        }
        flow.agree();
        let (tx, rx) = mpsc::channel();
        flow.run(host, move |event| {
            if let Event::Item(Step::Say(text)) = &event {
                tell!("{text}");
            }
            let _ = tx.send(event);
        });
        session.drain();
        let next = loop {
            if let Some(next) = flow.heard(rx.recv()?) {
                break next;
            }
        };
        let handed = match next {
            Next::End(result) => {
                result?;
                None
            }
            Next::Action(next) => Some(next),
            Next::Set { path, value } => {
                host.set(&flow.job().action.label, &path, &value)?;
                flow.performed(Ok(String::new()));
                None
            }
            Next::Perform(effect) => {
                perform(effect)?;
                flow.performed(Ok(String::new()));
                None
            }
        };
        let said = crate::shown::lines(&flow.outcome().say);
        let next = match handed {
            Some(next) => Some(flow.hand_over(host, &next)),
            None => flow.then(host).map(Ok),
        };
        let Some(next) = next else { return Ok(Some(said).filter(|said| !said.is_empty())) };
        // The next one can stop with a question or fail.
        match said.as_str() {
            "" => tell!("{}: done", flow.job().action.label),
            said => tell!("{said}"),
        }
        (job, yes) = (next?, false);
    }
}
