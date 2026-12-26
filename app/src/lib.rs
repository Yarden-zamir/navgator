//! The navgator app: a panel on macOS, and the same app in a browser page.
//! It talks to a [`Host`] and knows no plugin.

pub mod choice;
pub mod components;
pub mod keys;
pub mod list;
pub mod pictures;
pub mod platform;
pub mod preview;
pub mod search;
pub mod shell;
#[cfg(target_os = "macos")]
#[path = "platform/macos/site/mod.rs"]
pub mod site;
pub mod theme;
pub mod time;
pub mod ui;

use gpui::{prelude::*, App, Entity, Window};
use gpui_component::Root;
use navgator_core::{config::Config, host::Host, theme as core_theme};
use shell::Shell;
use std::sync::Arc;
use ui::Ui;

/// Set up the component library, the fonts and the look. Call it once, before
/// the first window. The order matters: the library must be there before the
/// fonts are.
pub fn init(config: &Config, cx: &mut App) {
    gpui_component::init(cx);
    theme::load_fonts(cx);
    let theme = core_theme::resolve(&config.look.theme, &[]);
    let palette = theme::Palette::new(&theme, theme::is_dark(config.look.mode, cx));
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
    root.view()
        .clone()
        .downcast()
        .unwrap_or_else(|_| panic!("the window shows the app"))
}

#[cfg(not(target_family = "wasm"))]
pub use platform::run;

#[cfg(target_family = "wasm")]
pub use platform::run_in_page;
