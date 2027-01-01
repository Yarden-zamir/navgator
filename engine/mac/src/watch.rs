//! Changes on the disk, and the files of the user that the engine itself reads.

// spec: docs/specs/freshness.md

mod events;
mod home;

pub use events::{last, past, Event, Stream};
pub use home::follow_config;
use std::{path::PathBuf, thread};

/// Seconds in which the system collects changes.
const LATENCY: f64 = 0.3;

/// Hear of changes in these folders. `since` is an event of the past: what came
/// after it counts too.
pub fn stream(
    folders: &[PathBuf],
    since: Option<u64>,
    hear: impl Fn(Vec<Event>) + Send + Sync + 'static,
) -> Option<Stream> {
    Stream::new(folders, LATENCY, since, move |events, _| hear(events))
}

/// A thread with a name.
pub fn start(name: &str, work: impl FnOnce() + Send + 'static) {
    let thread = thread::Builder::new().name(name.to_string()).spawn(work);
    thread.expect("the system starts a thread");
}
