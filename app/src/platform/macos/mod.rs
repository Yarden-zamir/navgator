//! The panel of macOS and what belongs to it.

mod effects;
mod hotkey;
mod panel;
pub mod pictures;
mod process;
pub mod site;
mod socket;

pub use effects::{perform, performed};
pub use hotkey::set_hotkey;
pub use panel::{bring_up, hide, reduce_motion, stay_offscreen};
pub use process::run;

use gpui::App;
use navgator_core::config::FILE;

/// The panel comes and goes with its key.
pub const ALWAYS_THERE: bool = false;

/// The Mac makes this room by itself.
pub const fn make_room(_covered: bool, _says: bool) {}

/// A Mac has both keys.
pub const fn control_is_command() -> bool {
    false
}

pub fn quit(cx: &mut App) {
    cx.quit();
}

/// The config file, if there is one.
pub fn config_file() -> Option<String> {
    let path = process::config_folder()?.join(FILE);
    path.is_file().then(|| path.to_string_lossy().into_owned())
}
