//! What the engine needs of a Mac: files, threads and programs, the plugins in
//! the folder of the user, and what every front end and plugin shares.

pub mod access;
pub mod address;
pub mod board;
pub mod bundles;
pub mod external;
pub mod hear;
pub mod html;
pub mod icons;
pub mod layout;
pub mod paths;
pub mod remote;
pub mod run;
pub mod strike;
pub mod tap;
pub mod watch;
pub mod world;

#[cfg(test)]
#[path = "../tests/desk/mod.rs"]
mod desk;
#[cfg(test)]
#[path = "../../core/tests/dice/mod.rs"]
mod dice;

use navgator_core::{
    config::FILE,
    host::{Change, Host},
    plugin::Plugin,
    problem::Problem,
    world::{Place, World},
};
use std::sync::Arc;

/// Write a config when there is none. Later starts change nothing. Says
/// whether it did.
pub fn first_config(mac: &world::Mac) -> Result<bool, Problem> {
    if mac.read(Place::Config, FILE)?.is_some() {
        return Ok(false);
    }
    let text = mac.first_config()?;
    let mut new = false;
    mac.change(Place::Config, FILE, &mut |have| {
        // Another program can have been faster.
        new = have.is_none();
        Ok(have.unwrap_or_else(|| text.clone()))
    })?;
    Ok(new)
}

/// The host with these plugins and those in the folder of the user. It follows
/// their files from then on.
pub fn start(world: Arc<world::Mac>, mut plugins: Vec<Arc<dyn Plugin>>) -> Arc<Host> {
    let first = first_config(&world);
    plugins.extend(external::find(&world, &plugins));
    let config = world.folder(Place::Config).to_path_buf();
    let host = Host::start(world, plugins);
    match first {
        Ok(true) => host.welcome(),
        Ok(false) => {}
        Err(problem) => host.tell(&Change::Trouble(problem)),
    }
    host.follow();
    watch::follow_config(&host, &config);
    host
}
