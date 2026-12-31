//! The outside world of navgator on this Mac, and the built-in plugins.
//!
//! Each plugin has one module and knows nothing of the others. They meet only
//! in the items that they bring.

pub mod access;
pub mod address;
pub mod apps;
pub mod atuin;
pub mod clipboard;
pub mod dev;
pub mod external;
pub mod files;
pub mod finder;
pub mod first;
pub mod folders;
pub mod git;
pub mod github;
mod html;
pub mod icons;
pub mod keyboard;
pub mod launcher;
pub mod menus;
pub mod pointer;
pub mod run;
mod spotlight;
pub mod strike;
pub mod tools;
pub mod watch;
pub mod web;
pub mod windows;
pub mod world;

use navgator_core::{
    host::{Change, Host},
    plugin::Plugin,
    world::Place,
};
use std::sync::Arc;

/// The built-in plugins, and those that the config names.
pub fn plugins(world: &Arc<world::Mac>) -> Vec<Arc<dyn Plugin>> {
    let mut plugins: Vec<Arc<dyn Plugin>> = vec![
        Arc::new(folders::Folders::default()),
        Arc::new(git::Git::default()),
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
        Arc::new(tools::dock::Dock),
        Arc::new(windows::Windows::default()),
        Arc::new(menus::Search::default()),
        Arc::new(pointer::Pointer),
        Arc::new(keyboard::Keyboard::default()),
    ];
    plugins.extend(external::find(world));
    plugins
}

/// The host with everything that this Mac has.
pub fn start() -> Arc<Host> {
    let world = Arc::new(world::Mac::new());
    start_with(world)
}

/// The same for a world that the caller already has.
pub fn start_with(world: Arc<world::Mac>) -> Arc<Host> {
    let first = first::config(&world);
    let plugins = plugins(&world);
    let config = world.folder(Place::Config).to_path_buf();
    let host = Host::start(world, plugins);
    match first {
        Ok(true) => host.welcome(),
        Ok(false) => {}
        Err(problem) => host.tell(&Change::Trouble(problem)),
    }
    watch::follow(&host);
    host.follow();
    watch::follow_config(&host, &config);
    host
}
