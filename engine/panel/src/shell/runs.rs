//! Actions that run, for one item or for several, and what comes out of them.

// spec: docs/specs/actions.md

use super::{Failure, Form, Lead, News, Overlay, Request, Shell};
use crate::platform;
use gpui::{Context, Window};
use navgator_core::{
    command::Command,
    item::Item,
    plugin::{Action, Cancel, Effect, Event, Outcome, Step, Values, APP},
    problem::Problem,
    remote::Reply,
    user,
};
use std::{sync::Arc, time::Duration};

/// Shorter work shows nothing but its result.
const QUIET: Duration = Duration::from_millis(180);
/// How long the app waits for its runs when it quits, and how often it looks.
const LAST_WORDS: Duration = Duration::from_secs(3);
const BLINK: Duration = Duration::from_millis(20);
/// More at once would keep this Mac or a server busy.
const AT_ONCE: usize = 4;
/// A program that runs for longer is one that the user works in, such as an
/// editor that ends when its window closes. The next item does not wait for it.
const OPENED: Duration = Duration::from_secs(3);
/// Nobody wants more windows than this without a question.
const SURE: usize = 6;
/// So many names fit in a message.
const NAMED: usize = 12;

/// An action, and what it is for.
#[derive(Clone, Default)]
pub struct Job {
    pub action: Action,
    pub item: Option<Arc<Item>>,
    pub values: Values,
    /// The shell that waits for the path of what this makes, by the number of
    /// its [`Caller::Make`](super::Caller).
    pub caller: Option<u64>,
    /// Do this with what comes out of it.
    pub then: Option<Box<Action>>,
}

impl Job {
    pub fn new(action: Action, item: Option<Arc<Item>>) -> Self {
        Self { action, item, ..Self::default() }
    }

    /// The name of its item, if it has one.
    pub fn name(&self) -> String {
        self.item.as_ref().map(|item| item.name.clone()).unwrap_or_default()
    }

