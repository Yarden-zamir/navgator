//! What the page shows: the plugins of the Mac, played by made-up ones. They
//! have the same names and the same config, and touch nothing.

mod apps;
mod data;
mod disk;
mod fleet;
mod git;
mod github;
pub mod logo;
mod play;

use crate::{Memory, NOW};
use navgator_core::{
    config::FILE,
    host::Host,
    item::Item,
    plugin::Plugin,
    world::{Job, Place},
};
use std::{collections::BTreeMap, sync::Arc};

/// Projects, as on the Mac of a developer.
pub const PROJECTS: &str = include_str!("projects.config.toml");
/// Servers: another config, the same app.
pub const SERVERS: &str = include_str!("servers.config.toml");

/// Runs a job after some milliseconds, so that work looks like work.
pub type Later = Arc<dyn Fn(u32, Job) + Send + Sync>;

/// Everything that navgator has on the page.
pub fn host(memory: Memory, later: Later) -> Arc<Host> {
    let sheets = toml::from_str::<BTreeMap<String, play::Sheet>>(include_str!("plugins.toml"));
    let mut sheets = sheets.expect("the sheets are valid");
    let made = Arc::new(data::Made::load());
    let git = git::Git { made: Arc::clone(&made), worktree: sheets["git"].action("worktree") };
    let plays: [(&str, Box<dyn play::Play>); 7] = [
        ("folders", Box::new(disk::Folders(Arc::clone(&made)))),
        ("files", Box::new(disk::Files(Arc::clone(&made)))),
        ("git", Box::new(git)),
        ("github", Box::new(github::GitHub(made))),
        ("web", Box::new(github::Web)),
        ("apps", Box::new(apps::Apps)),
        ("fleet", Box::new(fleet::Fleet::load())),
    ];
    let plugins = plays.map(|(id, play)| {
        let sheet = sheets.remove(id).expect("each plugin has a sheet");
        Arc::new(play::Player { sheet, play, later: Arc::clone(&later) }) as Arc<dyn Plugin>
    });
    Host::start(Arc::new(memory.with(Place::Config, FILE, PROJECTS)), plugins.into())
}

/// The name of a made-up website. Its page is in `site/demo/sites`.
pub fn site_name(url: &str) -> Option<&str> {
    let host = url.strip_prefix("https://")?.trim_end_matches('/');
    host.strip_suffix(".example").filter(|name| !name.contains(['/', '.']))
}

/// How long ago, in one short word.
fn ago(time: i64) -> String {
    match (NOW - time).max(0) / 3600 {
        0 => "just now".to_string(),
        hours @ 1..=47 => format!("{hours} h ago"),
        hours => format!("{} days ago", hours / 24),
    }
}

/// The same number for the same item, to make items differ.
fn dice(item: &Item, sides: usize) -> usize {
    let add = |sum: usize, byte| sum.wrapping_mul(31).wrapping_add(usize::from(byte));
    item.id.as_str().bytes().fold(7, add) % sides
}

#[cfg(test)]
mod tests;
