//! The create sheet: a form whose first field understands what is typed or
//! pasted, with the kinds of things to create right below it. The best guess
//! for the selected item comes first. Another kind keeps what the user typed.

pub mod actions;
mod draw;
pub mod input;

use super::{
    form::{
        self,
        fields::Fields,
        plan::{Plan, Shape},
    },
    Form, Overlay, Shell,
};
use gpui::{Context, ScrollHandle, Window};
use input::{classify, pick_creator, primary_field_index, Detected};
use navgator_core::{
    command::Command,
    item::Item,
    plugin::{Action, Outlook, Values},
    problem::Problem,
};
use std::{collections::BTreeMap, sync::Arc};

pub type CreateSheet = Form;

/// What can be created here.
pub struct Kinds {
    pub all: Vec<Action>,
    pub at: usize,
    /// The user chose the kind, so the text does not change it any more.
    pinned: bool,
    pub detected: Detected,
    /// What the user said for each kind, for the way back.
    remembered: BTreeMap<usize, Values>,
}

/// The first field without a creator that wants a text.
const NOTHING: &str = "#text";

impl Shell {
    /// Open the create sheet, with this creator when `recipe` names one.
    pub(super) fn show_create_sheet(
        &mut self,
        recipe: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let near = self.list.read(cx).item().map(|item| Arc::new(item.clone()));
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
            return self.say("There is nothing to create here", window, cx);
        }
        let at = match recipe {
            Some(id) => match all.iter().position(|action| action.id == id) {
                Some(at) => at,
                None => {
                    let problem = Problem::new(format!("There is no way to create {id:?} here"));
                    return self.trouble(problem, window, cx);
                }
            },
            None => 0,
        };
        let sheet = Form {
            title: "New".into(),
            note: form::name(near.as_deref()),
            action: all[at].clone(),
            item: near,
            fields: Fields::new(
                Vec::new(),
                &Default::default(),
                ScrollHandle::new(),
                window,
                cx,
            ),
            outlook: Outlook::default(),
            problem: None,
            running: None,
            kinds: Some(Kinds {
                all,
                at,
                pinned: recipe.is_some(),
                detected: classify(""),
                remembered: BTreeMap::new(),
            }),
        };
        self.show_overlay(Overlay::Create(Box::new(sheet)), window, cx);
        self.show_kind(at, window, cx);
    }

    /// Put the fields of a kind into the sheet, around the text that is there.
    fn show_kind(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form() else { return };
        let Some(kinds) = &mut form.kinds else { return };
        kinds.at = at;
        form.action = kinds.all[at].clone();
        form.problem = None;
        let wanted = &form.action.fields;
        let first = primary_field_index(&form.action, &kinds.detected);
        let input = form.fields.all.first().and_then(|one| one.input.clone());
        let given = form::given(wanted);
        let mut plan = match first {
            Some(first) => Plan::of(&wanted[first]),
            None => Plan::new(NOTHING, "Name", Shape::Text),
        };
        // Its hint stands in the empty field, where the user looks first.
        plan.empty = placeholder(&plan).into();
        plan.hint = Default::default();
        let empty = plan.empty.clone();
        let old = input.clone();
        let scroll = form.fields.scroll.clone();
        let mut fields = Fields::new(Vec::new(), &given, scroll, window, cx);
        fields.add(plan, &given, input, window, cx);
        for (index, field) in wanted.iter().enumerate() {
            if Some(index) != first {
                fields.add(Plan::of(field), &given, None, window, cx);
            }
        }
        if let Some(mut said) = kinds.remembered.get(&at).cloned() {
            // The text of the first field is that of now.
            said.remove(&fields.all[0].plan.key);
            fields.fill(&said, window, cx);
        }
        if let Some(input) = old {
            input.update(cx, |input, cx| input.set_placeholder(empty, window, cx));
        }
        form.fields = fields;
        self.form_changed(window, cx);
        self.apply_focus(window, cx);
    }

    /// Another kind. What the user typed stays.
    pub(super) fn choose_kind(
        &mut self,
        at: usize,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.form().filter(|form| form.running.is_none()) else {
            return;
        };
        let said = form.values(cx);
        let Some(kinds) = &mut form.kinds else { return };
        kinds.pinned |= pinned;
        if kinds.at != at && at < kinds.all.len() {
            kinds.remembered.insert(kinds.at, said);
            self.show_kind(at, window, cx);
        }
        cx.notify();
    }

    /// Look what the text is, and take the kind that fits it best. `true` when
    /// that is another one.
    pub(super) fn kind_fits(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(form) = self.form() else {
            return false;
        };
        let Some(text) = form.fields.all.first().map(|first| first.text(cx)) else {
            return false;
        };
        let Some(kinds) = &mut form.kinds else {
            return false;
        };
        let detected = classify(&text);
        if detected == kinds.detected {
            return false;
        }
        kinds.detected = detected;
        let best = pick_creator(&kinds.all, &kinds.detected);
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
        let Some(form) = self.form() else {
            return false;
        };
        let first = form.fields.active == 0 && form.fields.suggestions.picked.is_none();
        let Some(kinds) = form.kinds.as_ref().filter(|kinds| kinds.all.len() > 1) else {
            return false;
        };
        let count = kinds.all.len();
        let next = match command {
            Some(Command::Accept) if first => (kinds.at + 1) % count,
            Some(Command::PreviousPane) if first => (kinds.at + count - 1) % count,
            _ => return false,
        };
        self.choose_kind(next, true, window, cx);
        true
    }
}

fn placeholder(plan: &Plan) -> String {
    match (plan.hint.as_ref(), plan.label.as_ref()) {
        ("", "" | "Name") => "Type a name, owner/name, URL, #12, or branch".to_string(),
        ("", label) => format!("{label}, or paste a repo, URL, #12, branch"),
        (hint, _) => hint.to_string(),
    }
}
