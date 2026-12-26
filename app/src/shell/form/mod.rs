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

use super::{create::Kinds, News, Overlay, Shell};
use gpui::{Context, Entity, ScrollHandle, SharedString, Window};
use gpui_component::input::InputState;
use navgator_core::{
    command::{Chord, Command},
    item::Item,
    plugin::{Action, Event, Field, Outlook, Suggestion, Values},
    problem::Problem,
};
use plan::Plan;
use serde_json::{json, Map, Value};
use std::sync::Arc;

pub struct Form {
    pub title: SharedString,
    pub note: SharedString,
    pub action: Action,
    pub item: Option<Arc<Item>>,
    pub fields: Fields,
    pub outlook: Outlook,
    pub problem: Option<Problem>,
    pub running: Option<u64>,
    /// Only the create sheet has them.
    pub kinds: Option<Kinds>,
}

/// The values that the fields of an action start with.
pub(super) fn given(fields: &[Field]) -> Map<String, Value> {
    let some = fields.iter().filter(|field| !field.value.is_empty());
    some.map(|field| {
        let value = match (&field.kind, field.value.as_str()) {
            (navgator_core::plugin::FieldKind::Switch, text) => json!(text == "true"),
            (_, text) => json!(text),
        };
        (field.id.clone(), value)
    })
    .collect()
}

impl Form {
    pub fn input(&self) -> Option<Entity<InputState>> {
        self.fields.input()
    }

    pub fn values(&self, cx: &gpui::App) -> Values {
        self.fields.values(cx)
    }

    pub(super) fn fill(&mut self, values: &Values, window: &mut Window, cx: &mut gpui::App) {
        self.fields.fill(values, window, cx);
    }

    pub(super) fn suggested(&mut self, turn: u64, suggestions: Vec<Suggestion>) {
        self.fields.suggestions.hear(turn, suggestions);
    }
}

impl Shell {
    pub(super) fn form(&mut self) -> Option<&mut Form> {
        match &mut self.overlay {
            Some(Overlay::Form(form) | Overlay::Create(form)) => Some(form),
            _ => None,
        }
    }

    pub(super) fn show_action_form(
        &mut self,
        action: Action,
        item: Option<Arc<Item>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plans = action.fields.iter().map(Plan::of).collect();
        let given = given(&action.fields);
        let form = Form {
            title: action.label.clone().into(),
            note: name(item.as_deref()),
            action,
            item,
            fields: Fields::new(plans, &given, ScrollHandle::new(), window, cx),
            outlook: Outlook::default(),
            problem: None,
            running: None,
            kinds: None,
        };
        self.show_overlay(Overlay::Form(Box::new(form)), window, cx);
        self.form_changed(window, cx);
    }

    /// Ask what the values lead to, and what can follow in the active field.
    pub(super) fn form_changed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let (host, send) = (Arc::clone(&self.host), self.news.clone());
        let Some(form) = self.form() else {
            return;
        };
        let values = form.values(cx);
        let (item, action) = (form.item.as_deref(), &form.action);
        form.outlook = host.outlook(item, action, &values);
        let fields = &mut form.fields;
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
        let Some(form) = self.form() else {
            return false;
        };
        let did = form.fields.key(command, chord);
        self.did(did, window, cx)
    }
}

pub(super) fn name(item: Option<&Item>) -> SharedString {
    item.map(|item| item.name.clone())
        .unwrap_or_default()
        .into()
}

impl Filled for Shell {
    fn fields(&mut self) -> Option<&mut Fields> {
        self.form().map(|form| &mut form.fields)
    }

    fn ask(&mut self, changed: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Another text may ask for another kind, which asks anew.
        if !(changed && self.kind_fits(window, cx)) {
            self.form_changed(window, cx);
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Shell::submit(self, window, cx);
    }

    fn refocus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_focus(window, cx);
    }
}
