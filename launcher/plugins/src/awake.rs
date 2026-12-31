//! For what nobody tells us of: look when the panel shows, and tell the list
//! only when something is different. While the panel is hidden, nobody looks.

// spec: docs/specs/freshness.md

use navgator_core::plugin::News;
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
        news: News,
        beat: Option<Duration>,
        mut differs: impl FnMut(bool) -> bool + Send + 'static,
    ) {
        let (send, bell) = channel();
        // Only the app calls this, and once.
        let _ = self.0.set(send);
        start(name, move || {
            while bell.recv().is_ok() {
                let mut first = true;
                while news.wanted() == Some(true) {
                    if differs(first) {
                        news.refresh();
                    }
                    first = false;
                    let Some(beat) = beat else { break };
                    thread::sleep(beat);
                    if !news.awake() {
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
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    // spec: docs/specs/freshness.md#13
    #[test]
    fn nobody_looks_while_the_panel_is_hidden() {
        let panel = Arc::new(AtomicBool::new(false));
        let (told, list) = channel();
        let (looked, looks) = channel();
        let up = Arc::clone(&panel);
        let news = News::new(
            move || told.send(()).expect("the test runs"),
            |_| {},
            || Some(true),
            move || up.load(Ordering::SeqCst),
        );
        let awake = Awake::default();
        awake.follow("test", news, Some(Duration::from_millis(1)), move |first| {
            // The test ends before the thread does.
            let _ = looked.send(first);
            first
        });
        let long = Duration::from_secs(20);
        assert!(looks.recv_timeout(Duration::from_millis(50)).is_err(), "it is hidden");
        panel.store(true, Ordering::SeqCst);
        awake.shown();
        assert!(looks.recv_timeout(long).expect("the first look"));
        assert!(!looks.recv_timeout(long).expect("another one while it shows"));
        panel.store(false, Ordering::SeqCst);
        while looks.recv_timeout(Duration::from_millis(200)).is_ok() {}
        assert_eq!(list.try_iter().count(), 1, "only what is different is told");
        awake.shown();
        assert!(looks.recv_timeout(long).expect("it shows again"));
    }
}
