//! A form: what an action needs to know before it runs. The create sheet is a
//! form too, with the kinds of things to choose from.

mod draw;
pub mod fields;
pub mod filled;
pub mod plan;
pub mod recorder;
pub mod schema;
mod suggest;
pub mod words;

pub use draw::{all as draw_fields, VALUES};
pub use fields::Fields;
pub use filled::{Did, Filled};

use super::{create::Kinds, Job, News, Overlay, Shell};
use gpui::{Context, ScrollHandle, SharedString, Window};
use navgator_core::{
    command::{Chord, Command},
    plugin::{Event, Field, FieldKind, Outlook},
    problem::Problem,
};
use plan::Plan;
use serde_json::{json, Map, Value};
use std::sync::Arc;

pub struct Form {
    pub title: SharedString,
    /// What it starts, without the values.
    pub job: Job,
    pub fields: Fields,
    pub outlook: Outlook,
    pub problem: Option<Problem>,
    /// The run that it started.
    pub running: Option<u64>,
    /// Only the create sheet has them.
    pub kinds: Option<Kinds>,
}

/// The values that the fields of an action start with.
pub(super) fn given(fields: &[Field]) -> Map<String, Value> {
    let some = fields.iter().filter(|field| !field.value.is_empty());
    let value = |field: &Field| match field.kind {
        FieldKind::Switch => json!(field.value == "true"),
        _ => json!(field.value),
    };
    some.map(|field| (field.id.clone(), value(field))).collect()
}

impl Form {
    pub(super) fn new(title: impl Into<SharedString>, job: Job, fields: Fields) -> Self {
        Self {
            title: title.into(),
            job,
            fields,
            outlook: Outlook::default(),
            problem: None,
            running: None,
            kinds: None,
        }
    }
}

impl Shell {
    pub(super) fn form(&mut self) -> Option<&mut Form> {
        match &mut self.overlay {
            Some(Overlay::Form(form)) => Some(form),
            _ => None,
        }
    }

    pub(super) fn show_form(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = &job.action.fields;
        let plans = wanted.iter().map(Plan::of).collect();
        let fields = Fields::new(plans, &given(wanted), ScrollHandle::new(), window, cx);
        let form = Form::new(job.action.label.clone(), job, fields);
        self.show_overlay(Overlay::Form(Box::new(form)), window, cx);
        self.form_changed(cx);
    }

    /// Ask what the values lead to, and what can follow in the active field.
    pub(super) fn form_changed(&mut self, cx: &mut Context<Self>) {
        let (host, send) = (Arc::clone(&self.host), self.news.clone());
        let Some(form) = self.form() else { return };
        let (item, action, fields) = (form.job.item.as_deref(), &form.job.action, &mut form.fields);
        let values = fields.values(cx);
        form.outlook = host.outlook(item, action, &values);
        fields.wrong.clone_from(&form.outlook.wrong);
        let turn = fields.suggestions.ask(fields.active);
        match fields.field().filter(|field| field.plan.suggests) {
            Some(field) => {
                let answer = move |event| {
                    if let Event::Item(suggestions) = event {
                        // Without the shell nobody waits.
                        let _ = send.send(News::Suggested(turn, suggestions));
                    }
                };
                let cancel = host.suggest(item, action, &field.plan.key, &values, answer);
                fields.suggestions.until(cancel);
            }
            None => fields.suggestions.hear(turn, Vec::new()),
        }
        cx.notify();
    }

    /// `false` lets the text field have the key.
    pub(super) fn form_key(
        &mut self,
        command: Option<Command>,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.kind_key(command, window, cx) {
            return true;
        }
        let Some(form) = self.form() else { return false };
        let did = form.fields.key(command, chord);
        self.did(did, window, cx)
    }
}

impl Filled for Shell {
    fn fields(&mut self) -> Option<&mut Fields> {
        self.form().map(|form| &mut form.fields)
    }

    fn ask(&mut self, changed: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Another text may ask for another kind, which asks anew.
        if !(changed && self.kind_fits(window, cx)) {
            self.form_changed(cx);
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form() else { return };
        if form.running.is_some() || !form.fields.check(cx) {
            self.apply_focus(window, cx);
            return cx.notify();
        }
        let job = Job { values: form.fields.values(cx), ..form.job.clone() };
        let id = self.run_jobs(vec![job], window, cx);
        if let Some(form) = self.form() {
            form.running = Some(id);
            form.problem = None;
        }
    }

    fn refocus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_focus(window, cx);
    }
}
