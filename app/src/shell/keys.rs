//! Where a keystroke goes.

use super::{settings::Took, Overlay, PaneId, Shell};
use crate::{keys, ui::Ui};
use gpui::{Context, Keystroke, Subscription, WeakEntity, Window};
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
        match self.bound(place, &chords, cx) {
            Some(Bound::Command(command)) => {
                // Commands have no tree; there the arrows move in the text.
                let text = matches!(command, Command::Fold | Command::Unfold)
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
            None if !list && self.preview.read(cx).takes_keys(window, cx) => false,
            None if !list => self.preview_key(&chords[0], window, cx),
            None => false,
        }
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
            // Left goes back to where the user came from.
            "left" => {
                self.focus(PaneId::List, window, cx);
                return true;
            }
            _ => return false,
        };
        self.preview
            .update(cx, |preview, cx| preview.scroll_by(lines, window, cx));
        true
    }

    fn overlay_key(
        &mut self,
        keystroke: &Keystroke,
        chords: &[Chord],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // When recording a shortcut in the action editor, capture every keystroke
        // before global commands like Escape or Cmd+W intercept it.
        if let Some(Overlay::Actions(menu)) = &self.overlay {
            if menu.editor.as_ref().is_some_and(|e| e.recording_key) {
                return self.action_menu_key(None, keystroke, &chords[0], window, cx);
            }
        }
        if let Some(Overlay::Settings(page)) = &self.overlay {
            let took = page
                .clone()
                .update(cx, |page, cx| page.on_key(chords, window, cx));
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
        if let Some(Overlay::Form(_)) = self.overlay {
            return self.form_key(command, &chords[0], window, cx);
        }
        if let Some(Overlay::Create(_)) = self.overlay {
            return self.create_key(command, &chords[0], window, cx);
        }
        if let Some(Overlay::Actions(_)) = self.overlay {
            return self.action_menu_key(command, keystroke, &chords[0], window, cx);
        }
        self.menu_key(command, keystroke, &chords[0], window, cx);
        // Nothing below a menu takes keys.
        true
    }
}
