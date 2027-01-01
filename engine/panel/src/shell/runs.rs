//! Actions that run, for one item or for several, and what comes out of them.

// spec: docs/specs/actions.md

use super::{Failure, Form, Lead, News, Overlay, Request, Shell};
use crate::platform;
use gpui::{Context, Window};
use navgator_core::{
    command::Command,
    flow::{Flow, Job, Next},
    item::Item,
    name::ActionName,
    plugin::{Action, Effect, Event, Outcome, Step, APP},
    problem::Problem,
    remote::Reply,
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

/// One job of a run.
pub struct Task {
    pub flow: Flow,
    pub messages: Vec<String>,
    problem: Option<Problem>,
}

/// What the user has to say yes to, for one item or for several.
#[derive(Default)]
pub struct Question {
    pub flows: Vec<Flow>,
    /// The form with the values. A no brings it back, and so does a failure.
    form: Option<Box<Form>>,
    /// They ran together before.
    together: bool,
}

impl Question {
    /// It holds values that the user typed.
    pub(super) fn has_form(&self) -> bool {
        self.form.is_some()
    }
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
    pub fn done(&self) -> usize {
        self.tasks.iter().filter(|task| task.flow.has_ended()).count()
    }

    /// What runs stops, and nothing more starts.
    fn stop(&mut self) {
        self.stopped = true;
        self.tasks.retain(|task| !task.flow.waits());
        self.tasks.iter().for_each(|task| task.flow.stop());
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
                let same = |other: &Action| other.fields.is_empty() && other.is(action);
                others.iter().any(same)
            });
        }
        common
    }

    /// Run the action with this name, for a key of the config.
    pub fn start_named(&mut self, name: &ActionName, window: &mut Window, cx: &mut Context<Self>) {
        let none = format!("{:?} does not fit this item", name.as_str());
        self.start_that(|all| name.find(all).cloned(), none, window, cx);
    }

    /// Run the action that `find` picks. Without one, say `none`.
    pub(super) fn start_that(
        &mut self,
        find: impl Fn(&[Action]) -> Option<Action>,
        none: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.many.is_empty() {
            return match find(&self.common) {
                Some(action) => self.start_many(&action, window, cx),
                None => self.say("It does not fit all selected items", cx),
            };
        }
        let found = find(&self.actions).map(|action| Job::new(action, self.target.clone()));
        // The repo itself may have it when the worktree does not.
        let found = found.or_else(|| {
            let item = self.about(cx)?;
            let action = find(&self.host.actions(&item))?;
            Some(Job::new(action, Some(item)))
        });
        match found {
            Some(job) => self.start(job, window, cx),
            None => self.say(none, cx),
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
        let flows = self.many.iter().filter_map(|item| {
            let own = self.host.actions(item).into_iter().find(|one| one.is(action))?;
            Some(self.flow(Job::new(own, Some(Arc::clone(item)))))
        });
        self.ask_first(flows.collect(), window, cx);
    }

    /// Ask what the action needs to know, then run it.
    pub fn start(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        if job.action.plugin == APP {
            // A way out of a problem that the app itself knows.
            return match Command::named(&job.action.id) {
                Some(command) => self.command(command, window, cx),
                None => self.say(format!("The app has no command {:?}", job.action.id), cx),
            };
        }
        let flow = self.flow(job);
        if flow.has_form() {
            self.show_form(flow.into_job(), window, cx);
        } else {
            self.ask_first(vec![flow], window, cx);
        }
    }

    pub(super) fn flow(&self, job: Job) -> Flow {
        Flow::new(job, &self.host.config())
    }

    /// One question comes before something that cannot be undone, or that opens
    /// many windows. Work in the background needs none.
    fn ask_first(&mut self, flows: Vec<Flow>, window: &mut Window, cx: &mut Context<Self>) {
        let opens = flows.len() > SURE && flows.iter().any(|flow| !flow.job().action.stay);
        let question = Question { flows, ..Question::default() };
        if opens {
            self.show_overlay(Overlay::Confirm(question), window, cx);
        } else {
            self.ask_or_run(question, window, cx);
        }
    }

    fn ask_or_run(&mut self, question: Question, window: &mut Window, cx: &mut Context<Self>) {
        if question.flows.iter().any(|flow| flow.question().is_some()) {
            self.show_overlay(Overlay::Confirm(question), window, cx);
        } else {
            self.run_all(question, window, cx);
        }
    }

    /// The user said yes.
    pub(super) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Overlay::Confirm(mut question)) =
            self.overlay.take_if(|it| matches!(it, Overlay::Confirm(_)))
        {
            self.close(window, cx);
            question.flows.iter_mut().for_each(Flow::agree);
            self.run_all(question, window, cx);
        }
    }

    /// The user said no. The values that they typed are not lost.
    pub(super) fn form_again(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(Overlay::Confirm(question)) = &mut self.overlay else { return false };
        let Some(form) = question.form.take() else { return false };
        self.show_overlay(Overlay::Form(form), window, cx);
        true
    }

    /// Start what the form asked for.
    pub(super) fn send_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form() else { return };
        let (job, values) = (form.job.clone(), form.fields.values(cx));
        let mut flow = self.flow(job);
        let filled = flow.fill(values);
        let asks = flow.question().is_some();
        let Some(form) = self.form() else { return };
        form.problem = filled.err().map(|(_, label)| Problem::new(format!("{label} is missing")));
        if form.problem.is_some() {
            return cx.notify();
        }
        let mut question = Question { flows: vec![flow], ..Question::default() };
        if asks {
            if let Some(Overlay::Form(form)) = self.overlay.take() {
                question.form = Some(form);
            }
            return self.show_overlay(Overlay::Confirm(question), window, cx);
        }
        let id = self.run_all(question, window, cx);
        if let Some(form) = self.form() {
            form.running = Some(id);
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
            let flows = jobs.into_iter().map(|job| self.flow(job)).collect();
            self.ask_or_run(Question { flows, together, form: None }, window, cx);
        } else if let Some(job) = jobs.pop() {
            self.start(job, window, cx);
        }
    }

    fn run_all(
        &mut self,
        Question { flows, form, together }: Question,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = self.next_id();
        if flows.is_empty() {
            self.say("None of them has this action now", cx);
            return id;
        }
        let together = together || flows.len() > 1;
        let tasks =
            flows.into_iter().map(|flow| Task { flow, messages: Vec::new(), problem: None });
        let run = Run {
            tasks: tasks.collect(),
            began: (self.list.read(cx).deeds, self.visible),
            stopped: false,
            together,
            form,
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
        let Some((at, task)) = tasks.find(|(_, task)| task.flow.waits()) else { return };
        let (id, send) = ((id, at), self.news.clone());
        let tell = move |event| {
            // A closed channel means that the window is gone.
            let _ = send.send(News::Step(id, event));
        };
        task.flow.run(&self.host, tell);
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
        if let Event::Item(Step::Say(text)) = event {
            return task.messages.push(text);
        }
        let Some(next) = task.flow.heard(event) else { return };
        let (label, caller) = (task.flow.job().action.label.clone(), task.flow.job().caller);
        let nothing = Ok(String::new());
        match next {
            Next::End(result) => self.ended(id, result, window, cx),
            Next::Action(next) if alone => self.go_on(id.0, &next, window, cx),
            Next::Action(next) => {
                let problem = Problem::new(format!("It asks for more: {}", next.label))
                    .because("Run it for this one alone.");
                self.ended(id, Err(problem), window, cx);
            }
            // What the user stopped goes no step further.
            Next::Set { .. } | Next::Perform(_) if stopped => {
                self.on_performed(Some(id), nothing, window, cx);
            }
            Next::Set { path, value } => {
                let set = self.host.set(&label, &path, &value);
                self.on_performed(Some(id), set.map(|()| String::new()), window, cx);
            }
            // A shell goes there itself.
            Next::Perform(_) if caller.is_some() => {
                self.on_performed(Some(id), nothing, window, cx);
            }
            Next::Perform(Effect::Search(text)) => {
                let run = self.runs.get(&id.0);
                let awaited = run.is_some_and(|run| self.is_awaited(id.0, run, cx));
                self.on_performed(Some(id), nothing, window, cx);
                if awaited {
                    self.jump(&text, window, cx);
                }
            }
            Next::Perform(effect) => {
                self.perform_for(Some(id), effect, cx);
                self.later(OPENED, window, cx, move |this, _, _| {
                    let task = this.runs.get(&id.0).and_then(|run| run.tasks.get(at));
                    if task.is_some_and(|task| task.flow.performs()) {
                        this.next_task(id.0);
                    }
                })
                .detach();
            }
        }
    }

    /// One action hands over to another one, such as a clone from GitHub to
    /// git. The user sees its form with what is known already.
    fn go_on(&mut self, id: u64, next: &Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut run) = self.runs.remove(&id) else { return };
        let awaited = self.is_awaited(id, &run, cx);
        if self.shows(id) {
            self.close(window, cx);
        }
        let flow = run.tasks.remove(0).flow;
        match flow.hand_over(&self.host, next) {
            Ok(job) if awaited => self.start(job, window, cx),
            Ok(job) => self.can_go_on(&flow.job().action.label, job, cx),
            Err(problem) if self.is_making(flow.job().caller) => {
                self.answer_make(Reply::Failed(problem), window, cx);
            }
            Err(problem) => self.trouble_with(problem, flow.into_job().item, cx),
        }
    }

    /// The user is somewhere else, and nothing may take their keys.
    fn can_go_on(&mut self, from: &str, job: Job, cx: &mut Context<Self>) {
        self.set_toast(format!("{from} can go on: {}", job.action.label), Lead::Start(job), cx);
    }

    /// It has something to ask, so the user must see it.
    pub(super) fn asks(&self, job: &Job) -> bool {
        let flow = self.flow(job.clone());
        flow.has_form() || flow.question().is_some()
    }

    pub(super) fn on_performed(
        &mut self,
        id: Option<TaskId>,
        result: Result<String, Problem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let run = id.and_then(|(run, at)| self.runs.get_mut(&run)?.tasks.get_mut(at));
        match (id.zip(run), result) {
            (Some((id, task)), result) => {
                if let Some(result) = task.flow.performed(result) {
                    self.ended(id, result, window, cx);
                }
            }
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

    /// A task came to its end.
    fn ended(
        &mut self,
        (id, at): TaskId,
        result: Result<(), Problem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(run) = self.runs.get_mut(&id) else { return };
        let task = &mut run.tasks[at];
        let item = task.flow.job().item.clone().filter(|_| result.is_ok() && !run.stopped);
        match result {
            Ok(()) => {}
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
            None if run.stopped => self.done_anyway(&run.tasks[0].flow, cx),
            None => {
                if self.shows(id) {
                    self.close(window, cx);
                }
                self.succeeded(awaited, &run.tasks[0].flow, window, cx);
            }
        }
    }

    fn succeeded(
        &mut self,
        awaited: bool,
        flow: &Flow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = &flow.job().action;
        if self.is_making(flow.job().caller) {
            return self.made(flow.outcome().clone(), window, cx);
        }
        if let Some(next) = flow.then(&self.host) {
            if !awaited && self.asks(&next) {
                return self.can_go_on(&action.label, next, cx);
            }
            return self.start(next, window, cx);
        }
        let Outcome { mut say, select, .. } = flow.outcome().clone();
        if !awaited {
            // The user is somewhere else. Say it, and lead there on a click.
            if say.is_empty() {
                say = format!("{} is done", action.label);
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
        if select.is_none() && !action.stay {
            self.leave(window, cx);
        }
    }

    /// The user stopped it, but it was done before it heard of that. They must
    /// know what there is now.
    fn done_anyway(&mut self, flow: &Flow, cx: &mut Context<Self>) {
        let Outcome { say, select, changed, .. } = flow.outcome().clone();
        if say.is_empty() && select.is_none() && changed.is_empty() {
            return;
        }
        let text = match say.as_str() {
            "" => format!("{} was done already", flow.job().action.label),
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
            let job = run.tasks.remove(0).flow.into_job();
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
        let Action { label, stay, .. } = run.tasks[0].flow.job().action.clone();
        let failed =
            run.tasks.into_iter().filter_map(|task| Some((task.problem?, task.flow.into_job())));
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
                    this.runs.values().any(|run| run.tasks.iter().any(|task| task.flow.runs()))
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
        self.runs.get(&id).is_some_and(|run| run.tasks.iter().all(|task| task.flow.performs()))
    }
}

/// What happens to each of them, for the question.
pub(super) fn told(flows: &[Flow]) -> Vec<String> {
    let jobs = flows.iter().map(Flow::job);
    let lines = jobs.clone().take(NAMED);
    let lines = lines.map(|job| job.action.confirm.clone().unwrap_or_else(|| job.name()));
    let more = jobs.len().checked_sub(NAMED + 1).map(|more| format!("and {} more", more + 1));
    lines.chain(more).collect()
}
