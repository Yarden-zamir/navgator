//! Recorded answers in place of GitHub, and a clock that the test moves.

use super::{
    api::Api,
    wire::{Broken, Call, Reply, Wire},
};
use navgator_core::{
    memory::{Memory, NOW},
    plugin::Cancel,
    sync::Held,
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicI64, Ordering},
        Arc, Mutex,
    },
};

pub use navgator_core::memory::{hear, Heard};

type Answer = Arc<dyn Fn(&Call) -> Reply + Send + Sync>;

#[derive(Default)]
struct Reel {
    answers: HashMap<String, Answer>,
    calls: Vec<Call>,
    broken: Option<Broken>,
}

#[derive(Clone, Default)]
pub struct Tape(Arc<Mutex<Reel>>);

impl Tape {
    /// How GitHub answers for this path from now on.
    pub fn on(&self, path: &str, answer: impl Fn(&Call) -> Reply + Send + Sync + 'static) {
        self.0.held().answers.insert(path.to_string(), Arc::new(answer));
    }

    pub fn break_with(&self, broken: Option<Broken>) {
        self.0.held().broken = broken;
    }

    pub fn calls(&self) -> Vec<Call> {
        self.0.held().calls.clone()
    }

    pub fn forget_calls(&self) {
        self.0.held().calls.clear();
    }
}

impl Wire for Tape {
    fn send(&self, call: &Call, cancel: &Cancel) -> Result<Reply, Broken> {
        let answer = {
            let mut reel = self.0.held();
            reel.calls.push(call.clone());
            if let Some(broken) = &reel.broken {
                return Err(broken.clone());
            }
            reel.answers.get(&call.path).cloned()
        };
        let reply = answer.map_or_else(|| reply(404, "{}"), |answer| answer(call));
        if cancel.is_cancelled() {
            return Err(Broken::Cancelled);
        }
        Ok(reply)
    }
}

pub fn reply(status: u16, body: &str) -> Reply {
    Reply { status, heads: Vec::new(), body: body.as_bytes().to_vec() }
}

/// The clock of [`desk`].
pub struct Desk(Arc<AtomicI64>);

impl Desk {
    pub fn wait(&self, seconds: i64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

pub fn desk(tape: &Tape) -> (Arc<Api>, Arc<Desk>) {
    let clock = Arc::new(AtomicI64::new(NOW));
    let time = Arc::clone(&clock);
    let world = Memory::new(|job| job()).clock(move || time.load(Ordering::SeqCst));
    let api = Api::new(Arc::new(tape.clone()), Arc::new(world));
    (Arc::new(api), Arc::new(Desk(clock)))
}