    /// The same once more. A form then starts with the values of the last time.
    fn again(mut self) -> Self {
        for field in &mut self.action.fields {
            if let Some(value) = self.values.remove(&field.id) {
                field.value = value;
            }
        }
        self
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum State {
    #[default]
    Waits,
    Runs,
    /// The action is done, and the program that it opened still runs.
    Performs,
    Done,
}

/// One job of a run.
#[derive(Default)]
pub struct Task {
    pub job: Job,
    pub messages: Vec<String>,
    state: State,
    cancel: Cancel,
    outcome: Outcome,
    problem: Option<Problem>,
}

/// One action that runs, for each of the items that the user chose. They end
/// together, with one message.
pub struct Run {
    pub tasks: Vec<Task>,
    /// What the user had done when it began, and whether they saw the panel.
    began: (u64, bool),
    stopped: bool,
    /// For several items, or for those of them that failed.
    together: bool,
    /// The form that started it, for another try. The dialog of the run took
    /// its place.
    form: Option<Box<Form>>,
}

/// The number of a run, and the place of the task in it.
pub type TaskId = (u64, usize);

impl Run {
    fn count(&self, state: State) -> usize {
        self.tasks.iter().filter(|task| task.state == state).count()
    }

    pub fn done(&self) -> usize {
        self.count(State::Done)
    }

    /// What runs stops, and nothing more starts.
    fn stop(&mut self) {
        self.stopped = true;
        self.tasks.retain(|task| task.state != State::Waits);
        for task in &self.tasks {
            task.cancel.cancel();
        }
    }
}

impl Shell {
    // --------------------------------------------------------------- start

    /// The actions that every one of these items has. Those that ask for values
    /// are for one item.
    pub(super) fn common_actions(&self, items: &[Arc<Item>]) -> Vec<Action> {
        let mut all = items.iter().map(|item| self.host.actions(item));
        let mut common = all.next().unwrap_or_default();
        common.retain(|action| action.fields.is_empty());
        for others in all {
            common.retain(|action| {
                let same = |other: &Action| other.fields.is_empty() && is_same(other, action);
                others.iter().any(same)
            });
        }
        common
    }

    /// Run the action with this id, for a key of the config.
    pub fn start_named(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let named = |all: &[Action]| all.iter().find(|action| action.id == id).cloned();
        if !self.many.is_empty() {
            return match named(&self.common) {
                Some(action) => self.start_many(&action, window, cx),
                None => self.say("It does not fit all selected items", cx),
            };
        }
        let found = named(&self.actions).map(|action| Job::new(action, self.target.clone()));
        // The repo itself may have it when the worktree does not.
        let found = found.or_else(|| {
            let item = self.about(cx)?;
            let action = named(&self.host.actions(&item))?;
            Some(Job::new(action, Some(item)))
        });
        match found {
            Some(job) => self.start(job, window, cx),
            None => self.say(format!("{id:?} does not fit this item"), cx),
        }
    }

    /// Start one of the common actions for all selected items.
    pub(super) fn start_many(
        &mut self,
        action: &Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Each item has its own values for the same action.
        let jobs = self.many.iter().filter_map(|item| {
            let mut own = self.host.actions(item).into_iter();
            Some(Job::new(own.find(|one| is_same(one, action))?, Some(Arc::clone(item))))
        });
        self.ask_first(jobs.collect(), window, cx);
    }

    /// Ask what the action needs to know, then run it.
    pub fn start(&mut self, mut job: Job, window: &mut Window, cx: &mut Context<Self>) {
        // First what gives the thing a folder, then the action itself.
        if let Some(via) = job.action.via.take() {
            job.then = Some(Box::new(std::mem::replace(&mut job.action, *via)));
        }
        let action = &mut job.action;
        if job.then.is_some() && action.lacks(&action.with(&job.values)).next().is_none() {
            // Everything that it asks for is known.
            job.values = action.with(&job.values);
            action.fields.clear();
        }
        if action.plugin == user::ID {
            // It runs as the config has it now, so it asks what that asks.
            let config = self.host.config();
            if let Some(now) = config.actions.iter().find(|one| one.id == action.id) {
                action.confirm.clone_from(&now.confirm);
            }
        }
        if action.plugin == APP {
            // A way out of a problem that the app itself knows.
            match Command::ALL.iter().find(|one| one.id() == action.id) {
                Some(command) => self.command(*command, window, cx),
                None => self.say(format!("The app has no command {:?}", action.id), cx),
            }
        } else if !action.fields.is_empty() {
            self.show_form(job, window, cx);
        } else {
            self.ask_first(vec![job], window, cx);
        }
    }

    /// One question comes before something that cannot be undone, or that opens
    /// many windows. Work in the background needs none.
    fn ask_first(&mut self, jobs: Vec<Job>, window: &mut Window, cx: &mut Context<Self>) {
        let asks = jobs.iter().any(|job| job.action.confirm.is_some());
        let opens = jobs.len() > SURE && jobs.iter().any(|job| !job.action.stay);
        if asks || opens {
            self.show_overlay(Overlay::Confirm(jobs), window, cx);
        } else {
            self.run_jobs(jobs, window, cx);
        }
    }

    /// Start what failed once more.
    pub(super) fn try_again(
        &mut self,
        mut jobs: Vec<Job>,
        together: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if together {
            let id = self.run_jobs(jobs, window, cx);
            if let Some(run) = self.runs.get_mut(&id) {
                run.together = true;
            }
        } else if let Some(job) = jobs.pop() {
            self.start(job, window, cx);
        }
    }

    pub(super) fn run_jobs(
        &mut self,
        jobs: Vec<Job>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = self.next_id();
        if jobs.is_empty() {
            self.say("None of them has this action now", cx);
            return id;
        }
        let count = jobs.len();
        let tasks = jobs.into_iter().map(|job| Task { job, ..Task::default() });
        let run = Run {
            tasks: tasks.collect(),
            began: (self.list.read(cx).deeds, self.visible),
            stopped: false,
            together: count > 1,
            form: None,
        };
        self.runs.insert(id, run);
        for _ in 0..AT_ONCE {
            self.next_task(id);
        }
        self.later(QUIET, window, cx, move |this, window, cx| {
            if this.runs.get(&id).is_some_and(|run| this.is_awaited(id, run, cx)) {
                if let (Some(Overlay::Form(form)), Some(run)) =
                    (this.overlay.take(), this.runs.get_mut(&id))
                {
                    run.form = Some(form);
                }
                this.show_overlay(Overlay::Progress(id), window, cx);
            }
        })
        .detach();
        cx.notify();
        id
    }

    fn next_task(&mut self, id: u64) {
        let Some(run) = self.runs.get_mut(&id).filter(|_| !self.quitting) else { return };
        let mut tasks = run.tasks.iter_mut().enumerate();
        let Some((at, task)) = tasks.find(|(_, task)| task.state == State::Waits) else { return };
        task.state = State::Runs;
        let send = self.news.clone();
        let Job { action, item, values, .. } = &task.job;
        task.cancel = self.host.run(item.as_deref(), action, values, move |event| {
            // A closed channel means that the window is gone.
            let _ = send.send(News::Step((id, at), event));
        });
    }

    // ---------------------------------------------------------------- news

    pub(super) fn on_step(
        &mut self,
        id: TaskId,
        event: Event<Step>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (run, at) = id;
        let Some(run) = self.runs.get_mut(&run) else { return };
        let (alone, stopped) = (!run.together, run.stopped);
        let task = &mut run.tasks[at];
        match event {
            Event::Item(Step::Say(text)) => task.messages.push(text),
            Event::Item(Step::Finished(outcome)) => task.outcome = outcome,
            Event::Done(Err(problem)) => self.ended(id, Err(problem), window, cx),
            Event::Done(Ok(())) => match task.outcome.then.take() {
                Some(Effect::Action(next)) if alone => self.go_on(id.0, *next, window, cx),
                Some(Effect::Action(next)) => {
                    let problem = Problem::new(format!("It asks for more: {}", next.label))
                        .because("Run it for this one alone.");
                    self.ended(id, Err(problem), window, cx);
                }
                Some(Effect::Search(text)) if task.job.caller.is_none() => {
                    self.ended(id, Ok(String::new()), window, cx);
                    self.jump(&text, window, cx);
                }
                Some(Effect::Set { name, value }) if !stopped => {
                    let action = &task.job.action;
                    let path = format!("plugins.{}.{name}", action.plugin);
                    let set = self.edits.set(&action.label, &path, &value);
                    self.ended(id, set.map(|()| String::new()), window, cx);
                }
                // A shell goes there itself.
                Some(effect) if !stopped && task.job.caller.is_none() => {
                    task.state = State::Performs;
                    self.perform_for(Some(id), effect, cx);
                    self.later(OPENED, window, cx, move |this, _, _| {
                        let task = this.runs.get(&id.0).map(|run| &run.tasks[at]);
                        if task.is_some_and(|task| task.state == State::Performs) {
                            this.next_task(id.0);
                        }
                    })
                    .detach();
                }
                _ => self.ended(id, Ok(String::new()), window, cx),
            },
        }
    }

    /// One action hands over to another one, such as a clone from GitHub to
    /// git. The user sees its form with what is known already.
    fn go_on(&mut self, id: u64, next: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut run) = self.runs.remove(&id) else { return };
        let awaited = self.is_awaited(id, &run, cx);
        if self.shows(id) {
            self.close(window, cx);
        }
        let Job { action, mut item, caller, then, .. } = run.tasks.remove(0).job;
        // It can be for something else, such as the repo of a pull request.
        let catalog = self.host.catalog();
        let on = next.on.as_ref().and_then(|on| catalog.named(on.as_str()));
        if let Some(on) = on {
            item = Some(Arc::new(catalog.entries[on].item.clone()));
        }
        let Some(known) = self.host.complete(item.as_deref(), &next) else {
            let problem = Problem::new(format!("Cannot go on with {}", next.label))
                .because("No plugin offers it for this item.");
            if self.is_making(caller) {
                return self.answer_make(Reply::Failed(problem), window, cx);
            }
            return self.trouble_with(problem, item, cx);
        };
        let text = format!("{} can go on: {}", action.label, known.label);
        let job = Job { caller, then, ..Job::new(known, item) };
        if awaited {
            self.start(job, window, cx);
        } else {
            self.set_toast(text, Lead::Start(job), cx);
        }
    }

    pub(super) fn on_performed(
        &mut self,
        id: Option<TaskId>,
        result: Result<String, Problem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (id.filter(|(run, _)| self.runs.contains_key(run)), result) {
            (Some(id), result) => self.ended(id, result, window, cx),
            (None, Ok(said)) if said.is_empty() => {}
            (None, Ok(said)) => self.say(said, cx),
            (None, Err(problem)) => self.trouble(problem, cx),
        }
    }

    /// An effect that no action asked for, such as a click on a link.
    pub(super) fn perform(&mut self, effect: Effect, cx: &mut Context<Self>) {
        self.perform_for(None, effect, cx);
    }

    fn perform_for(&mut self, id: Option<TaskId>, effect: Effect, cx: &mut Context<Self>) {
        let send = self.news.clone();
        let terminal = self.config.app.terminal.clone();
        platform::perform(effect, terminal, cx, move |result| {
            let _ = send.send(News::Performed(id, result));
        });
    }

    // ----------------------------------------------------------------- end

    /// A task came to its end. `Ok` can have a word for the user.
    fn ended(
        &mut self,
        (id, at): TaskId,
        result: Result<String, Problem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(run) = self.runs.get_mut(&id) else { return };
        let task = &mut run.tasks[at];
        task.state = State::Done;
        let item = task.job.item.clone().filter(|_| result.is_ok() && !run.stopped);
        match result {
            Ok(said) if !said.is_empty() => task.outcome.say = said,
            Ok(_) => {}
            // What the user stopped is no failure of a batch.
            Err(_) if run.stopped && run.together => {}
            Err(problem) => task.problem = Some(problem),
        }
        if let Some(item) = item {
            let result = self.host.opened(&item.id);
            self.check(result, cx);
        }
        let Some(mut run) = self.runs.remove(&id) else { return };
        if run.done() < run.tasks.len() {
            self.runs.insert(id, run);
            self.next_task(id);
            return cx.notify();
        }
        let awaited = self.is_awaited(id, &run, cx);
        if run.together {
            if self.shows(id) {
                self.close(window, cx);
            }
            return self.all_ended(run, awaited, window, cx);
        }
        match run.tasks[0].problem.take() {
            // The user stopped it, and knows.
            Some(_) if run.stopped => {}
            Some(problem) => self.failed(id, awaited, run, problem, window, cx),
            None if run.stopped => self.done_anyway(run.tasks.remove(0), cx),
            None => {
                if self.shows(id) {
                    self.close(window, cx);
                }
                self.succeeded(awaited, run.tasks.remove(0), window, cx);
            }
        }
    }

    fn succeeded(
        &mut self,
        awaited: bool,
        Task { job, outcome, .. }: Task,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_making(job.caller) {
            return self.made(outcome, window, cx);
        }
        let Outcome { mut say, select, .. } = outcome;
        if let (Some(then), Some(id)) = (job.then, &select) {
            // It is there now, whether a list has it already or not.
            let known = self.host.catalog().get(id).map(|entry| entry.item.clone());
            let new = known.or_else(|| {
                let path = id.on_disk()?;
                let name = path.rsplit('/').next().unwrap_or(path);
                let kind = self.host.copy_kind();
                let kind = kind.unwrap_or_else(|| navgator_core::item::kind::FOLDER.to_string());
                let new = Item::new(id.clone(), &kind, name);
                Some(Item { path: Some(path.to_string()), ..new })
            });
            if let Some(new) = new {
                return self.start(Job::new(*then, Some(Arc::new(new))), window, cx);
            }
        }
        if !awaited {
            // The user is somewhere else. Say it, and lead there on a click.
            if say.is_empty() {
                say = format!("{} is done", job.action.label);
            }
            return self.set_toast(say, Lead::to(select), cx);
        }
        if let Some(id) = &select {
            self.go(id.clone(), window, cx);
            self.selected(window, cx);
            if self.target.as_ref().is_some_and(|item| item.id == *id) {
                match self.actions.first() {
                    Some(next) if say.is_empty() => say = format!("Enter to {}", next.label),
                    Some(next) => say = format!("{say} · ↵ {}", next.label),
                    None => {}
                }
            }
        }
        if !say.is_empty() {
            self.say(say, cx);
        }
        if select.is_none() && !job.action.stay {
            self.leave(window, cx);
        }
    }

    /// The user stopped it, but it was done before it heard of that. They must
    /// know what there is now.
    fn done_anyway(&mut self, task: Task, cx: &mut Context<Self>) {
        let Outcome { say, select, changed, .. } = task.outcome;
        if say.is_empty() && select.is_none() && changed.is_empty() {
            return;
        }
        let text = match say.as_str() {
            "" => format!("{} was done already", task.job.action.label),
            _ => format!("Too late to stop: {say}"),
        };
        self.set_toast(text, Lead::to(select), cx);
    }

    fn failed(
        &mut self,
        id: u64,
        awaited: bool,
        mut run: Run,
        problem: Problem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A form gives its values back, so that nothing has to be typed twice.
        if let Some(form) = self.form().filter(|form| form.running == Some(id)) {
            form.running = None;
            form.problem = Some(problem);
            return cx.notify();
        }
        if let Some(mut form) = run.form.take_if(|_| awaited) {
            form.running = None;
            form.problem = Some(problem);
            self.show_overlay(Overlay::Form(form), window, cx);
        } else {
            let job = run.tasks.remove(0).job;
            let again = vec![job.clone().again()];
            let failure = Failure { problem, item: job.item, again, together: false };
            if !awaited {
                if self.shows(id) {
                    self.close(window, cx);
                }
                return self.fail(failure, cx);
            }
            self.show_overlay(Overlay::Problem(failure), window, cx);
        }
        if !self.visible {
            self.request(Request::Show, window, cx);
        }
    }

    fn all_ended(&mut self, run: Run, awaited: bool, window: &mut Window, cx: &mut Context<Self>) {
        let all = run.tasks.len();
        let Action { label, stay, .. } = run.tasks[0].job.action.clone();
        let failed = run.tasks.into_iter().filter_map(|task| Some((task.problem?, task.job)));
        let (problems, again): (Vec<_>, Vec<_>) = failed.unzip();
        if !again.is_empty() {
            let lines = problems.iter().zip(&again).take(NAMED).map(|(problem, job)| {
                let why = problem.cause.as_deref().unwrap_or_default();
                format!("{}: {} {why}", job.name(), problem.title).trim().to_string()
            });
            let problem = Problem::new(format!("{label} failed for {} of {all}", again.len()))
                .because(lines.collect::<Vec<_>>().join("\n"))
                .try_again();
            return self.fail(Failure { problem, item: None, again, together: true }, cx);
        }
        let end = if run.stopped { "then stopped" } else { "done" };
        self.say(format!("{label}: {all} {end}"), cx);
        if !stay && !run.stopped && awaited && self.visible {
            self.leave(window, cx);
        }
    }

    /// The user is done here, unless the app is the whole page.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !platform::ALWAYS_THERE {
            self.dismiss(true, window, cx);
        }
    }

    // ---------------------------------------------------------------- stop

    /// Stop the run that the dialog shows.
    pub fn stop_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Overlay::Progress(id)) = self.overlay {
            if let Some(run) = self.runs.get_mut(&id) {
                run.stop();
            }
            self.close(window, cx);
            self.stop_making(window, cx);
        }
    }

    /// Stop every run, and end the app when they have ended. One can be in the
    /// middle of a step, so it gets a moment; one that hears nothing does not
    /// keep the app.
    pub(super) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quitting = true;
        self.dismiss(true, window, cx);
        self.stop_all();
        cx.spawn(async move |this, cx| {
            for _ in 0..LAST_WORDS.as_millis() / BLINK.as_millis() {
                // A program that an action started goes on without the app.
                let busy = this.read_with(cx, |this, _| {
                    this.runs.values().any(|run| run.count(State::Runs) > 0)
                });
                if !busy.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(BLINK).await;
            }
            cx.update(platform::quit);
        })
        .detach();
    }

    pub(super) fn stop_all(&mut self) {
        self.runs.values_mut().for_each(Run::stop);
    }

    // --------------------------------------------------------------- state

    /// The user still waits for this run: the panel is there as it was, and the
    /// dialog of the run shows or nothing was typed, selected or opened since it
    /// began. Else its end is only a message.
    fn is_awaited(&self, id: u64, run: &Run, cx: &Context<Self>) -> bool {
        let list = self.list.read(cx);
        let idle = self.overlay.is_none() && list.editing().is_none() && run.began.0 == list.deeds;
        // A shell that waits for a path must not lose the panel.
        !run.stopped
            && run.began.1 == self.visible
            && !self.is_picking()
            && (self.shows(id) || idle)
    }

    /// The dialog on the screen belongs to this run.
    fn shows(&self, id: u64) -> bool {
        matches!(self.overlay, Some(Overlay::Progress(shown)) if shown == id) || self.form_runs(id)
    }

    fn form_runs(&self, id: u64) -> bool {
        matches!(&self.overlay, Some(Overlay::Form(form)) if form.running == Some(id))
    }

    /// All that is left of the run are programs that the user works in now, such
    /// as an editor.
    pub(super) fn is_performing(&self, id: u64) -> bool {
        self.runs.get(&id).is_some_and(|run| run.count(State::Performs) == run.tasks.len())
    }
}

pub(super) fn is_same(left: &Action, right: &Action) -> bool {
    (&left.plugin, &left.id) == (&right.plugin, &right.id)
}

/// What happens to each of them, for the question.
pub(super) fn told(jobs: &[Job]) -> Vec<String> {
    let lines = jobs.iter().take(NAMED);
    let lines = lines.map(|job| job.action.confirm.clone().unwrap_or_else(|| job.name()));
    let more = jobs.len().checked_sub(NAMED + 1).map(|more| format!("and {} more", more + 1));
    lines.chain(more).collect()
}
