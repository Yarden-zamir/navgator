//! The previews in memory. The rest stays in the cache folder.

use crate::{doc::Doc, item::ItemId};
use std::{collections::HashMap, sync::Arc};

/// Item, plugin and tab.
pub type DocKey = (ItemId, String, String);

const WARM: usize = 300;

#[derive(Default)]
pub struct Docs {
    all: HashMap<DocKey, (u64, Arc<Doc>)>,
    /// Counts each use, so the lowest number is the longest unused.
    turn: u64,
}

impl Docs {
    pub fn get(&mut self, key: &DocKey) -> Option<Arc<Doc>> {
        self.turn += 1;
        let (used, doc) = self.all.get_mut(key)?;
        *used = self.turn;
        Some(Arc::clone(doc))
    }

    pub fn put(&mut self, key: &DocKey, doc: Arc<Doc>) -> Arc<Doc> {
        self.turn += 1;
        self.all.insert(key.clone(), (self.turn, Arc::clone(&doc)));
        if self.all.len() > WARM {
            let oldest = self.all.iter().min_by_key(|(_, (turn, _))| *turn);
            if let Some(oldest) = oldest.map(|(key, _)| key.clone()) {
                self.all.remove(&oldest);
            }
        }
        doc
    }

    pub fn remove(&mut self, key: &DocKey) {
        self.all.remove(key);
    }

    pub fn clear(&mut self) {
        self.all.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_warm_ones_stay() {
        let key = |at: usize| (ItemId::new(format!("x:{at}")), String::new(), String::new());
        let mut docs = Docs::default();
        for at in 0..WARM {
            docs.put(&key(at), Arc::default());
        }
        assert!(docs.get(&key(0)).is_some(), "used just now");
        docs.put(&key(WARM), Arc::default());
        assert_eq!(docs.all.len(), WARM);
        assert!(docs.get(&key(0)).is_some());
        assert!(docs.get(&key(1)).is_none());
    }
}
