//! For what nobody tells us of: look when the panel shows, and tell the list
//! only when something is different. While the panel is hidden, nobody looks.

// spec: docs/specs/freshness.md

use navgator_core::plugin::Base;
use navgator_mac::watch::start;
use std::{
    sync::{
        mpsc::{channel, Sender},
        OnceLock,
    },
    thread,
    time::Duration,
};

#[derive(Default)]
pub struct Awake(OnceLock<Sender<()>>);

impl Awake {
    /// `differs` says whether the list is wrong by now. It is asked when the
    /// panel shows, with `true`, and with a `beat` again until it hides.
    pub fn follow(
        &self,
        name: &str,
        base: Base,
        beat: Option<Duration>,
        mut differs: impl FnMut(bool) -> bool + Send + 'static,
    ) {
        let (send, bell) = channel();
        // Only the app calls this, and once.
        let _ = self.0.set(send);
        start(name, move || {
            while bell.recv().is_ok() {
                let mut first = true;
                while base.wanted() == Some(true) {
                    if differs(first) {
                        base.refresh();
                    }
                    first = false;
                    let Some(beat) = beat else { break };
                    thread::sleep(beat);
                    if !base.awake() {
                        break;
                    }
                }
            }
        });
    }

    /// The panel shows. It returns at once.
    pub fn shown(&self) {
        if let Some(bell) = self.0.get() {
            // Without the thread the app ends.
            let _ = bell.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{
        config::FILE,
        host::Host,
        memory::Memory,
        plugin::{Batch, Info, Plugin, Scan, Sink},
        sync::Held,
        world::Place,
    };
    use std::sync::{Arc, Mutex};

    /// It tells of each look and of each list, which is wrong at a first look.
    struct Shore(Awake, Mutex<Sender<&'static str>>);

    impl Plugin for Shore {
        fn info(&self) -> Info {
            Info::new("shore", "Shore", None)
        }
        fn follow(&self, base: Base) {
            let tell = self.1.held().clone();
            self.0.follow("test", base, Some(Duration::from_millis(1)), move |first| {
                // The test ends before the thread does.
                let _ = tell.send(if first { "first" } else { "again" });
                first
            });
        }
        fn shown(&self) {
            self.0.shown();
        }
        fn scan(&self, _: &Scan, sink: Sink<Batch>) {
            let _ = self.1.held().send("list");
            sink.list(Ok(Vec::new()));
        }
    }

    // spec: docs/specs/freshness.md#16
    #[test]
    fn nobody_looks_while_the_panel_is_hidden() {
        let (send, told) = channel();
        let config = "[[sources]]\nplugin = \"shore\"\n";
        let world = Memory::new(|job| job()).with(Place::Config, FILE, config);
        let shore = Shore(Awake::default(), Mutex::new(send));
        let host = Host::start(Arc::new(world), vec![Arc::new(shore)]);
        host.show(false);
        host.follow();
        let quiet = || {
            let wait = Duration::from_millis(100);
            std::iter::from_fn(|| told.recv_timeout(wait).ok()).take(10_000).collect::<Vec<_>>()
        };
        assert_eq!(quiet(), ["list"], "it is hidden");
        for _ in 0..2 {
            host.show(true);
            let long = Duration::from_secs(20);
            // On a busy Mac, one of the last time can still come.
            let next = || std::iter::from_fn(|| told.recv_timeout(long).ok());
            assert_eq!(next().find(|one| *one != "again"), Some("first"));
            assert_eq!(next().take(3).collect::<Vec<_>>(), ["list", "again", "again"]);
            host.show(false);
            let rest = quiet();
            assert!(rest.len() < 10_000 && rest.iter().all(|one| *one == "again"), "{rest:?}");
        }
    }
}
