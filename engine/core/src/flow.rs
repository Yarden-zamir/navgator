//! The course of an action: what it has to ask, that it runs once, and what it
//! leads to. The panel shows each step and the command line prints it; neither
//! decides what comes next.
//!
//! A [`Job`] is what to do, and can be done again. A [`Flow`] is one time that
//! it is done. Only a flow can run an action, and only when nothing is left to
//! ask, so nothing is removed without its question and nothing runs twice.

// spec: docs/specs/actions.md

use crate::{
    config::Config,
    host::Host,
    item::{kind, Item, ItemId},
    plugin::{Action, Cancel, Effect, Event, Outcome, Step, Values},
    problem::Problem,
    user,
};
use serde_json::Value;
use std::sync::Arc;

/// More actions than this that hand over to each other never end.
const TURNS: usize = 4;

/// An action, and what it is for.
#[derive(Clone, Debug, Default)]
pub struct Job {
    pub action: Action,
    pub item: Option<Arc<Item>>,
    pub values: Values,
    /// Who waits for what comes out of it, by a number of the front end. The
    /// actions that follow keep it.
    pub caller: Option<u64>,
    /// Do this with what comes out of it.
    then: Option<Box<Action>>,
    /// The question that the user said yes to.
    agreed: Option<String>,
    /// So many actions came before it.
    turn: usize,
}

impl Job {
    pub fn new(action: Action, item: Option<Arc<Item>>) -> Self {
        Self { action, item, ..Self::default() }
    }

    /// The name of its item, if it has one.
    pub fn name(&self) -> String {
        self.item.as_ref().map(|item| item.name.clone()).unwrap_or_default()
    }

    /// Another action handed over to this one.
    pub fn follows(&self) -> bool {
        self.turn > 0
    }

    /// The same once more, from the start. A form then starts with the values
    /// of the last time, and a question is asked again.
    pub fn again(mut self) -> Self {
        for field in &mut self.action.fields {
            if let Some(value) = self.values.remove(&field.id) {
                field.value = value;
            }
        }
        self.agreed = None;
        self
    }

