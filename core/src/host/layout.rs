//! Which previews an item has, in which row and in which order. There are three
//! levels, and the closest one that says anything counts: the item itself, the
//! items like it, and all items.

use super::Host;
use crate::{
    catalog::Mark,
    config::{self, Arrangement, Config, Layout, PreviewSettings},
    item::{flag, kind, Item},
    problem::Problem,
};
use serde_json::{json, Value};
use std::sync::Arc;

/// Closer ones come first in the order.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Item,
    /// The search that finds the items like it, such as `is:worktree`.
    Like(String),
    All,
}

/// The search for the items like this one, and what to call them.
fn alike(item: &Item) -> (String, String) {
    let here = item.is(flag::LOCAL);
    match item.kind.as_str() {
        kind::REPO if here => (
            "kind:repo is:local".to_string(),
            "Repos on this Mac".to_string(),
        ),
        kind::REPO => (
            "kind:repo !is:local".to_string(),
            "Repos elsewhere".to_string(),
        ),
        kind::BRANCH => ("kind:branch".to_string(), "Branches".to_string()),
        other => {
            let mut letters = other.chars();
            let first = letters.next().map(|one| one.to_uppercase().to_string());
            (
                format!("kind:{other}"),
                format!("{}{}s", first.unwrap_or_default(), letters.as_str()),
            )
        }
    }
}

fn fits(layout: &Layout, item: &Item) -> bool {
    config::when(&layout.when).matches(item, Default::default())
}

/// Write these rows down for a level of the config, or say nothing there.
fn say(preview: &mut PreviewSettings, level: &Level, rows: Option<Arrangement>) {
    let Level::Like(when) = level else {
        return preview.set(rows.unwrap_or_default());
    };
    let at = preview.layouts.iter().position(|one| one.when == *when);
    match (at, rows) {
        (Some(at), Some(rows)) => preview.layouts[at].set(rows),
        (None, Some(rows)) => {
            let mut layout = Layout {
                when: when.clone(),
                ..Layout::default()
            };
            layout.set(rows);
            preview.layouts.push(layout);
        }
        (Some(at), None) => drop(preview.layouts.remove(at)),
        (None, None) => {}
    }
}

impl Host {
    /// The levels of an item with their names, the closest first.
    pub fn levels(&self, item: &Item) -> [(Level, String); 3] {
        let config = self.config();
        let (own, name) = alike(item);
        // One that the user wrote for such items is as good as ours.
        let there = config.preview.layouts.iter().rev();
        let like = match there.clone().find(|one| fits(one, item)) {
            Some(layout) if layout.when != own => {
                (Level::Like(layout.when.clone()), { layout.when.clone() })
            }
            _ => (Level::Like(own), name),
        };
        [
            (Level::Item, format!("Only {}", item.name)),
            like,
            (Level::All, "All items".to_string()),
        ]
    }

    /// What holds for an item, and the level that says so.
    pub fn layout(&self, item: &Item) -> (Level, Arrangement) {
        if let Some(own) = self.marked(&item.id).previews {
            return (Level::Item, own);
        }
        let preview = &self.config().preview;
        // As with rules, a later one counts more.
        match preview.layouts.iter().rev().find(|one| fits(one, item)) {
            Some(layout) => (Level::Like(layout.when.clone()), layout.rows()),
            None => (Level::All, preview.rows()),
        }
    }

    /// Say it for a level, or say nothing there any more.
    pub fn set_layout(
        self: &Arc<Self>,
        item: &Item,
        level: &Level,
        rows: Option<Arrangement>,
    ) -> Result<(), Problem> {
        if *level == Level::Item {
            return self.mark(&item.id, |mark: &mut Mark| mark.previews = rows);
        }
        // From the file: the user or another program can have changed it.
        self.edit_config(&mut |text| {
            let mut preview = Config::parse(text)?.preview;
            say(&mut preview, level, rows.clone());
            let mut value = json!(preview);
            if let (true, Value::Object(value)) = (preview.off.is_empty(), &mut value) {
                value.remove("off");
            }
            crate::edit::set_path(text, "preview", &value)
        })
    }

    /// Let a level decide for this item, with these rows. What is closer to the
    /// item goes away, or nobody would see the change.
    pub fn use_level(
        self: &Arc<Self>,
        item: &Item,
        level: &Level,
        rows: Option<Arrangement>,
    ) -> Result<(), Problem> {
        for (closer, _) in self.levels(item) {
            if closer < *level && self.has_level(item, &closer) {
                self.set_layout(item, &closer, None)?;
            }
        }
        match rows {
            Some(rows) => self.set_layout(item, level, Some(rows)),
            None => Ok(()),
        }
    }

    fn has_level(&self, item: &Item, level: &Level) -> bool {
        match level {
            Level::Item => self.marked(&item.id).previews.is_some(),
            Level::Like(when) => {
                let config = self.config();
                config.preview.layouts.iter().any(|one| one.when == *when)
            }
            Level::All => true,
        }
    }
}
