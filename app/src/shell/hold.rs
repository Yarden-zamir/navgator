//! Hold a modifier to see the keys that use it.

use super::Shell;
use crate::{keys, ui::Ui};
use gpui::{Context, Modifiers, ModifiersChangedEvent, Window};
use navgator_core::command::Mods;

#[derive(Default)]
pub struct Hold {
    held: Option<Mods>,
    /// Down since before the panel showed. It counts after its release.
    ignore: Option<Mods>,
}

/// Shift alone types capitals and shows nothing.
fn telling(held: Modifiers) -> Option<Mods> {
    let mods = keys::mods(held);
    (mods.cmd || mods.ctrl || mods.alt).then_some(mods)
}

impl Hold {
    pub fn start(&mut self, held: Modifiers) {
        self.held = None;
        self.ignore = telling(held);
    }
}

impl Shell {
    pub(super) fn modifiers(
        &mut self,
        event: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = telling(event.modifiers);
        if self.hold.ignore.is_some() && next == self.hold.ignore {
            return;
        }
        self.hold.ignore = None;
        if next == self.hold.held {
            return;
        }
        self.hold.held = next;
        match next {
            None => self.unhold(cx),
            // At once: a wait feels like a slow app.
            Some(_) => Ui::change(cx, |ui| ui.held = next),
        }
    }

    /// Show no keys, for example because one was pressed.
    pub(super) fn unhold(&mut self, cx: &mut Context<Self>) {
        if Ui::get(cx).held.is_some() {
            Ui::change(cx, |ui| ui.held = None);
        }
    }
}
