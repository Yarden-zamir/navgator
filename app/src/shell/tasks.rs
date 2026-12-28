//! Actions that run, and what comes out of them.

use super::{make::For, Again, Lead, News, Overlay, Shell};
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
pub(super) const QUIET: Duration = Duration::from_millis(180);

/// How long the app waits for its runs when it quits, and how often it looks.
const LAST_WORDS: Duration = Duration::from_secs(3);
const BLINK: Duration = Duration::from_millis(20);

/// An action that runs now.
pub struct Run {
    pub action: Action,
    pub item: Option<Arc<Item>>,
    pub values: Values,
    pub messages: Vec<String>,
    pub(super) cancel: Cancel,
    outcome: Option<Outcome>,
    /// It makes something for a shell, which goes there itself.
    for_shell: bool,
    /// Its effect runs now.
    performing: bool,
    /// What the user had done when it began, and whether they saw the panel.
    began: (u64, bool),
    /// It is one of several, which end together.
    pub(super) batch: Option<u64>,
}

impl Shell {
    /// Run the action with this id, for a key of the config.
    pub fn start_named(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.many.is_empty() {
            let action = self.common.iter().find(|action| action.id == id);
            return match action.map(|action| action.plugin.clone()) {
                Some(plugin) => self.start_many(&plugin, id, window, cx),
                None => self.say("It does not fit all selected items", window, cx),
            };
        }
        let item = self.about(cx);
        let mut found = self
            .actions
            .iter()
            .find(|action| action.id == id)
            .map(|action| (action.clone(), self.target.clone()));
        // The repo itself may have it when the worktree does not.
        if found.is_none() {
            found = item.as_ref().and_then(|item| {
                let mut actions = self.host.actions(item).into_iter();
                let action = actions.find(|action| action.id == id)?;
                Some((action, Some(Arc::clone(item))))
            });
        }
        match found {
            Some((action, item)) => self.start(action, item, window, cx),
            None => self.say(format!("{id:?} does not fit this item"), window, cx),
        }
    }

    /// Ask what the action needs to know, then run it.
    pub fn start(
        &mut self,
        mut action: Action,
        item: Option<Arc<Item>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action.plugin == user::ID {
            // It runs as the config has it now, so it asks what that asks.
            let config = self.host.config();
            if let Some(now) = config.actions.iter().find(|one| one.id == action.id) {
                action.confirm.clone_from(&now.confirm);
            }
        }
        if action.plugin == APP {
            // A way out of a problem that the app itself knows.
            let command = Command::ALL.iter().find(|one| one.id() == action.id);
            return match command {
                Some(command) => self.command(*command, window, cx),
                None => self.say(
                    format!("The app has no command {:?}", action.id),
                    window,
                    cx,
                ),
            };
        }
        if !action.fields.is_empty() {
            return self.show_action_form(action, item, window, cx);
        }
        if action.confirm.is_some() {
            return self.show_overlay(Overlay::Confirm(action, item, Values::new()), window, cx);
        }
        // The next step of what a shell waits for asks nothing more.
        let who = match std::mem::take(&mut self.handed_over) {
            true => For::Shell,
            false => For::Nobody,
        };
        self.start_now(action, item, Values::new(), who, window, cx);
    }

