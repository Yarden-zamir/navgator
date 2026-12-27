//! Hold a modifier to see the keys that use it.

use super::Shell;
use crate::{keys, ui::Ui};
use gpui::{Context, Modifiers, ModifiersChangedEvent, Task, Window};
use navgator_core::command::Mods;
use std::time::Duration;

/// Longer than a key that follows its modifier at once, and short enough to
/// seem like an answer.
const HOLD: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct Hold {
    held: Option<Mods>,
    /// Down since before the panel showed. It counts after its release.
    ignore: Option<Mods>,
    wait: Option<Task<()>>,
}

/// Shift alone types capitals and shows nothing.
fn telling(held: Modifiers) -> Option<Mods> {
    let mods = keys::mods(held);
    (mods.cmd || mods.ctrl || mods.alt).then_some(mods)
}

impl Hold {
    pub fn start(&mut self, held: Modifiers) {
        self.held = None;
        self.wait = None;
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
        let shown = Ui::get(cx).held.is_some();
        match next {
            None => self.unhold(cx),
            // Cmd, then Shift as well: change the set at once.
            Some(_) if shown => Ui::change(cx, |ui| ui.held = next),
            Some(_) => {
                self.hold.wait = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(HOLD).await;
                    let _ = this.update(cx, |_, cx| Ui::change(cx, |ui| ui.held = next));
                }));
            }
        }
    }

    /// Show no keys, for example because one was pressed.
    pub(super) fn unhold(&mut self, cx: &mut Context<Self>) {
        self.hold.wait = None;
        if Ui::get(cx).held.is_some() {
            Ui::change(cx, |ui| ui.held = None);
        }
    }
}
