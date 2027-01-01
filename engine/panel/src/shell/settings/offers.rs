//! More that a row can do. The mouse has a button for each; the keyboard goes
//! through the same ones.

// spec: docs/specs/settings.md

use super::{
    parts::{act, does, Act, Control},
    Page, SettingsEvent,
};
use crate::ui::{Does, Ui};
use gpui::{Context, SharedString, Window};
use navgator_core::command::Command;

pub type Offer = (SharedString, Act);

/// These have a key of their own, which shows.
const IN_ITS_FILE: &str = "Open in its file";
const BUILT_IN: &str = "Built-in keys";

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
                let fix = Does::action(fix.clone(), None);
                all.push((fix.title(), does(fix)));
            }
            if problem.again {
                all.push(("Try again".into(), does(Command::Refresh)));
            }
        }
        all.extend(row.more.iter().cloned());
        if self.spot_of(row).is_some() {
            all.push((IN_ITS_FILE.into(), act(Self::open_in_file)));
        }
        all.extend(row.reset.clone().map(|reset| (BUILT_IN.into(), reset)));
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

    /// The buttons of the selected row that have no key of their own.
    fn stops(&self) -> Vec<SharedString> {
        let names = self.offers().into_iter().map(|(name, _)| name);
        names.filter(|name| ![IN_ITS_FILE, BUILT_IN].contains(&name.as_ref())).collect()
    }

    /// From a row to its buttons, then to the next row, and round at the end.
    pub(super) fn next_stop(&mut self, by: isize, cx: &mut Context<Self>) {
        let all = self.stops();
        let at = all.iter().position(|name| Some(name) == self.picked.as_ref());
        // The row itself stands before its buttons.
        let to = at.map_or(0, |at| at + 1).checked_add_signed(by);
        if let Some(to) = to.filter(|to| *to <= all.len()) {
            self.picked = to.checked_sub(1).map(|at| all[at].clone());
            return cx.notify();
        }
        self.picked = None;
        let next = self.next(self.at + usize::from(by > 0), by);
        let round = || match by > 0 {
            true => self.next(0, 1),
            false => self.next(self.parts.len(), -1),
        };
        self.walk_to(next.or_else(round), cx);
        if by < 0 {
            self.picked = self.stops().pop();
        }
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
            Some(Command::Actions | Command::More) => self.pick(1, cx),
            Some(Command::Less) => self.pick(-1, cx),
            Some(Command::NextPane) => self.next_stop(1, cx),
            Some(Command::PreviousPane) => self.next_stop(-1, cx),
            Some(Command::Back) => self.picked = None,
            Some(Command::MenuPick | Command::Press) => {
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
