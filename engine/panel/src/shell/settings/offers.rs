//! More that a row can do. The mouse has a button for each; the keyboard goes
//! through the same ones.

// spec: docs/specs/settings.md

use super::{
    parts::{Act, Control},
    Page, SettingsEvent,
};
use crate::ui::{Does, Ui};
use gpui::{Context, SharedString, Window};
use navgator_core::command::Command;
use std::rc::Rc;

pub type Offer = (SharedString, Act);

/// Leave it to the shell, once the page is done with its own work.
pub(super) fn run(does: impl Into<Does>, window: &mut Window, cx: &mut Context<Page>) {
    let does = does.into();
    window.defer(cx, move |window, cx| Ui::run(&does, window, cx));
}

impl Page {
    /// What the selected row can do beside what Enter and the arrows do.
    pub fn offers(&self) -> Vec<Offer> {
        let Some(row) = self.row() else { return Vec::new() };
        let mut all = Vec::new();
        let failed = self.problem.as_ref().filter(|(key, _)| *key == row.key);
        for problem in failed.map(|(_, problem)| problem).into_iter().chain(&row.problem) {
            for fix in &problem.fixes {
                let does = Does::action(fix.clone(), None);
                let name = does.title();
                let fix: Act = Rc::new(move |_, window, cx| run(does.clone(), window, cx));
                all.push((name, fix));
            }
            if problem.again {
                let again: Act = Rc::new(|_, window, cx| run(Command::Refresh, window, cx));
                all.push(("Try again".into(), again));
            }
        }
        all.extend(row.more.iter().cloned());
        all.extend(row.reset.clone().map(|reset| ("Built-in keys".into(), reset)));
        // The key for one key is the last one, and in a search that key belongs
        // to the text.
        let keys = row.chords();
        if keys.len() > 1 || self.searches() {
            all.extend(keys.iter().filter_map(|key| {
                let remove = key.remove.clone()?;
                Some((format!("Remove {}", key.chord.signs()).into(), remove))
            }));
        }
        let is_keys = matches!(row.control, Control::Keys(_));
        if let Some(remove) = row.remove.clone().filter(|_| self.searches() && !is_keys) {
            all.push(("Remove".into(), remove));
        }
        all
    }

    /// Go to the next one, or with `by` below zero to the one before.
    pub(super) fn pick(&mut self, by: isize, cx: &mut Context<Self>) {
        let all = self.offers();
        let count = all.len() as isize;
        let at = all.iter().position(|(name, _)| Some(name) == self.picked.as_ref());
        let next = at.map_or(0, |at| (at as isize + by).rem_euclid(count.max(1)));
        self.picked = all.get(next as usize).map(|(name, _)| name.clone());
        self.scroll.scroll_to_item(self.at);
        cx.notify();
    }

    /// A key while a button is picked. `None` when it is for the page.
    pub(super) fn picked_key(
        &mut self,
        command: Option<Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        let picked = self.picked.clone()?;
        match command {
            Some(Command::Actions | Command::More | Command::NextPane) => self.pick(1, cx),
            Some(Command::Less | Command::PreviousPane) => self.pick(-1, cx),
            Some(Command::Back) => self.picked = None,
            Some(Command::MenuPick) => {
                self.picked = None;
                // It can be gone by now, and then nothing else happens.
                if let Some((_, act)) = self.offers().into_iter().find(|(name, _)| *name == picked)
                {
                    act(self, window, cx);
                }
            }
            _ => {
                self.picked = None;
                return None;
            }
        }
        Some(())
    }

    /// The mouse or the key asks for them.
    pub(super) fn show_offers(&mut self, cx: &mut Context<Self>) {
        self.picked = None;
        self.pick(0, cx);
        if self.picked.is_none() {
            cx.emit(SettingsEvent::Say("This row has nothing more to choose from".to_string()));
        }
    }
}
