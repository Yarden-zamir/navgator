//! What a key does in the settings.

use super::{keymap::Recording, Page, Section};
use crate::ui::Ui;
use gpui::{Context, Window};
use navgator_core::{
    command::{Bound, Chord, Command, Mods, Where},
    problem::Problem,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    Yes,
    /// The text field with the keyboard gets it.
    Text,
    /// Nothing for the page. The shell may know it.
    No,
}

/// The key alone would type a letter into the search.
fn types(chord: &Chord) -> bool {
    let Mods { cmd, ctrl, alt, .. } = chord.mods;
    !(cmd || ctrl || alt) && (chord.key.chars().count() == 1 || chord.key == "space")
}

impl Page {
    /// The command of a key: that of the innermost place wins.
    fn command_of(&self, chords: &[Chord], cx: &Context<Self>) -> Option<Command> {
        let keymap = &Ui::get(cx).keymap;
        let places: &[Where] = if self.editor.is_some() {
            &[Where::Form, Where::Always]
        } else {
            &[Where::Settings, Where::Menu, Where::Always]
        };
        places.iter().find_map(|place| {
            chords
                .iter()
                .find_map(|chord| match keymap.find(*place, chord) {
                    Some(Bound::Command(command)) if command.place() == *place => Some(*command),
                    _ => None,
                })
        })
    }

