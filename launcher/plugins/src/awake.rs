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
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    };

    /// Its list is wrong at each first look.
    struct Shore {
        awake: Awake,
        looked: Mutex<Sender<bool>>,
        lists: AtomicUsize,
    }

    impl Plugin for Shore {
        fn info(&self) -> Info {
            Info { id: "shore".to_string(), ..Info::default() }
        }
        fn follow(&self, base: Base) {
            let looked = self.looked.held().clone();
            self.awake.follow("test", base, Some(Duration::from_millis(1)), move |first| {
                // The test ends before the thread does.
                let _ = looked.send(first);
                first
            });
        }
        fn shown(&self) {
            self.awake.shown();
        }
        fn scan(&self, _: &Scan, sink: Sink<Batch>) {
            self.lists.fetch_add(1, Ordering::SeqCst);
            sink.list(Ok(Vec::new()));
        }
    }

    // spec: docs/specs/freshness.md#16
    #[test]
    fn nobody_looks_while_the_panel_is_hidden() {
        let (looked, looks) = channel();
        let (looked, lists) = (Mutex::new(looked), AtomicUsize::new(0));
        let shore = Arc::new(Shore { awake: Awake::default(), looked, lists });
        let config = "[[sources]]\nplugin = \"shore\"\n";
        let world = Memory::new(|job| job()).with(Place::Config, FILE, config);
        let host = Host::start(Arc::new(world), vec![Arc::clone(&shore) as _]);
        host.show(false);
        host.follow();
        let long = Duration::from_secs(20);
        assert!(looks.recv_timeout(Duration::from_millis(50)).is_err(), "it is hidden");
        host.show(true);
        assert!(looks.recv_timeout(long).expect("the first look"));
        assert!(!looks.recv_timeout(long).expect("another one while it shows"));
        host.show(false);
        while looks.recv_timeout(Duration::from_millis(200)).is_ok() {}
        let lists = shore.lists.load(Ordering::SeqCst);
        assert_eq!(lists, 2, "after the first list, only what is different is told");
        host.show(true);
        assert!(looks.recv_timeout(long).expect("it shows again"));
    }
}