    pub(super) fn start_now(
        &mut self,
        action: Action,
        item: Option<Arc<Item>>,
        values: Values,
        who: For,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_id();
        let began = (self.list.read(cx).deeds, self.visible);
        let for_shell = match &mut self.making {
            Some(making) if who == For::Shell && making.run.is_none() => {
                making.run = Some(id);
                true
            }
            _ => false,
        };
        let send = self.news.clone();
        let cancel = self
            .host
            .run(item.as_deref(), &action, &values, move |event| {
                let _ = send.send(News::Step(id, event));
            });
        self.runs.insert(
            id,
            Run {
                action,
                item,
                values,
                messages: Vec::new(),
                cancel,
                outcome: None,
                for_shell,
                performing: false,
                began,
                batch: None,
            },
        );
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(QUIET).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // A form that waits for this run shows the progress itself.
                if this
                    .runs
                    .get(&id)
                    .is_some_and(|run| run.batch.is_none() && this.is_awaited(id, run, cx))
                {
                    this.show_overlay(Overlay::Progress(id), window, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub fn running(&self, id: u64) -> Option<&Run> {
        self.runs.get(&id)
    }

    /// Its action is done, and the program that it opened still runs.
    pub(super) fn is_performing(&self, id: u64) -> bool {
        self.runs.get(&id).is_some_and(|run| run.performing)
    }

    pub fn busy(&self) -> bool {
        !self.runs.is_empty()
    }

    /// Stop the run that the dialog shows.
    pub fn stop_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Overlay::Batch(id)) = self.overlay {
            return self.stop_many(id, window, cx);
        }
        if let Some(Overlay::Progress(id)) = self.overlay {
            if let Some(run) = self.runs.get(&id) {
                run.cancel.cancel();
            }
            self.close(window, cx);
            self.stop_making(window, cx);
        }
    }

    pub(super) fn on_step(
        &mut self,
        id: u64,
        event: Event<Step>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(run) = self.runs.get_mut(&id) else {
            return;
        };
        match event {
            Event::Item(Step::Say(text)) => run.messages.push(text),
            Event::Item(Step::Finished(outcome)) => run.outcome = Some(outcome),
            Event::Done(Ok(())) => {
                let then = run.outcome.as_mut().and_then(|outcome| outcome.then.take());
                let stopped = run.cancel.is_cancelled();
                match then {
                    Some(Effect::Action(next)) => self.go_on(id, *next, window, cx),
                    Some(effect) if !stopped && !run.for_shell => {
                        run.performing = true;
                        let batch = run.batch;
                        self.perform_for(id, effect, window, cx);
                        if let Some(batch) = batch {
                            self.go_on_beside(batch, id, window, cx);
                        }
                    }
                    _ => self.finished(id, String::new(), window, cx),
                }
            }
            Event::Done(Err(problem)) => self.failed(id, problem, window, cx),
        }
    }

    /// One action hands over to another one, such as a clone from GitHub to
    /// git. The user sees its form with what is known already.
    fn go_on(&mut self, id: u64, next: Action, window: &mut Window, cx: &mut Context<Self>) {
        let mine = self.shows(id);
        let Some(run) = self.runs.remove(&id) else {
            return;
        };
        if let Some(batch) = run.batch {
            let problem = Problem::new(format!("It asks for more: {}", next.label))
                .because("Run it for this one alone.");
            let failed = run.item.map(|item| (problem, (run.action, item)));
            return self.job_done(batch, failed, window, cx);
        }
        let awaited = self.is_awaited(id, &run, cx);
        if mine {
            self.close(window, cx);
        }
        // The next one makes it for the shell.
        if let Some(making) = self.making.as_mut().filter(|one| one.run == Some(id)) {
            making.run = None;
            self.handed_over = true;
        }
        let label = next.label.clone();
        match self.host.complete(run.item.as_deref(), &next) {
            Some(next) if awaited => {
                self.start(next, run.item, window, cx);
                self.handed_over = false;
            }
            Some(next) => {
                let text = format!("{} can go on: {}", run.action.label, next.label);
                self.set_toast(text, Lead::Start(next, run.item), window, cx);
            }
            None => {
                let problem = Problem::new(format!("Cannot go on with {label}"))
                    .because("No plugin offers it for this item.");
                if self.making.as_ref().is_some_and(|one| one.run.is_none()) {
                    return self.end_making(Reply::Failed(problem), window, cx);
                }
                self.trouble_with(problem, run.item, window, cx);
            }
        }
    }

    pub(super) fn on_performed(
        &mut self,
        id: u64,
        result: Result<String, Problem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(said) if self.runs.contains_key(&id) => self.finished(id, said, window, cx),
            Ok(said) if said.is_empty() => {}
            Ok(said) => self.say(said, window, cx),
            Err(problem) if self.runs.contains_key(&id) => self.failed(id, problem, window, cx),
            Err(problem) => self.trouble(problem, window, cx),
        }
    }

