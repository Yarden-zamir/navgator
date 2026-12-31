//! Where a plugin works: what it can ask and tell while the app runs.

// spec: docs/specs/plugins.md#1

use crate::{
    catalog::Catalog,
    host::{Change, Host},
    plugin::Scan,
    popup::Ask,
    problem::Problem,
};
use std::sync::{Arc, Weak};

/// What [`crate::plugin::Plugin::follow`] gets. It works from any thread, and
/// says and does nothing once the app is gone.
#[derive(Clone)]
pub struct Base {
    host: Weak<Host>,
    plugin: String,
}

impl Base {
    pub(crate) fn new(host: &Arc<Host>, plugin: &str) -> Self {
        Self { host: Arc::downgrade(host), plugin: plugin.to_string() }
    }

    /// The items of this plugin are others now.
    pub fn refresh(&self) {
        if let Some(host) = self.host.upgrade() {
            host.refresh_plugin(&self.plugin);
        }
    }

    /// These files changed. Whoever lives from files ([`Info::paths`]) looks at
    /// them again.
    ///
    /// [`Info::paths`]: crate::plugin::Info::paths
    pub fn changed(&self, paths: &[String]) {
        if let Some(host) = self.host.upgrade().filter(|_| !paths.is_empty()) {
            host.refresh(paths);
        }
    }

    pub fn trouble(&self, problem: Problem) {
        if let Some(host) = self.host.upgrade() {
            host.tell(&Change::Trouble(problem));
        }
    }

    /// Show a few words over all apps, or be ready for that. It returns at once,
    /// and what a plugin says that is off does not show.
    pub fn popup(&self, ask: Ask) {
        let host = self.host.upgrade();
        if let Some(host) = host.filter(|host| ask == Ask::Done || host.wants(&self.plugin)) {
            host.tell(&Change::Popup(self.plugin.clone(), ask));
        }
    }

    /// Someone looks at the list. Without that, only what would be lost, such
    /// as a copied text, is worth a look.
    pub fn awake(&self) -> bool {
        self.host.upgrade().is_some_and(|host| host.is_awake())
    }

    /// Whether the user has a source of this plugin and did not turn it off. Do
    /// no work without it. `None` once the app is gone.
    pub fn wanted(&self) -> Option<bool> {
        Some(self.host.upgrade()?.wants(&self.plugin))
    }

    /// The sources of this plugin that are on.
    pub fn sources(&self) -> Vec<Scan> {
        self.host.upgrade().map(|host| host.sources_of(&self.plugin)).unwrap_or_default()
    }

    /// Everything that the list has now, also from others.
    pub fn catalog(&self) -> Arc<Catalog> {
        self.host.upgrade().map(|host| host.catalog()).unwrap_or_default()
    }
}
