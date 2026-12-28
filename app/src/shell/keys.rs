//! Where a keystroke goes.

use super::{settings::Took, Overlay, PaneId, Shell};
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
            let handled = this
                .update(cx, |this, cx| this.on_key(&event.keystroke, window, cx))
                .unwrap_or(false);
            if handled {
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
        if self.overlay.is_some() {
            return self.overlay_key(keystroke, &chords, window, cx);
        }
        let list = self.pane == PaneId::List;
        if list {
            if self.list.read(cx).editing().is_some() {
                return self
                    .list
                    .update(cx, |list, cx| list.edit_key(&chords[0], window, cx));
            }
            let search = self.list.read(cx).search.clone();
            let took = search.update(cx, |search, cx| search.on_key(&chords[0], window, cx));
            if took {
                return true;
            }
        }
        let place = if list { Where::List } else { Where::Preview };
        if self.is_for_text(place, &chords, window, cx) {
            return false;
        }
        match self.bound(place, &chords, cx) {
            Some(Bound::Command(command)) => {
                // Commands have no tree; there the arrows move in the text.
                let text = matches!(command, Command::Fold | Command::LookInside)
                    && self.list.read(cx).choice().is_some();
                if !text {
                    self.command(command, window, cx);
                }
                !text
            }
            Some(Bound::Action(id)) => {
                self.start_named(&id, window, cx);
                true
            }
            Some(Bound::Off) => false,
            None if !list && self.types_on(keystroke, window, cx) => true,
            None if !list && self.preview_of(self.pane).read(cx).takes_keys(window, cx) => false,
            None if !list => self.preview_key(&chords[0], window, cx),
            None => false,
        }
    }

    /// A page has its own Copy, and so has a text with a selection.
    fn is_for_text(
        &self,
        place: Where,
        chords: &[Chord],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(
            self.bound(place, chords, cx),
            Some(Bound::Command(Command::Copy))
        ) {
            return false;
        }
        if place == Where::List {
            let input = self.list.read(cx).search.read(cx).input.clone();
            return !input.read(cx).selected_value().is_empty();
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
        let held = keystroke.modifiers;
        let text = keystroke.key_char.clone();
        let text = text.filter(|text| !text.trim().is_empty() && !text.contains(char::is_control));
        let (Some(text), false) = (text, held.platform || held.control || held.function) else {
            return false;
        };
        if self.preview_of(self.pane).read(cx).has_page_focus(cx) {
            return false;
        }
        self.focus(PaneId::List, window, cx);
        self.list
            .update(cx, |list, cx| list.type_on(text, window, cx));
        true
    }

    pub(super) fn bound(
        &self,
        place: Where,
        chords: &[Chord],
        cx: &Context<Self>,
    ) -> Option<Bound> {
        let keymap = &Ui::get(cx).keymap;
        chords
            .iter()
            .find_map(|chord| keymap.find(place, chord))
            .cloned()
    }

    /// The arrows scroll the preview. A website takes them itself.
    fn preview_key(&mut self, chord: &Chord, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let lines = match chord.to_string().as_str() {
            "up" => -2.,
            "down" => 2.,
            "pageup" => -20.,
            "pagedown" => 20.,
            "cmd+up" => -1e6,
            "cmd+down" => 1e6,
            "left" | "right" => {
                let by = if chord.key == "left" { -1 } else { 1 };
                let preview = self.preview_of(self.pane).clone();
                preview.update(cx, |preview, cx| preview.turn(by, cx));
                return true;
            }
            _ => return false,
        };
        let preview = self.preview_of(self.pane).clone();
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
        let took = match &self.overlay {
            Some(Overlay::Settings(page)) => {
                let page = page.clone();
                Some(page.update(cx, |page, cx| page.on_key(chords, window, cx)))
            }
            Some(Overlay::Actions(menu)) => menu
                .editor
                .clone()
                .map(|editor| editor.update(cx, |editor, cx| editor.on_key(chords, window, cx))),
            _ => None,
        };
        if let Some(took) = took {
            match took {
                Took::Yes => return true,
                Took::Text => return false,
                Took::No => {}
            }
        }
        let place = match &self.overlay {
            Some(Overlay::Form(_) | Overlay::Create(_)) => Where::Form,
            Some(Overlay::Actions(menu)) if menu.editor.is_some() => Where::Form,
            _ => Where::Menu,
        };
        let command = match self.bound(place, chords, cx) {
            Some(Bound::Command(command)) => Some(command),
            _ => None,
        };
        match command {
            Some(Command::Back) => {
                self.back(window, cx);
                return true;
            }
            Some(Command::Leave) => {
                self.dismiss(false, window, cx);
                return true;
            }
            Some(Command::Bigger | Command::Smaller | Command::NormalSize) => {
                self.command(command.expect("it is one of these"), window, cx);
                return true;
            }
            _ => {}
        }
        if let Some(Overlay::Form(_) | Overlay::Create(_)) = self.overlay {
            return self.form_key(command, &chords[0], window, cx);
        }
        if let Some(Overlay::Actions(_)) = self.overlay {
            return self.action_menu_key(command, keystroke, &chords[0], window, cx);
        }
        self.menu_key(command, keystroke, &chords[0], window, cx);
        // Nothing below a menu takes keys.
        true
    }
}
