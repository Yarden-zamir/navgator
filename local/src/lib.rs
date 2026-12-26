//! The outside world of navgator on this Mac, and the built-in plugins.
//!
//! Each plugin has one module and knows nothing of the others. They meet only
//! in the items that they bring.

pub mod address;
pub mod apps;
pub mod dev;
pub mod external;
pub mod files;
pub mod folders;
pub mod git;
pub mod github;
pub mod icons;
pub mod run;
pub mod watch;
pub mod web;
pub mod world;

use navgator_core::{host::Host, plugin::Plugin};
use std::sync::Arc;

/// The built-in plugins, and those that the config names.
pub fn plugins(world: &world::Mac) -> Vec<Arc<dyn Plugin>> {
    let mut plugins: Vec<Arc<dyn Plugin>> = vec![
        Arc::new(folders::Folders::default()),
        Arc::new(git::Git::default()),
        Arc::new(github::Github::default()),
        Arc::new(files::Files::default()),
        Arc::new(web::Web::default()),
        Arc::new(dev::Dev::default()),
        Arc::new(apps::Apps::default()),
    ];
    plugins.extend(external::find(world));
    plugins
}

/// The host with everything that this Mac has.
pub fn start() -> Arc<Host> {
    let world = Arc::new(world::Mac::new());
    let plugins = plugins(&world);
    let host = Host::start(world, plugins);
    watch::follow(&host);
    host
}
