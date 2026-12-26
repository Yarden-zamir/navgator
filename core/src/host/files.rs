//! Files that change while the app runs: the plugins folder and the cache.

use super::{lock, Change, Host};
use crate::{plugin::Plugin, problem::Problem};
use std::{collections::HashSet, sync::Arc};

impl Host {
    /// Use these plugins in place of all that came from a folder before. The
    /// built-in ones stay.
    pub fn use_folder_plugins(self: &Arc<Self>, found: Vec<Arc<dyn Plugin>>) {
        let found = found.into_iter().map(|plugin| (plugin.info(), plugin));
        let found = found.collect::<Vec<_>>();
        self.configure(&self.config(), &found);
        let mut changed = found
            .iter()
            .map(|(info, _)| info.id.clone())
            .collect::<HashSet<_>>();
        {
            let mut plugins = self.plugins.write().expect("the lock is fine");
            let (old, mut all): (Vec<_>, Vec<_>) = plugins
                .iter()
                .cloned()
                .partition(|(info, _)| info.folder.is_some());
            changed.extend(old.into_iter().map(|(info, _)| info.id));
            all.extend(found);
            *plugins = Arc::new(all);
        }
        self.tell(&Change::Plugins);
        let due = lock(&self.state)
            .found
            .iter()
            .enumerate()
            .filter(|(_, found)| changed.contains(&found.source.plugin))
            .map(|(at, _)| at)
            .collect::<Vec<_>>();
        for at in due {
            self.scan(at, &[], false);
        }
        self.later();
    }

    /// Throw the cache away and fill it again. The list stays as it is
    /// meanwhile.
    pub fn clear_cache(self: &Arc<Self>) -> Result<(), Problem> {
        self.world.clear_cache()?;
        lock(&self.docs).clear();
        for found in &mut lock(&self.state).found {
            // Without a change nobody would write the list again.
            found.unsaved = true;
        }
        self.renew();
        Ok(())
    }
}
