//! What the page shows: the plugins of the Mac, played by made-up ones. They
//! have the same names and the same config, and touch nothing.

mod apps;
mod data;
mod disk;
mod fleet;
mod git;
mod github;
pub mod logo;

use crate::{Memory, NOW};
use data::Data;
use disk::{Disk, Files, Folders};
use navgator_core::{
    config::FILE,
    host::Host,
    item::{Icon, Item},
    plugin::{Outcome, Plugin, Sink, Step, Tab},
    world::{Job, Place},
};
use std::sync::Arc;

pub const DAY: i64 = 86_400;

/// Projects, as on the Mac of a developer.
pub const PROJECTS: &str = include_str!("projects.config.toml");
/// Servers: another config, the same app.
pub const SERVERS: &str = include_str!("servers.config.toml");

/// Runs a job after some milliseconds, so that work looks like work.
pub type Later = Arc<dyn Fn(u32, Job) + Send + Sync>;

/// Everything that navgator has on the page.
pub fn host(memory: Memory, later: Later) -> Arc<Host> {
    let data = Arc::new(Data::load());
    let disk = Arc::new(Disk::new(&data));
    let plugins: Vec<Arc<dyn Plugin>> = vec![
        Arc::new(Folders(Arc::clone(&disk))),
        Arc::new(Files(Arc::clone(&data))),
        Arc::new(git::Git {
            data: Arc::clone(&data),
            disk,
            later: Arc::clone(&later),
        }),
        Arc::new(github::GitHub::new(data, Arc::clone(&later))),
        Arc::new(github::Web(Arc::clone(&later))),
        Arc::new(apps::Apps),
        Arc::new(fleet::Fleet::new(later)),
    ];
    Host::start(
        Arc::new(memory.with(Place::Config, FILE, PROJECTS)),
        plugins,
    )
}

/// The name of a made-up website. Its page is in `site/demo/sites`.
pub fn site_name(url: &str) -> Option<&str> {
    let host = url.strip_prefix("https://")?.trim_end_matches('/');
    host.strip_suffix(".example")
        .filter(|name| !name.contains(['/', '.']))
}

fn glyph(sign: &str) -> Option<Icon> {
    Some(Icon::Glyph(sign.to_string()))
}

fn tab(id: &str, title: &str, icon: &str, rank: i32) -> Tab {
    Tab {
        id: id.to_string(),
        title: title.to_string(),
        icon: glyph(icon),
        rank,
        ..Tab::default()
    }
}

/// Say one line after the other, then finish. A cancel ends it.
fn play(
    later: &Later,
    says: &[&str],
    sink: Sink<Step>,
    end: impl FnOnce() -> Outcome + Send + 'static,
) {
    const BEAT: u32 = 420;
    for (at, text) in (0..).zip(says) {
        let (sink, text) = (sink.clone(), (*text).to_string());
        later(at * BEAT, Box::new(move || sink.put(Step::Say(text))));
    }
    let last = BEAT * u32::try_from(says.len()).unwrap_or(0);
    later(
        last,
        Box::new(move || {
            if !sink.cancel.is_cancelled() {
                sink.put(Step::Finished(end()));
            }
            sink.done(Ok(()));
        }),
    );
}

/// How long ago, in one short word.
fn ago(time: i64) -> String {
    let hours = (NOW - time).max(0) / 3600;
    match hours {
        0 => "just now".to_string(),
        1..=47 => format!("{hours} h ago"),
        _ => format!("{} days ago", hours / 24),
    }
}

/// The same number for the same item, to make items differ.
fn dice(item: &Item, sides: usize) -> usize {
    let sum = item.id.as_str().bytes().fold(7_usize, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(usize::from(byte))
    });
    sum % sides
}

#[cfg(test)]
mod tests;
