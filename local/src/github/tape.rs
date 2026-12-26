//! Recorded answers in place of GitHub, and a clock that the test moves.

use super::{
    api::Api,
    wire::{Broken, Call, Reply, Wire},
};
use navgator_core::{
    plugin::{Cancel, Event, Sink},
    problem::Problem,
    world::{Job, Place, World},
};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicI64, Ordering},
        Arc, Mutex,
    },
};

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
        let mut reel = self.0.lock().expect("the lock is fine");
        reel.answers.insert(path.to_string(), Arc::new(answer));
    }

    pub fn break_with(&self, broken: Option<Broken>) {
        self.0.lock().expect("the lock is fine").broken = broken;
    }

    pub fn calls(&self) -> Vec<Call> {
        self.0.lock().expect("the lock is fine").calls.clone()
    }

    pub fn forget_calls(&self) {
        self.0.lock().expect("the lock is fine").calls.clear();
    }
}

impl Wire for Tape {
    fn send(&self, call: &Call, cancel: &Cancel) -> Result<Reply, Broken> {
        let answer = {
            let mut reel = self.0.lock().expect("the lock is fine");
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
    Reply {
        status,
        heads: Vec::new(),
        body: body.as_bytes().to_vec(),
    }
}

/// Files in memory and a clock.
#[derive(Default)]
pub struct Desk {
    files: Mutex<HashMap<(Place, String), String>>,
    later: AtomicI64,
}

impl Desk {
    pub fn wait(&self, seconds: i64) {
        self.later.fetch_add(seconds, Ordering::SeqCst);
    }
}

impl World for Desk {
    fn now(&self) -> i64 {
        1_798_300_000 + self.later.load(Ordering::SeqCst)
    }
    fn spawn(&self, _: bool, job: Job) {
        job();
    }
    fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
        let files = self.files.lock().expect("the lock is fine");
        Ok(files.get(&(place, name.to_string())).cloned())
    }
    fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
        let mut files = self.files.lock().expect("the lock is fine");
        files.insert((place, name.to_string()), text.to_string());
        Ok(())
    }
}

pub fn desk(tape: &Tape) -> (Arc<Api>, Arc<Desk>) {
    let desk = Arc::new(Desk::default());
    let api = Api::new(Arc::new(tape.clone()), Arc::clone(&desk) as _);
    (Arc::new(api), desk)
}

/// Everything that a call sends, and how it ends.
pub struct Heard<T> {
    pub items: Vec<T>,
    pub ends: Vec<Result<(), Problem>>,
}

impl<T> Heard<T> {
    pub fn end(&self) -> &Result<(), Problem> {
        assert_eq!(self.ends.len(), 1, "a call ends exactly once");
        &self.ends[0]
    }
}

pub fn hear<T: Send + 'static>(cancel: &Cancel, ask: impl FnOnce(Sink<T>)) -> Heard<T> {
    let heard = Arc::new(Mutex::new((Vec::new(), Vec::new())));
    let ear = Arc::clone(&heard);
    ask(Sink::new(cancel.clone(), move |event| {
        let mut heard = ear.lock().expect("the lock is fine");
        match event {
            Event::Item(item) => heard.0.push(item),
            Event::Done(end) => heard.1.push(end),
        }
    }));
    let (items, ends) = std::mem::take(&mut *heard.lock().expect("the lock is fine"));
    Heard { items, ends }
}