    /// An effect that no action asked for, such as a click on a link.
    pub(super) fn perform(&mut self, effect: Effect, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.next_id();
        self.perform_for(id, effect, window, cx);
    }

    fn perform_for(&mut self, id: u64, effect: Effect, _: &mut Window, cx: &mut Context<Self>) {
        let send = self.news.clone();
        let terminal = self.config.app.terminal.clone();
        platform::perform(effect, terminal, cx, move |result| {
            let _ = send.send(News::Performed(id, result));
        });
    }

    fn finished(&mut self, id: u64, said: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut run) = self.runs.remove(&id) else {
            return;
        };
        let outcome = run.outcome.take();
        if let Some(batch) = run.batch.filter(|_| run.cancel.is_cancelled()) {
            return self.job_done(batch, None, window, cx);
        }
        if run.cancel.is_cancelled() {
            // It stopped, as the user knows, or the stop came too late.
            if let Some(outcome) = outcome {
                self.finished_anyway(&run, outcome, window, cx);
            }
            return;
        }
        let outcome = outcome.unwrap_or_default();
        if let Some(item) = &run.item {
            if let Err(problem) = self.host.opened(&item.id) {
                self.trouble(problem, window, cx);
            }
        }
        if let Some(batch) = run.batch {
            return self.job_done(batch, None, window, cx);
        }
        let mine = self.shows(id);
        let awaited = self.is_awaited(id, &run, cx);
        if mine {
            self.close(window, cx);
        }
        if self.makes(id) {
            return self.made(outcome, window, cx);
        }
        let text = if said.is_empty() { outcome.say } else { said };
        if !awaited {
            // The user is somewhere else. Say it, and lead there on a click.
            let text = if text.is_empty() {
                format!("{} is done", run.action.label)
            } else {
                text
            };
            let lead = outcome.select.map_or(Lead::Nowhere, Lead::Item);
            return self.set_toast(text, lead, window, cx);
        }
        let Some(select) = outcome.select else {
            if !text.is_empty() {
                self.say(text, window, cx);
            }
            if !run.action.stay && !platform::ALWAYS_THERE {
                self.dismiss(true, window, cx);
            }
            return;
        };
        self.go(select.clone(), window, cx);
        self.selected(window, cx);
        let there = self.target.as_ref().is_some_and(|item| item.id == select);
        let next = self.actions.first().filter(|_| there);
        let next = next.map(|action| action.label.clone());
        let text = match (text.is_empty(), next) {
            (true, Some(next)) => format!("Enter to {next}"),
            (false, Some(next)) => format!("{text} · ↵ {next}"),
            (_, None) => text,
        };
        if !text.is_empty() {
            self.say(text, window, cx);
        }
    }

    /// The user stopped it, but it was done before it heard of that. They must
    /// know what there is now.
    fn finished_anyway(
        &mut self,
        run: &Run,
        outcome: Outcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if outcome.say.is_empty() && outcome.select.is_none() && outcome.changed.is_empty() {
            return;
        }
        let text = if outcome.say.is_empty() {
            format!("{} was done already", run.action.label)
        } else {
            format!("Too late to stop: {}", outcome.say)
        };
        let lead = outcome.select.map_or(Lead::Nowhere, Lead::Item);
        self.set_toast(text, lead, window, cx);
    }

    /// Stop every run, and end the app when they have ended. One can be in the
    /// middle of a step, so it gets a moment; one that hears nothing does not
    /// keep the app.
    pub(super) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quitting {
            return;
        }
        self.quitting = true;
        self.dismiss(true, window, cx);
        self.stop_all();
        cx.spawn(async move |this, cx| {
            for _ in 0..LAST_WORDS.as_millis() / BLINK.as_millis() {
                // A program that an action started goes on without the app.
                let busy =
                    this.read_with(cx, |this, _| this.runs.values().any(|run| !run.performing));
                if !busy.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(BLINK).await;
            }
            cx.update(platform::quit);
        })
        .detach();
    }

    pub(super) fn stop_all(&self) {
        for run in self.runs.values() {
            run.cancel.cancel();
        }
    }

    /// The user still waits for this run: the panel is there as it was, and the
    /// dialog of the run shows or nothing was typed or selected since it
    /// began. Else its end is only a message.
    fn is_awaited(&self, id: u64, run: &Run, cx: &Context<Self>) -> bool {
        let stopped = run.cancel.is_cancelled();
        // A shell that waits for a path must not lose the panel.
        !stopped
            && run.began.1 == self.visible
            && self.picking.is_none()
            && (self.shows(id) || self.is_idle(run.began, cx))
    }

    /// Nothing was typed, selected or opened since then, and the panel is there
    /// as it was.
    pub(super) fn is_idle(&self, began: (u64, bool), cx: &Context<Self>) -> bool {
        let list = self.list.read(cx);
        self.overlay.is_none()
            && list.editing().is_none()
            && began == (list.deeds, self.visible)
            && self.picking.is_none()
    }

    fn failed(&mut self, id: u64, problem: Problem, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.runs.remove(&id) else {
            return;
        };
        if let Some(batch) = run.batch {
            let stopped = run.cancel.is_cancelled();
            let failed = run.item.map(|item| (problem, (run.action, item)));
            return self.job_done(batch, failed.filter(|_| !stopped), window, cx);
        }
        // The user stopped it and knows.
        if run.cancel.is_cancelled() {
            return;
        }
        if let Some(Overlay::Form(form)) = &mut self.overlay {
            if form.running == Some(id) {
                form.running = None;
                form.problem = Some(problem);
                return cx.notify();
            }
        }
        if let Some(Overlay::Create(sheet)) = &mut self.overlay {
            if sheet.running == Some(id) {
                sheet.running = None;
                sheet.problem = Some(problem);
                return cx.notify();
            }
        }
        let mut action = run.action.clone();
        // A form gives its values back, so that nothing has to be typed twice.
        for field in &mut action.fields {
            if let Some(value) = run.values.get(&field.id) {
                field.value.clone_from(value);
            }
        }
        let again = Again::Run(action, run.item.clone());
        if !self.is_awaited(id, &run, cx) {
            if self.shows(id) {
                self.close(window, cx);
            }
            let lead = Lead::Problem(problem.clone(), run.item, again);
            return self.set_toast(problem.title, lead, window, cx);
        }
        if !run.action.fields.is_empty() {
            self.overlay = None;
            self.show_action_form(run.action, run.item, window, cx);
            if let Some(Overlay::Form(form)) = &mut self.overlay {
                form.fill(&run.values, window, cx);
                form.problem = Some(problem);
            }
            self.form_changed(window, cx);
        } else {
            self.show_overlay(Overlay::Problem(problem, run.item, again), window, cx);
        }
        if !self.visible {
            self.show_panel(window, cx);
        }
    }

    fn show_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request(super::Request::Show, window, cx);
    }

    /// The dialog on the screen belongs to this run.
    fn shows(&self, id: u64) -> bool {
        match &self.overlay {
            Some(Overlay::Progress(shown)) => *shown == id,
            Some(Overlay::Form(form)) => form.running == Some(id),
            Some(Overlay::Create(sheet)) => sheet.running == Some(id),
            _ => false,
        }
    }

    pub(super) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form() else {
            return;
        };
        if form.running.is_some() || !form.fields.check(cx) {
            self.apply_focus(window, cx);
            return cx.notify();
        }
        let values = form.values(cx);
        let action = form.action.clone();
        let item = form.item.clone();
        let id = self.counter + 1;
        // Also a second try is for the shell. A dialog that something else opened
        // meanwhile is not.
        let who = match &mut self.making {
            Some(making) => {
                making.run = None;
                For::Shell
            }
            None => For::Nobody,
        };
        self.start_now(action, item, values, who, window, cx);
        if let Some(form) = self.form() {
            form.running = Some(id);
            form.problem = None;
        }
        cx.notify();
    }
}
