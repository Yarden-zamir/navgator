//! What a key does in the settings.

use super::{
    keymap::Recording,
    parts::{Act, Control},
    Page, Section,
};
use crate::shell::form::recorder::{self, command_at};
use gpui::{App, Context, Window};
use navgator_core::command::{Chord, Command, Where};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    Yes,
    /// The text field with the keyboard gets it.
    Text,
    /// Nothing for the page. The shell may know it.
    No,
}

impl Page {
    pub fn on_key(
        &mut self,
        chords: &[Chord],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Took {
        self.over = None;
        let records = match &self.editor {
            Some(editor) => editor.read(cx).fields.asks.is_some(),
            None => self.recording.is_some(),
        };
        let section = match command_at(&[Where::Always], chords, cx) {
            Some(Command::NextTab) if !records => 1,
            Some(Command::PreviousTab) if !records => -1,
            _ => 0,
        };
        if section != 0 {
            self.next_section(section, window, cx);
            self.focus(window, cx);
            return Took::Yes;
        }
        if let (Some(editor), None) = (self.editor.clone(), &self.recording) {
            return editor.update(cx, |editor, cx| editor.on_key(chords, window, cx));
        }
        let command = command_at(recorder::IN_SETTINGS, chords, cx);
        let command = command.or_else(|| self.command_of_the_list(chords, cx));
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

    /// A long section is a list too, so the keys of the list walk and fold it.
    fn command_of_the_list(&self, chords: &[Chord], cx: &App) -> Option<Command> {
        let command = command_at(&[Where::List], chords, cx)?;
        let fits = match command {
            Command::PageUp | Command::PageDown => true,
            // Alone, it goes to the start of the text.
            Command::First | Command::Last => !self.searches() || chords[0].mods.cmd,
            // In a search nothing folds, and the key selects its text.
            Command::FoldAll | Command::UnfoldAll => !self.searches(),
            _ => false,
        };
        fits.then_some(command)
    }

    fn command(
        &mut self,
        command: Option<Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Took {
        if self.picked_key(command, window, cx).is_some() {
            return Took::Yes;
        }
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
            Command::PageUp => self.walk_page(-1, cx),
            Command::PageDown => self.walk_page(1, cx),
            Command::First => self.walk_to(self.next(0, 1), cx),
            Command::Last => self.walk_to(self.next(self.parts.len(), -1), cx),
            Command::FoldAll => self.fold_all(false, cx),
            Command::UnfoldAll => self.fold_all(true, cx),
            Command::MenuPick => self.run(row.main(), window, cx),
            // It types only where a text has begun.
            Command::Press if self.searches() => return Took::Text,
            Command::Press => match &row.control {
                Control::Step { .. } | Control::Themes => {}
                Control::Switch { turn, .. } => self.run(Some(turn.clone()), window, cx),
                _ => self.run(row.main(), window, cx),
            },
            Command::Actions => self.show_offers(cx),
            Command::OpenInFile => self.open_in_file(cx),
            Command::Undo => self.step(false, cx),
            Command::Redo => self.step(true, cx),
            // In a search the key belongs to the text.
            Command::Remove if self.searches() => return Took::Text,
            Command::Remove => self.run(row.remove, window, cx),
            Command::Reset => self.run(row.reset, window, cx),
            Command::MoveUp => self.shift(-1, cx),
            Command::MoveDown => self.shift(1, cx),
            Command::NextPane => self.next_stop(1, cx),
            Command::PreviousPane => self.next_stop(-1, cx),
            Command::Less | Command::More => {
                let by = if command == Command::Less { -1 } else { 1 };
                match (row.turn(by), row.within) {
                    (Some(turn), _) => turn(self, window, cx),
                    // As in the list: fold, or go to what holds it.
                    (None, Some(heading)) if by < 0 => self.select(&heading, cx),
                    _ => return Took::Text,
                }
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
        if let Some(row) = self.came_from.take() {
            self.open(Section::Plugins, window, cx);
            self.select(&row, cx);
            return true;
        } else if self.searches() {
            self.clear_search(window, cx);
            self.problem = None;
        } else if self.pressed.is_some() {
            self.forget_pressed(cx);
            return true;
        } else if !std::mem::take(&mut self.sure) {
            return false;
        }
        self.refresh(cx);
        true
    }

    fn walk(&mut self, by: isize, cx: &mut Context<Self>) {
        self.walk_to(self.next(self.at + usize::from(by > 0), by), cx);
    }

    /// The furthest row within one view of this one.
    fn walk_page(&mut self, by: isize, cx: &mut Context<Self>) {
        let top = |at: usize| self.scroll.bounds_for_item(at).map(|bounds| bounds.top());
        let page = self.scroll.bounds().size.height * 0.9;
        let mut to = None;
        while let Some(next) = self.next(to.unwrap_or(self.at) + usize::from(by > 0), by) {
            let far = top(next).zip(top(self.at)).is_none_or(|(a, b)| (a - b).abs() > page);
            if far && to.is_some() {
                break;
            }
            to = Some(next);
        }
        self.walk_to(to, cx);
    }

    pub(super) fn walk_to(&mut self, to: Option<usize>, cx: &mut Context<Self>) {
        if let Some(to) = to {
            self.at = to;
            // The title above the first row belongs to it.
            let first = self.next(to, -1).is_none();
            self.scroll.scroll_to_item(if first { 0 } else { to });
        }
        // Only a question that waited for its second key says something else now.
        if std::mem::take(&mut self.sure) {
            self.refresh(cx);
        }
        cx.notify();
    }

    fn next_section(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = Section::ALL.len() as isize;
        let next = (self.section as isize + by).rem_euclid(count);
        self.open(Section::ALL[next as usize], window, cx);
    }
}
