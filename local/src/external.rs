//! Plugins that are programs: one JSON request in, JSON lines out.

use crate::world::Mac;
use navgator_core::plugin::Plugin;
use std::sync::Arc;

/// The plugins in the `plugins` folder next to the config.
pub fn find(_world: &Mac) -> Vec<Arc<dyn Plugin>> {
    Vec::new()
}
