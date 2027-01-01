//! The plugins of navgator: everything that it finds and does on this Mac.
//!
//! Each plugin has one module and knows nothing of the others. They meet only
//! in the items that they bring.

pub mod apps;
pub mod atuin;
mod awake;
pub mod clipboard;
pub mod dev;
#[cfg(test)]
#[path = "../../../engine/core/tests/dice/mod.rs"]
mod dice;
pub mod files;
pub mod finder;
pub mod first;
pub mod folders;
pub mod git;
pub mod github;
pub mod keyboard;
pub mod keys;
pub mod launcher;
pub mod menus;
pub mod picture_text;
pub mod pointer;
pub mod screenshots;
mod spotlight;
pub mod tools;
pub mod web;
pub mod windows;

use navgator_core::{host::Host, plugin::Plugin, world::Place};
pub(crate) use navgator_mac::{
    access, address, bundles, hear, html, layout, paths, run, strike, watch, world,
};
use navgator_product::PRODUCT;
use std::sync::Arc;

/// The built-in plugins.
pub fn plugins(world: &Arc<world::Mac>) -> Vec<Arc<dyn Plugin>> {
    let flags = Arc::new(git::dirty::Flags::at(world.folder(Place::Cache).join("dirty.json")));
    vec![
        Arc::new(folders::Folders::new(Arc::clone(&flags))),
        Arc::new(git::Git::new(flags)),
        Arc::new(github::Github::new(
            Arc::clone(world) as _,
            world.folder(Place::Cache).join("github/pictures"),
        )),
        Arc::new(files::Files::default()),
        Arc::new(web::Web::default()),
        Arc::new(dev::Dev::default()),
        Arc::new(apps::Apps::new(Arc::clone(world) as _)),
        Arc::new(launcher::Launcher::default()),
        Arc::new(clipboard::Clipboard::open(world)),
        Arc::new(screenshots::Screenshots::new(world.folder(Place::User))),
        Arc::new(finder::Finder::new(world.folder(Place::Cache))),
        Arc::new(atuin::Atuin),
        Arc::new(tools::texts::Texts::notes(world.folder(Place::Config))),
        Arc::new(tools::texts::Texts::snippets(world.folder(Place::Config))),
        Arc::new(tools::commands::Commands::default()),
        Arc::new(tools::system::System),
        Arc::new(tools::emoji::Emoji),
        Arc::new(tools::calculator::Calculator::default()),
        Arc::new(tools::generator::Generator::default()),
        Arc::new(tools::shortcuts::Shortcuts),
        Arc::new(tools::dock::Dock::default()),
        Arc::new(windows::Windows::default()),
        Arc::new(menus::Search::default()),
        Arc::new(pointer::Pointer),
        Arc::new(keyboard::Keyboard::default()),
        Arc::new(keys::Keys::default()),
    ]
}

/// This Mac, as navgator uses it.
pub fn mac() -> world::Mac {
    world::Mac::new(&PRODUCT, first::text)
}

/// The host with everything that this Mac has.
pub fn start(world: Arc<world::Mac>) -> Arc<Host> {
    let plugins = plugins(&world);
    navgator_mac::start(world, plugins)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/user-data.md#9
    #[test]
    fn what_can_hold_a_secret_is_private() {
        let world = Arc::new(mac());
        let all = plugins(&world).into_iter().map(|plugin| plugin.info());
        let private = all.filter(|info| info.private).map(|info| info.id).collect::<Vec<_>>();
        // Copied things, commands and talks with agents, own texts, passwords,
        // and the titles and menus of other apps. All others bring names of
        // files, projects, apps and commands.
        let wanted = ["clipboard", "atuin", "notes", "snippets", "generator", "windows", "menus"];
        assert_eq!(private, wanted);
    }
}
