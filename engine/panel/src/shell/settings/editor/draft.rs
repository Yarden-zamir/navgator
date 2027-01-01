//! What the user leaves in a form without saving it. It waits while the app runs,
//! and is there when the form opens again.

// spec: docs/specs/settings.md

use super::{Edit, Editor, EditorEvent};
use gpui::{App, Context, Window};
use navgator_core::{command::Chord, rebind::Owner};
use serde_json::Value;
use std::collections::BTreeMap;

pub struct Draft {
    edit: Edit,
    typed: Vec<(String, Value)>,
    /// Who had the new keys when the user gave them to this action.
    seen: BTreeMap<Chord, Vec<Owner>>,
}

impl Editor {
    /// Something stands in the form that is saved nowhere.
    pub(super) fn has_unsaved(&self, cx: &App) -> bool {
        match self.edit {
            Edit::Lookup => false,
            // What fits is saved already.
            Edit::Plugin(_) => self.fields.all.iter().any(|field| field.is_edited(cx)),
            _ => self.fields.typed(cx) != self.opened,
        }
    }

    /// Something is other than when the form opened.
    pub(in crate::shell) fn can_discard(&self, cx: &App) -> bool {
        self.has_unsaved(cx)
            || self.wrote.iter().any(|key| self.began.get(key) != self.known.get(key))
    }

    pub(super) fn take_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shared = self.shared.borrow();
        let Some(draft) = shared.drafts.iter().find(|one| one.edit == self.edit) else { return };
        self.fields.type_again(&draft.typed, window, cx);
        self.seen.clone_from(&draft.seen);
        self.is_draft = true;
    }

    /// The form goes: write what can be written and keep the rest. `true` when
    /// there is some.
    pub(in crate::shell) fn leave(&mut self, cx: &App) -> bool {
        self.write(cx);
        let unsaved = self.has_unsaved(cx);
        let mut shared = self.shared.borrow_mut();
        shared.drafts.retain(|one| one.edit != self.edit);
        if unsaved {
            let (edit, seen) = (self.edit.clone(), self.seen.clone());
            shared.drafts.push(Draft { edit, typed: self.fields.typed(cx), seen });
        }
        unsaved
    }

    /// The user closes the form, and hears when something waits in it.
    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        if self.leave(cx) {
            self.say(WAITS.to_string(), cx);
        }
        cx.emit(EditorEvent::Closed);
    }

    /// What stands in the form now is saved, or as it was.
    pub(super) fn settled(&mut self, cx: &App) {
        self.opened = self.fields.typed(cx);
        self.is_draft = false;
        self.shared.borrow_mut().drafts.retain(|one| one.edit != self.edit);
    }
}

pub(in crate::shell::settings) const WAITS: &str = "Not saved yet. Your changes wait in the form";
