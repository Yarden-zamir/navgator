//! The panel of macOS and what belongs to it.

mod editor;
mod effects;
mod hotkey;
mod input;
mod login;
mod lone;
mod panel;
mod paste;
pub mod pictures;
pub mod popup;
mod process;
pub mod site;
mod slow;
mod socket;
mod touch;

pub use effects::{perform, performed, stay_open};
pub use hotkey::{asked_hotkey, press, set_hotkey, set_shortcuts};
pub use input::layouts;
pub use login::{set_start_at_login, starts_at_login};
pub use panel::{bring_up, hide, is_coming, is_offscreen, is_up, reduce_motion, stay_offscreen};
pub use process::run;
pub use slow::typed;

use gpui::App;
use std::sync::atomic::{AtomicBool, Ordering};

/// The panel comes and goes with its key.
pub const ALWAYS_THERE: bool = false;

/// The Mac makes this room by itself.
pub const fn make_room(_covered: bool, _says: bool) {}

/// A Mac has both keys.
pub const fn control_is_command() -> bool {
    false
}

static HAS_QUIT: AtomicBool = AtomicBool::new(false);

pub fn quit(cx: &mut App) {
    HAS_QUIT.store(true, Ordering::SeqCst);
    if !panel::is_offscreen() {
        cx.quit();
    }
}

/// A test asked whether the app would have ended since the last call.
pub fn has_quit() -> bool {
    HAS_QUIT.swap(false, Ordering::SeqCst)
}
