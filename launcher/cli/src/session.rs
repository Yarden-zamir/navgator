//! Wait for a finite CLI snapshot, including the rebuild scheduled by the
//! last source. Host starts scanning before callers can register a listener.
use crate::Result;
use navgator_core::{
    catalog::Marks,
    config::{Config, FILE},
    host::{Change, Host},
    problem::Problem,
    world::{Job, Place, World},
};
use navgator_mac::world::Mac;
use std::sync::{mpsc, Arc};

struct Jobs {
    mac: Arc<Mac>,
    queue: mpsc::Sender<Job>,
}

impl World for Jobs {
    fn inner(&self) -> Option<&dyn World> {
        Some(&*self.mac)
    }
    fn now(&self) -> i64 {
        self.mac.now()
    }
    fn spawn(&self, _urgent: bool, job: Job) {
        let _ = self.queue.send(job);
    }
    fn read(&self, place: Place, name: &str) -> std::result::Result<Option<String>, Problem> {
        self.mac.read(place, name)
    }
    fn write(&self, place: Place, name: &str, text: &str) -> std::result::Result<(), Problem> {
        self.mac.write(place, name, text)
    }
}

pub struct Session {
    pub host: Arc<Host>,
    jobs: mpsc::Receiver<Job>,
}

impl Session {
    /// `fresh` also asks the slow sources, such as GitHub.
    pub fn start(mac: Mac, fresh: bool) -> Result<Self> {
        navgator_mac::first_config(&mac)?;
        Config::parse(&mac.read(Place::Config, FILE)?.unwrap_or_default(), mac.product())?;
        // Never write over unreadable marks when the UI would offer recovery.
        if let Some(text) = mac.read(Place::User, "marks.json")? {
            serde_json::from_str::<Marks>(&text)
                .map_err(|e| format!("Cannot read tags and notes: {e}"))?;
        }
        let mac = Arc::new(mac);
        let mut plugins = navgator_plugins::plugins(&mac);
        plugins.extend(navgator_mac::external::find(&mac, &plugins));
        let (queue, jobs) = mpsc::channel();
        let host = Host::glance(Arc::new(Jobs { mac, queue }), plugins);
        if fresh {
            host.renew();
        }
        host.on_change(|change| {
            if let Change::Trouble(p) = change {
                tell!("{p}")
            }
        });
        Ok(Self { host, jobs })
    }
    pub fn drain(&self) {
        while let Ok(job) = self.jobs.try_recv() {
            job()
        }
    }
}