    pub fn on_key(
        &mut self,
        chords: &[Chord],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Took {
        let command = self.command_of(chords, cx);
        match &self.recording {
            Some(Recording::Taken { .. }) => {
                match command {
                    Some(Command::MenuPick) => self.take_key(window, cx),
                    Some(Command::Back) => {
                        self.recording = None;
                        self.focus(window, cx);
                    }
                    _ => {}
                }
                cx.notify();
                return Took::Yes;
            }
            Some(recording) => {
                let chord = chords[0].clone();
                if chord.key == "escape" && chord.mods == Mods::default() {
                    self.stop_recording();
                    self.focus(window, cx);
                } else if *recording != Recording::Find && types(&chord) {
                    let problem = Problem::new(format!("{} alone types text", chord.signs()))
                        .because("Hold ⌘, ⌥ or ⌃ with it.");
                    self.stop_recording();
                    self.finish(Err(problem));
                    self.focus(window, cx);
                } else {
                    self.recorded(chord, window, cx);
                }
                cx.notify();
                return Took::Yes;
            }
            None => {}
        }
        match command {
            Some(Command::Bigger | Command::Smaller | Command::NormalSize | Command::Leave) => {
                return Took::No;
            }
            Some(Command::Back) => {
                return if self.back(window, cx) {
                    Took::Yes
                } else {
                    Took::No
                };
            }
            _ => {}
        }
        if self.editor.is_some() {
            self.form_key(command, &chords[0], window, cx)
        } else {
            self.row_key(command, window, cx)
        }
    }

    /// One step back. `false` when there is none, so the page can close.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.editor.is_some() {
            self.leave_editor(cx);
        } else if self.searches() {
            self.clear_search(window, cx);
            self.refresh(cx);
        } else if self.pressed.take().is_some() || self.sure.take().is_some() {
            self.refresh(cx);
        } else {
            return false;
        }
        self.focus(window, cx);
        true
    }

    fn row_key(
        &mut self,
        command: Option<Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Took {
        let row = self.row().cloned();
        let row = row.as_ref();
        match command {
            Some(Command::MenuUp) => self.walk(-1, cx),
            Some(Command::MenuDown) => self.walk(1, cx),
            Some(Command::MenuPick) => {
                if let Some(act) = row.and_then(|row| row.main()) {
                    act(self, window, cx);
                }
            }
            Some(Command::Undo) => self.step(false, cx),
            Some(Command::Redo) => self.step(true, cx),
            // In a search the key belongs to the text.
            Some(Command::Remove) if self.searches() => return Took::Text,
            Some(Command::Remove) => {
                if let Some(act) = row.and_then(|row| row.remove.clone()) {
                    act(self, window, cx);
                }
            }
            Some(command @ (Command::MoveUp | Command::MoveDown)) => {
                let by = if command == Command::MoveUp { -1 } else { 1 };
                if let Some(shift) = row.and_then(|row| row.shift.clone()) {
                    shift(self, by, window, cx);
                }
            }
            Some(command @ (Command::NextPane | Command::PreviousPane)) => {
                let by = if command == Command::NextPane { 1 } else { -1 };
                self.next_section(by, window, cx);
            }
            Some(Command::FocusList) => self.focus(window, cx),
            Some(command @ (Command::Less | Command::More)) => {
                let by = if command == Command::Less { -1 } else { 1 };
                match row.and_then(|row| row.turn(by)) {
                    Some(act) => act(self, window, cx),
                    None if row
                        .is_some_and(|row| matches!(row.control, super::Control::Themes)) =>
                    {
                        let at = self.theme_at() as isize + by;
                        if at >= 0 {
                            self.use_theme(at as usize, cx);
                        }
                    }
                    None => return Took::Text,
                }
            }
            // Commands of the panes sleep here; the rest is text.
            Some(_) => {}
            None => return Took::Text,
        }
        Took::Yes
    }

    fn walk(&mut self, by: isize, cx: &mut Context<Self>) {
        let rows = |at: &usize| matches!(self.parts.get(*at), Some(super::Part::Row(_)));
        let next = if by < 0 {
            (0..self.at).rev().find(rows)
        } else {
            (self.at + 1..self.parts.len()).find(rows)
        };
        self.sure = None;
        if let Some(next) = next {
            self.at = next;
            // The title above the first row belongs to it.
            let first = !(0..next).any(|at| matches!(self.parts[at], super::Part::Row(_)));
            self.scroll.scroll_to_item(if first { 0 } else { next });
        }
        self.refresh(cx);
    }

    fn next_section(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let all = Section::ALL;
        let at = all.iter().position(|one| *one == self.section).unwrap_or(0);
        let next = (at as isize + by).rem_euclid(all.len() as isize) as usize;
        self.open(all[next], window, cx);
    }

    fn form_key(
        &mut self,
        command: Option<Command>,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Took {
        let Some(editor) = &mut self.editor else {
            return Took::No;
        };
        let plain = chord.mods == Mods::default();
        let fields = &mut editor.fields;
        let (typed, picked, count) = (
            fields.input().is_some(),
            fields.picked,
            fields.suggestions.len(),
        );
        let lookup = editor.edit == super::editor::Edit::Lookup;
        match (command, chord.key.as_str()) {
            (Some(Command::Confirm), _) => match picked {
                Some(at) => self.accept(at, window, cx),
                None if lookup => self.accept(0, window, cx),
                None => self.save(window, cx),
            },
            (Some(Command::Accept), _) if picked.is_some() => {
                self.accept(picked.unwrap_or(0), window, cx);
            }
            (_, "down") if plain && count > 0 => {
                fields.picked = Some(picked.map_or(0, |at| (at + 1) % count));
            }
            (_, "up") if plain && picked.is_some() => {
                fields.picked = picked.and_then(|at| at.checked_sub(1));
            }
            (Some(Command::Accept), _) => self.go_to_field(1, window, cx),
            (_, "down") if plain => self.go_to_field(1, window, cx),
            (Some(Command::PreviousPane), _) => self.go_to_field(-1, window, cx),
            (_, "up") if plain => self.go_to_field(-1, window, cx),
            (_, "left") if plain && !typed => self.turn_field(-1, window, cx),
            (_, "right") if plain && !typed => self.turn_field(1, window, cx),
            (_, "space") if plain && !typed => self.flip_field(window, cx),
            _ if typed => return Took::Text,
            _ => {}
        }
        cx.notify();
        Took::Yes
    }

    fn go_to_field(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.fields.walk(by);
        }
        self.follow.set(true);
        self.field_changed(window, cx);
        self.focus(window, cx);
    }

    pub(super) fn turn_field(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.fields.turn(by);
        }
        self.field_changed(window, cx);
        self.focus(window, cx);
    }

    /// Space: in or out for one of many, on or off for a switch.
    fn flip_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            let active = editor.fields.active;
            if let Some(field) = editor.fields.all.get_mut(active) {
                match &field.plan.shape {
                    super::fields::Shape::Many(_) => field.flip(field.at),
                    super::fields::Shape::One(all) => {
                        let at = all.iter().position(|(value, _)| *value == field.value);
                        let next = at.map_or(0, |at| (at + 1) % all.len());
                        field.value = all[next].0.clone();
                    }
                    _ => {}
                }
            }
        }
        self.field_changed(window, cx);
    }
}
