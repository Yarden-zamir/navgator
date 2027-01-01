//! The panel of the engine on macOS, and the same in a browser page.
//! It talks to a [`Host`] and knows no plugin.

pub mod choice;
pub mod components;
pub mod context;
pub mod keys;
mod later;
pub mod list;
pub mod pictures;
pub mod platform;
pub mod popup;
pub mod preview;
pub mod search;
pub mod setting;
pub mod shell;
pub mod theme;
pub mod time;
pub mod ui;

#[cfg(test)]
#[path = "../../mac/tests/desk/mod.rs"]
mod desk;
#[cfg(test)]
#[path = "../../core/tests/dice/mod.rs"]
mod dice;

use gpui::{prelude::*, App, Entity, Window};
use gpui_component::Root;
use navgator_core::{config::Config, host::Host, theme::Themes};
use shell::Shell;
use std::sync::Arc;
use ui::Ui;

/// Set up the component library, the fonts and the look. Call it once, before
/// the first window. The order matters: the library must be there before the
/// fonts are.
pub fn init(config: &Config, cx: &mut App) {
    gpui_component::init(cx);
    theme::load_fonts(cx);
    let themes = Themes::default();
    let palette =
        theme::Palette::new(themes.get(&config.look.theme), theme::is_dark(config.look.mode, cx));
    palette.install(cx);
    let keymap = config.keymap().unwrap_or_default();
    cx.set_global(Ui::new(palette, config.look.density, keymap));
}

/// Fill a window with the app.
pub fn open(host: Arc<Host>, window: &mut Window, cx: &mut App) -> Entity<Root> {
    let shell = cx.new(|cx| Shell::new(host, window, cx));
    cx.new(|cx| Root::new(shell, window, cx))
}

/// The app in a window that [`open`] filled.
pub fn shell(root: &Root) -> Entity<Shell> {
    root.view().clone().downcast().unwrap_or_else(|_| panic!("the window shows the app"))
}

#[cfg(not(target_family = "wasm"))]
pub use platform::run;

#[cfg(target_family = "wasm")]
pub use platform::run_in_page;
