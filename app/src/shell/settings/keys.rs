//! What a key does in the settings.

use super::{keymap::Recording, parts::Act, Page, Section};
use crate::{shell::form::recorder, ui::Ui};
use gpui::{App, Context, Window};
use navgator_core::command::{Bound, Chord, Command, Where};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    Yes,
    /// The text field with the keyboard gets it.
    Text,
    /// Nothing for the page. The shell may know it.
    No,
}

/// The command of a key. The first place that knows it wins.
pub(super) fn command_at(places: &[Where], chords: &[Chord], cx: &App) -> Option<Command> {
    let keymap = &Ui::get(cx).keymap;
    places.iter().find_map(|place| {
        chords.iter().find_map(|chord| match keymap.find(*place, chord) {
            Some(Bound::Command(command)) if command.place() == *place => Some(*command),
            _ => None,
        })
    })
}

impl Page {
    pub fn on_key(
        &mut self,
        chords: &[Chord],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Took {
        if let (Some(editor), None) = (self.editor.clone(), &self.recording) {
            return editor.update(cx, |editor, cx| editor.on_key(chords, window, cx));
        }
        let command = command_at(recorder::IN_SETTINGS, chords, cx);
        let took = match &self.recording {
            None => self.command(command, window, cx),
            Some(Recording::Taken { .. }) => {
                if let Some(yes) = recorder::answer(command) {
                    self.answer(yes, cx);
                }
                Took::Yes
            }
            Some(_) => {
                self.recorded(chords, cx);
                Took::Yes
            }
        };
        self.focus(window, cx);
        cx.notify();
        took
    }

    fn command(
        &mut self,
        command: Option<Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Took {
        let Some(command) = command else {
            return Took::Text;
        };
        let row = self.row().cloned().unwrap_or_default();
        match command {
            Command::Bigger | Command::Smaller | Command::NormalSize | Command::Leave => {
                return Took::No;
            }
            Command::Back if !self.back(window, cx) => return Took::No,
            Command::MenuUp => self.walk(-1, cx),
            Command::MenuDown => self.walk(1, cx),
            Command::MenuPick => self.run(row.main(), window, cx),
            Command::Undo => self.step(false, cx),
            Command::Redo => self.step(true, cx),
            // In a search the key belongs to the text.
            Command::Remove if self.searches() => return Took::Text,
            Command::Remove => self.run(row.remove, window, cx),
            Command::MoveUp => self.shift(-1, cx),
            Command::MoveDown => self.shift(1, cx),
            Command::NextPane => self.next_section(1, window, cx),
            Command::PreviousPane => self.next_section(-1, window, cx),
            Command::Less | Command::More => {
                let turn = row.turn(if command == Command::Less { -1 } else { 1 });
                if turn.is_none() {
                    return Took::Text;
                }
                self.run(turn, window, cx);
            }
            // Commands of the panes sleep here; the rest is text.
            _ => {}
        }
        Took::Yes
    }

    fn run(&mut self, act: Option<Act>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(act) = act {
            act(self, window, cx);
        }
    }

    /// One step back. `false` when there is none, so the page can close.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.searches() {
            self.clear_search(window, cx);
            self.problem = None;
        } else if self.pressed.take().is_none() && !std::mem::take(&mut self.sure) {
            return false;
        }
        self.refresh(cx);
        true
    }

    fn walk(&mut self, by: isize, cx: &mut Context<Self>) {
        self.sure = false;
        if let Some(next) = self.next(self.at + usize::from(by > 0), by) {
            self.at = next;
            // The title above the first row belongs to it.
            let first = self.next(next, -1).is_none();
            self.scroll.scroll_to_item(if first { 0 } else { next });
        }
        self.refresh(cx);
    }

    fn next_section(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = Section::ALL.len() as isize;
        let next = (self.section as isize + by).rem_euclid(count);
        self.open(Section::ALL[next as usize], window, cx);
    }
}
