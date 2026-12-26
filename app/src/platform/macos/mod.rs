//! The panel of macOS and what belongs to it.

mod effects;
mod hotkey;
mod login;
mod panel;
mod process;
mod socket;

pub use effects::{perform, performed};
pub use hotkey::{asked_hotkey, set_hotkey};
pub use login::{set_start_at_login, starts_at_login};
pub use panel::{bring_up, hide, reduce_motion, stay_offscreen};
pub use process::run;

use gpui::App;

/// The panel comes and goes with its key.
pub const ALWAYS_THERE: bool = false;

pub fn quit(cx: &mut App) {
    cx.quit();
}
