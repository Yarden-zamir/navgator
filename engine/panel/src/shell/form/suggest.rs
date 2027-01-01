//! What can follow in a field, for every form. A new question ends the one
//! before, and an answer that comes late belongs to nobody.

use gpui::ScrollHandle;
use navgator_core::plugin::{Cancel, Suggestion};
use std::sync::atomic::{AtomicU64, Ordering};

const MOST: usize = 50;

#[derive(Default)]
pub struct Suggestions {
    pub all: Vec<Suggestion>,
    pub picked: Option<usize>,
    /// The field that they are for.
    field: usize,
    turn: u64,
    cancel: Cancel,
    pub scroll: ScrollHandle,
}

impl Drop for Suggestions {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Suggestions {
    /// Another value or another field. The answer has to bring this number
    /// back; no two questions of the app have the same one.
    pub fn ask(&mut self, field: usize) -> u64 {
        static TURN: AtomicU64 = AtomicU64::new(1);
        self.cancel.cancel();
        self.turn = TURN.fetch_add(1, Ordering::Relaxed);
        self.picked = None;
        // For the same field, the old ones stay until the new ones are here.
        if self.field != field {
            self.all.clear();
            self.field = field;
        }
        self.turn
    }

    /// What ends the question of now.
    pub fn until(&mut self, cancel: Cancel) {
        self.cancel = cancel;
    }

    /// Whether this is the answer to the last question.
    pub fn hear(&mut self, turn: u64, mut all: Vec<Suggestion>) -> bool {
        if turn == self.turn {
            all.truncate(MOST);
            self.all = all;
            self.picked = None;
            self.scroll.scroll_to_item(0);
        }
        turn == self.turn
    }

    /// Up or down in the list. `false` at its ends, where the key goes on to
    /// the next field.
    pub fn step(&mut self, by: isize) -> bool {
        let next = match self.picked {
            None if by > 0 => Some(0),
            None => return false,
            Some(at) => at.checked_add_signed(by),
        };
        // Up from the first one leads back into the text.
        self.picked = next.filter(|at| *at < self.all.len());
        if let Some(at) = self.picked {
            self.scroll.scroll_to_item(at);
        }
        self.picked.is_some() || by < 0
    }

    /// Esc leaves the list first.
    pub fn leave(&mut self) -> bool {
        self.picked.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/forms.md#2
    #[test]
    fn a_late_answer_reaches_no_other_field() {
        let (mut list, cancel) = (Suggestions::default(), Cancel::default());
        let old = list.ask(0);
        list.until(cancel.clone());
        list.hear(old, vec![Suggestion::new("a")]);
        let new = list.ask(1);
        list.hear(old, vec![Suggestion::new("late")]);
        assert!(cancel.is_cancelled() && list.all.is_empty());
        list.hear(new, vec![Suggestion::new("b")]);
        list.ask(1);
        assert_eq!(list.all.len(), 1, "no gap while the user types on");
        // At both ends, the arrow is for the next field or for the one before.
        for (by, took, picked) in [
            (-1, false, None),
            (1, true, Some(0)),
            (1, false, None),
            (1, true, Some(0)),
            (-1, true, None),
            (-1, false, None),
        ] {
            assert_eq!((list.step(by), list.picked), (took, picked));
        }
    }
}
