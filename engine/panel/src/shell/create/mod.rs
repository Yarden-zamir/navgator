//! The create sheet: a form whose first field understands what is typed or
//! pasted, with the kinds of things to create right below it. The best guess
//! for the selected item comes first. Another kind keeps what the user typed.

// spec: docs/specs/forms.md

mod draw;
mod input;

use super::{
    form::{
        given,
        plan::{Plan, Shape},
        Fields,
    },
    Form, Overlay, Shell,
};
use gpui::{Context, Entity, ScrollHandle, Window};
use gpui_component::input::InputState;
use input::{best_kind, first_field};
use navgator_core::{
    command::Command,
    flow::Job,
    item::Item,
    plugin::{Action, Reading, Values},
    problem::Problem,
    product::Product,
};
use std::{collections::BTreeMap, sync::Arc};

/// What can be created here.
pub struct Kinds {
    product: &'static Product,
    all: Vec<Action>,
    at: usize,
    /// The user chose the kind, so the text does not change it any more.
    pinned: bool,
    detected: Reading,
    /// What the user said for each kind, for the way back.
    remembered: BTreeMap<usize, Values>,
}

/// The first field without a creator that wants a text.
const NOTHING: &str = "#text";

impl Kinds {
    /// The fields of the kind, with the one that understands the text first.
    /// `input` has the text that is there already.
    fn fields(
        &self,
        input: Option<Entity<InputState>>,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Fields {
        let mut wanted = self.all[self.at].fields.iter().collect::<Vec<_>>();
        let given = given(&self.all[self.at].fields);
        let first = first_field(&self.all[self.at], &self.detected).map(|at| wanted.remove(at));
        let mut first = first.map_or_else(|| Plan::new(NOTHING, "Name", Shape::Text), Plan::of);
        // Its hint stands in the empty field, where the user looks first.
        let hint = std::mem::take(&mut first.hint);
        first.empty = match (hint.as_ref(), first.label.as_ref()) {
            ("", "" | "Name") => format!("Type {}", self.product.takes).into(),
            ("", label) => format!("{label}, or paste {}", self.product.pastes).into(),
            _ => hint,
        };
        let mut fields = Fields::new(Vec::new(), &given, scroll, window, cx);
        fields.add(first, &given, input, window, cx);
        for field in wanted {
            fields.add(Plan::of(field), &given, None, window, cx);
        }
        if let Some(mut said) = self.remembered.get(&self.at).cloned() {
            // The text of the first field is that of now.
            said.remove(&fields.all[0].plan.key);
            fields.fill(&said, window, cx);
        }
        fields
    }
}

impl Shell {
    /// Open the create sheet, with this creator when `recipe` names one.
    pub(super) fn show_create_sheet(
        &mut self,
        recipe: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let near = self.list.read(cx).item().cloned().map(Arc::new);
        self.create_sheet_near(near, recipe, window, cx);
    }

    /// The same for an item that need not be the selected one, or for none.
    pub(super) fn create_sheet_near(
        &mut self,
        near: Option<Arc<Item>>,
        recipe: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all = self.host.creators(near.as_deref());
        if all.is_empty() {
            return self.say("There is nothing to create here", cx);
        }
        let at = recipe.map_or(Some(0), |id| all.iter().position(|action| action.id == id));
        let Some(at) = at else {
            let id = recipe.unwrap_or_default();
            return self
                .trouble(Problem::new(format!("There is no way to create {id:?} here")), cx);
        };
        let kinds = Kinds {
            product: self.host.world().product(),
            all,
            at,
            pinned: recipe.is_some(),
            detected: Reading::default(),
            remembered: BTreeMap::new(),
        };
        let fields = kinds.fields(None, ScrollHandle::new(), window, cx);
        let form = Form::new("New", Job::new(kinds.all[at].clone(), near), fields);
        let form = Form { kinds: Some(kinds), ..form };
        self.show_overlay(Overlay::Form(Box::new(form)), window, cx);
        self.form_changed(cx);
    }

    /// Another kind. What the user typed stays.
    fn choose_kind(
        &mut self,
        at: usize,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.form().filter(|form| form.running.is_none()) else { return };
        let Some(kinds) = &mut form.kinds else { return };
        kinds.pinned |= pinned;
        if kinds.at != at && at < kinds.all.len() {
            kinds.remembered.insert(kinds.at, form.fields.values(cx));
            kinds.at = at;
            form.job.action = kinds.all[at].clone();
            form.problem = None;
            let input = form.fields.all[0].input.clone();
            form.fields = kinds.fields(input, form.fields.scroll.clone(), window, cx);
            self.form_changed(cx);
            self.apply_focus(window, cx);
        }
        cx.notify();
    }

    /// Look what the text is, and take the kind that fits it best. `true` when
    /// that is another one.
    pub(super) fn kind_fits(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(form) = self.form().filter(|form| form.kinds.is_some()) else { return false };
        let text = form.fields.all[0].text(cx);
        let detected = self.host.read_text(&text);
        let Some(kinds) = self.form().and_then(|form| form.kinds.as_mut()) else { return false };
        if detected == kinds.detected {
            return false;
        }
        kinds.detected = detected;
        let best = best_kind(&kinds.all, &kinds.detected);
        let other = !kinds.pinned && best != kinds.at;
        if other {
            self.choose_kind(best, false, window, cx);
        }
        other
    }

    /// Tab goes through the kinds while the first field has the keyboard.
    pub(super) fn kind_key(
        &mut self,
        command: Option<Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(form) = self.form() else { return false };
        let first = form.fields.active == 0 && form.fields.suggestions.picked.is_none();
        let kinds = form.kinds.as_ref().filter(|kinds| first && kinds.all.len() > 1);
        let Some(kinds) = kinds else { return false };
        let count = kinds.all.len();
        let by = match command {
            Some(Command::Accept) => 1,
            Some(Command::PreviousPane) => count - 1,
            _ => return false,
        };
        let next = (kinds.at + by) % count;
        self.choose_kind(next, true, window, cx);
        true
    }
}