    /// What the action asks before it runs. An own action runs as the config
    /// has it now, so it asks what that asks.
    fn question(&self, config: &Config) -> Option<String> {
        let own = config.actions.iter().find(|one| one.id == self.action.id);
        match own.filter(|_| self.action.plugin == user::ID) {
            Some(own) => own.confirm.clone(),
            None => self.action.confirm.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// The user has to see its fields.
    Asks,
    Waits,
    Runs,
    /// The action is done, and what it led to is not.
    Performs,
    Done,
    Failed,
}

/// What the end of an action leads to.
#[derive(Debug, PartialEq)]
pub enum Next {
    /// See [`Flow::hand_over`].
    Action(Box<Action>),
    /// Write this value to the config, then say so to [`Flow::performed`].
    Set { path: String, value: Value },
    /// Do this, then say so to [`Flow::performed`].
    Perform(Effect),
    /// It ended. See [`Flow::then`].
    End(Result<(), Problem>),
}

#[derive(Debug)]
pub struct Flow {
    job: Job,
    stage: Stage,
    cancel: Cancel,
    outcome: Outcome,
}

impl Flow {
    pub fn new(mut job: Job, config: &Config) -> Self {
        // First what gives the thing a folder, then the action itself.
        if let Some(via) = job.action.via.take() {
            job.then = Some(Box::new(std::mem::replace(&mut job.action, *via)));
        }
        job.action.confirm = job.question(config);
        let mut stage = if job.action.fields.is_empty() { Stage::Waits } else { Stage::Asks };
        let known = job.action.with(&job.values);
        if job.then.is_some() && job.action.lacks(&known).next().is_none() {
            // It is only a step on the way, and all that it asks for is known.
            (job.values, stage) = (known, Stage::Waits);
        }
        Self { job, stage, cancel: Cancel::default(), outcome: Outcome::default() }
    }

    pub fn job(&self) -> &Job {
        &self.job
    }

    pub fn into_job(self) -> Job {
        self.job
    }

    // -------------------------------------------------------------- before

    /// The user has to see its fields first.
    pub fn has_form(&self) -> bool {
        self.stage == Stage::Asks
    }

    /// These are its values. The error is the first field that still lacks one.
    pub fn fill(&mut self, values: Values) -> Result<(), (String, String)> {
        let mut all = self.job.action.values.clone();
        all.extend(values.clone());
        if let Some(field) = self.job.action.lacks(&all).next() {
            return Err((field.id.clone(), field.label.clone()));
        }
        if self.stage == Stage::Asks {
            self.stage = Stage::Waits;
        }
        self.job.values = values;
        Ok(())
    }

    /// The question that nobody said yes to yet.
    pub fn question(&self) -> Option<&str> {
        let question = self.job.action.confirm.as_ref();
        question.filter(|question| self.job.agreed.as_ref() != Some(question)).map(String::as_str)
    }

    /// The user said yes to [`Self::question`].
    pub fn agree(&mut self) {
        self.job.agreed.clone_from(&self.job.action.confirm);
    }

    // -------------------------------------------------------------- it runs

    /// Give it to the plugin, once. When it still has something to ask, the
    /// plugin hears nothing and the news are that it failed.
    pub fn run(&mut self, host: &Arc<Host>, news: impl Fn(Event<Step>) + Send + Sync + 'static) {
        if !self.waits() {
            return;
        }
        // It can have waited for its turn, and the config is another one now.
        let question = self.job.question(&host.config());
        let missing = if self.stage == Stage::Asks {
            Some("It lacks a value.")
        } else if question.is_some() && question != self.job.agreed {
            Some("It asks something that nobody said yes to. Start it again.")
        } else {
            None
        };
        self.stage = Stage::Runs;
        let Job { action, item, values, .. } = &self.job;
        if let Some(why) = missing {
            let problem = Problem::new(format!("{} did not run", action.label)).because(why);
            return news(Event::Done(Err(problem)));
        }
        self.cancel = host.run(item.as_deref(), action, values, news);
    }

    /// Tell the plugin to stop. What it did until then still counts.
    pub fn stop(&self) {
        self.cancel.cancel();
    }

    /// What the plugin says. `None` while it works, and for what comes after
    /// its end.
    pub fn heard(&mut self, event: Event<Step>) -> Option<Next> {
        if self.stage != Stage::Runs {
            return None;
        }
        let next = match event {
            Event::Item(Step::Say(_)) => return None,
            Event::Item(Step::Finished(outcome)) => {
                self.outcome = outcome;
                return None;
            }
            Event::Done(Err(problem)) => Next::End(Err(problem)),
            Event::Done(Ok(())) => match self.outcome.then.take() {
                None => Next::End(Ok(())),
                Some(Effect::Action(action)) => Next::Action(action),
                Some(Effect::Set { name, value }) => {
                    let path = format!("plugins.{}.{name}", self.job.action.plugin);
                    Next::Set { path, value }
                }
                Some(effect) => Next::Perform(effect),
            },
        };
        self.stage = match next {
            Next::Set { .. } | Next::Perform(_) => Stage::Performs,
            Next::Action(_) | Next::End(Ok(())) => Stage::Done,
            Next::End(Err(_)) => Stage::Failed,
        };
        Some(next)
    }

    /// What [`Next::Perform`] or [`Next::Set`] came to. It can have a word for
    /// the user. `None` when nobody waits for that.
    pub fn performed(&mut self, result: Result<String, Problem>) -> Option<Result<(), Problem>> {
        if self.stage != Stage::Performs {
            return None;
        }
        self.stage = if result.is_ok() { Stage::Done } else { Stage::Failed };
        Some(result.map(|said| {
            if !said.is_empty() {
                self.outcome.say = said;
            }
        }))
    }

    /// Nobody started it yet.
    pub fn waits(&self) -> bool {
        matches!(self.stage, Stage::Asks | Stage::Waits)
    }

    pub fn runs(&self) -> bool {
        self.stage == Stage::Runs
    }

    /// The plugin is done, and a program that it opened may still run.
    pub fn performs(&self) -> bool {
        self.stage == Stage::Performs
    }

    pub fn has_ended(&self) -> bool {
        matches!(self.stage, Stage::Done | Stage::Failed)
    }

    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    // ---------------------------------------------------------- what follows

    /// The action that this one hands over to, with all that its plugin says of
    /// it. It can be for something else, such as the repo of a pull request.
    pub fn hand_over(&self, host: &Host, next: &Action) -> Result<Job, Problem> {
        let cannot = |why: &str| {
            let name =
                if next.label.is_empty() { next.name().to_string() } else { next.label.clone() };
            Problem::new(format!("Cannot go on with {name}")).because(why)
        };
        if self.job.turn == TURNS {
            return Err(cannot("These actions hand over to each other without an end."));
        }
        let catalog = host.catalog();
        let on = next.on.as_ref().and_then(|on| catalog.named(on.as_str()));
        let on = on.map(|on| Arc::new(catalog.entries[on].item.clone()));
        let item = on.or_else(|| self.job.item.clone());
        let action = host.complete(item.as_deref(), next);
        Ok(Job {
            action: action.ok_or_else(|| cannot("No plugin offers it for this item."))?,
            item,
            values: next.values.clone(),
            caller: self.job.caller,
            then: self.job.then.clone(),
            agreed: None,
            turn: self.job.turn + 1,
        })
    }

    /// What to do with the thing that it made, once it ended well.
    pub fn then(&self, host: &Host) -> Option<Job> {
        if self.stage != Stage::Done {
            return None;
        }
        let (then, id) = (self.job.then.as_deref()?, self.outcome.select.as_ref()?);
        // It is there now, whether a list has it already or not.
        let known = host.catalog().get(id).map(|entry| entry.item.clone());
        let item = known.or_else(|| made(host, id))?;
        let job = Job::new(then.clone(), Some(Arc::new(item)));
        Some(Job { turn: self.job.turn + 1, ..job })
    }
}

/// An item for a new folder that no list has yet.
fn made(host: &Host, id: &ItemId) -> Option<Item> {
    let path = id.on_disk()?;
    let name = path.rsplit('/').next().unwrap_or(path);
    let kind = host.copy_kind().unwrap_or_else(|| kind::FOLDER.to_string());
    Some(Item { path: Some(path.to_string()), ..Item::new(id.clone(), &kind, name) })
}

#[cfg(test)]
mod tests;
