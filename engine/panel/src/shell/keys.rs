//! Where a keystroke goes.

// spec: docs/specs/keys.md

use super::{form::recorder, settings::Took, Overlay, PaneId, Shell};
use crate::{keys, ui::Ui};
use gpui::{Context, Keystroke, Subscription, WeakEntity, Window};
use gpui_base::TextSelection;
use navgator_core::command::{Bound, Chord, Command, Where};

impl Shell {
    /// Every keystroke of the window comes here before any widget sees it.
    pub(super) fn intercept_keys(
        this: &WeakEntity<Self>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        let this = this.clone();
        let mine = window.window_handle();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != mine {
                return;
            }
            let took = this.update(cx, |this, cx| this.on_key(&event.keystroke, window, cx));
            if took.unwrap_or(false) {
                cx.stop_propagation();
            }
        })
    }

    /// `false` lets the widget with the focus have the key.
    pub fn on_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.unhold(cx);
        let chords = keys::chords(keystroke);
        if matches!(self.overlay, Some(Overlay::Record(_))) {
            self.recorded(&chords, window, cx);
            return true;
        }
        if self.overlay.is_some() {
            return self.overlay_key(keystroke, &chords, window, cx);
        }
        let list = self.pane == PaneId::List;
        if list {
            if self.list.read(cx).editing().is_some() {
                return self.list.update(cx, |list, cx| list.edit_key(&chords[0], window, cx));
            }
            let search = self.list.read(cx).search.clone();
            if search.update(cx, |search, cx| search.on_key(&chords[0], window, cx)) {
                return true;
            }
        }
        match self.bound(if list { Where::List } else { Where::Preview }, &chords, cx) {
            Some(Bound::Command(Command::Copy)) if self.is_for_text(window, cx) => false,
            // Commands have no tree; there the arrows move in the text.
            Some(Bound::Command(Command::Fold | Command::LookInside))
                if self.list.read(cx).choice().is_some() =>
            {
                false
            }
            Some(Bound::Command(command)) => {
                self.command(command, window, cx);
                true
            }
            Some(Bound::Action(name)) => {
                self.start_named(&name, window, cx);
                true
            }
            Some(Bound::Off) => false,
            None if list => false,
            None => {
                self.types_on(keystroke, window, cx)
                    || !self.preview_of(self.pane).read(cx).takes_keys(window, cx)
                        && self.preview_key(&chords[0], window, cx)
            }
        }
    }

    /// A page has its own Copy, and so has a text with a selection.
    fn is_for_text(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.pane == PaneId::List {
            let search = self.list.read(cx).search.read(cx);
            return !search.input.read(cx).selected_value().is_empty();
        }
        self.preview_of(self.pane).read(cx).has_page_focus(cx)
            || TextSelection::has_selection(window, cx)
    }

    /// Letters mean nothing in a preview, so they go on with the search. A page
    /// takes them itself.
    fn types_on(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = keystroke.key_char.clone().filter(|text| !text.trim().is_empty());
        let types = keys::types(keystroke) && !keystroke.modifiers.function;
        let Some(text) = text.filter(|_| types) else { return false };
        if self.preview_of(self.pane).read(cx).has_page_focus(cx) {
            return false;
        }
        self.focus(PaneId::List, window, cx);
        self.list.update(cx, |list, cx| list.type_on(text, window, cx));
        true
    }

    fn bound(&self, place: Where, chords: &[Chord], cx: &Context<Self>) -> Option<Bound> {
        let keymap = &Ui::get(cx).keymap;
        chords.iter().find_map(|chord| keymap.find(place, chord)).cloned()
    }

    /// The arrows scroll the preview. A website takes them itself.
    fn preview_key(&mut self, chord: &Chord, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let preview = self.preview_of(self.pane).clone();
        let lines = match chord.to_string().as_str() {
            "up" => -2.,
            "down" => 2.,
            "pageup" => -20.,
            "pagedown" => 20.,
            "cmd+up" | "home" => -1e6,
            "cmd+down" | "end" => 1e6,
            side @ ("left" | "right") => {
                let by = if side == "left" { -1 } else { 1 };
                preview.update(cx, |preview, cx| preview.turn(by, cx));
                return true;
            }
            _ => return false,
        };
        preview.update(cx, |preview, cx| preview.scroll_by(lines, window, cx));
        true
    }

    fn overlay_key(
        &mut self,
        keystroke: &Keystroke,
        chords: &[Chord],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (place, took) = match &self.overlay {
            Some(Overlay::Settings(page)) => {
                let took = page.clone().update(cx, |page, cx| page.on_key(chords, window, cx));
                (Where::Menu, took)
            }
            Some(Overlay::Menu(menu)) => match menu.editor().cloned() {
                Some(editor) => {
                    let took = editor.update(cx, |editor, cx| editor.on_key(chords, window, cx));
                    (Where::Form, took)
                }
                None => (Where::Menu, Took::No),
            },
            Some(Overlay::Form(_)) => (Where::Form, Took::No),
            _ => (Where::Menu, Took::No),
        };
        if took != Took::No {
            return took == Took::Yes;
        }
        let command = match (self.bound(place, chords, cx), place) {
            (Some(Bound::Command(command)), _) => Some(command),
            (_, Where::Form) => recorder::command_in_form(chords, cx),
            // What is above the panes scrolls and moves with the keys of the list.
            _ => recorder::command_at(&[Where::Settings, Where::List], chords, cx),
        };
        match (command, &self.overlay) {
            // These work in every dialog.
            (
                Some(
                    command @ (Command::Back
                    | Command::Leave
                    | Command::Bigger
                    | Command::Smaller
                    | Command::NormalSize),
                ),
                _,
            ) => self.command(command, window, cx),
            (_, Some(Overlay::Form(_))) => return self.form_key(command, &chords[0], window, cx),
            (_, Some(Overlay::Menu(_))) => {
                self.menu_key(command, keystroke, &chords[0], window, cx);
            }
            _ => self.dialog_key(command, &chords[0], window, cx),
        }
        // Nothing below a dialog takes keys.
        true
    }
}
