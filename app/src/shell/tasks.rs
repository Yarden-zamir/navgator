//! Actions that run, and what comes out of them.

use super::{Again, Done, News, Overlay, Shell};
use crate::platform;
use gpui::{Context, Window};
use navgator_core::{
    item::Item,
    plugin::{Action, Cancel, Effect, Event, Outcome, Step, Values},
    problem::Problem,
};
use std::{sync::Arc, time::Duration};

/// Shorter work shows nothing but its result.
const QUIET: Duration = Duration::from_millis(180);

/// An action that runs now.
pub struct Run {
    pub action: Action,
    pub item: Option<Arc<Item>>,
    pub values: Values,
    pub messages: Vec<String>,
    cancel: Cancel,
    outcome: Option<Outcome>,
    /// Its effect runs now.
    performing: bool,
}

impl Shell {
    /// Run the action with this id, for a key of the config.
    pub fn start_named(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let item = self.list.read(cx).item().map(|item| Arc::new(item.clone()));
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
        action: Action,
        item: Option<Arc<Item>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !action.fields.is_empty() {
            return self.show_action_form(action, item, window, cx);
        }
        if action.confirm.is_some() {
            return self.show_overlay(Overlay::Confirm(action, item, Values::new()), window, cx);
        }
        self.start_now(action, item, Values::new(), window, cx);
    }

    pub(super) fn start_now(
        &mut self,
        action: Action,
        item: Option<Arc<Item>>,
        values: Values,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_id();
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
                performing: false,
            },
        );
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(QUIET).await;
            let _ = this.update_in(cx, |this, window, cx| {
                // A form that waits for this run shows the progress itself.
                let free = this.overlay.is_none()
                    || matches!(&this.overlay, Some(Overlay::Form(form)) if form.running == Some(id))
                    || matches!(&this.overlay, Some(Overlay::Create(sheet)) if sheet.running == Some(id));
                if this.runs.contains_key(&id) && free {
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

    pub fn busy(&self) -> bool {
        !self.runs.is_empty()
    }

    /// Stop the run that the dialog shows.
    pub fn stop_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Overlay::Progress(id)) = self.overlay {
            if let Some(run) = self.runs.get(&id) {
                run.cancel.cancel();
            }
            self.close(window, cx);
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
                match then {
                    Some(Effect::Action(next)) => self.go_on(id, *next, window, cx),
                    Some(effect) => {
                        run.performing = true;
                        self.perform_for(id, effect, window, cx);
                    }
                    None => self.finished(id, String::new(), window, cx),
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
        if mine {
            self.close(window, cx);
        }
        let label = next.label.clone();
        match self.host.complete(run.item.as_deref(), &next) {
            Some(next) => self.start(next, run.item, window, cx),
            None => {
                let problem = Problem::new(format!("Cannot go on with {label}"))
                    .because("No plugin offers it for this item.");
                self.trouble(problem, window, cx);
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
        let Some(run) = self.runs.remove(&id) else {
            return;
        };
        let outcome = run.outcome.unwrap_or_default();
        if let Some(item) = &run.item {
            if let Err(problem) = self.host.opened(&item.id) {
                self.trouble(problem, window, cx);
            }
        }
        let mine = self.shows(id);
        if mine {
            self.close(window, cx);
        }
        if let Some(select) = outcome.select.clone() {
            self.go(select, window, cx);
            self.selected(window, cx);
        }
        let mut text = if said.is_empty() { outcome.say } else { said };
        if outcome.select.is_some() {
            if let Some(first) = self.actions.first() {
                if text.is_empty() {
                    text = format!("Enter to {}", first.label);
                } else {
                    text = format!("{text} · ↵ {}", first.label);
                }
            }
        }
        let stay = run.action.stay || outcome.select.is_some() || platform::ALWAYS_THERE;
        if !text.is_empty() {
            self.say(text, window, cx);
        }
        // Someone who went on to another dialog wants to stay.
        if !stay && self.overlay.is_none() {
            self.dismiss(true, window, cx);
        }
    }

    fn failed(&mut self, id: u64, problem: Problem, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = self.runs.remove(&id) else {
            return;
        };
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
        if (self.overlay.is_some() && !self.shows(id)) || self.list.read(cx).editing().is_some() {
            return self.trouble(problem, window, cx);
        }
        // A form gives its values back, so that nothing has to be typed twice.
        if !run.action.fields.is_empty() {
            self.overlay = None;
            self.show_action_form(run.action, run.item, window, cx);
            if let Some(Overlay::Form(form)) = &mut self.overlay {
                form.fill(&run.values, window, cx);
                form.problem = Some(problem);
            }
            self.form_changed(window, cx);
        } else {
            let again = Again::Run(run.action, run.item);
            self.show_overlay(Overlay::Problem(problem, again), window, cx);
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
        let Some(Overlay::Form(form)) = &mut self.overlay else {
            return;
        };
        if form.running.is_some() || !form.check(cx) {
            return cx.notify();
        }
        let values = form.values(cx);
        let done = form.done.clone();
        let item = form.item.clone();
        let result = match &done {
            Done::Action(action) => {
                let (action, before) = (action.clone(), self.counter);
                self.start_now(action, item, values, window, cx);
                if let Some(Overlay::Form(form)) = &mut self.overlay {
                    form.running = Some(before + 1);
                    form.problem = None;
                }
                return cx.notify();
            }
            Done::Tags(id) | Done::Note(id) | Done::Name(id) => {
                let text = values.values().next().cloned().unwrap_or_default();
                self.mark(id, &done, &text)
            }
            Done::Source(plugin) => self.save_source(plugin, &values),
        };
        match result {
            Ok(()) => self.close(window, cx),
            Err(problem) => {
                if let Some(Overlay::Form(form)) = &mut self.overlay {
                    form.problem = Some(problem);
                }
                cx.notify();
            }
        }
    }
}
