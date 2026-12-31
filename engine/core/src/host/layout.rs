//! Which previews an item has, in which row and in which order. There are three
//! levels, and the closest one that says anything counts: the item itself, the
//! items like it, and all items.

// spec: docs/specs/previews.md

use super::Host;
use crate::{
    catalog::Mark,
    config::{Arrangement, Config, Layout, PreviewSettings},
    item::{flag, Item},
    plugin::Kind,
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
fn alike(item: &Item, kind: &Kind) -> (String, String) {
    let first = item.kind.chars().next().map_or(0, char::len_utf8);
    let (first, rest) = item.kind.split_at(first);
    let end = if item.kind.ends_with(['h', 's', 'x']) { "es" } else { "s" };
    let name = format!("{}{rest}{end}", first.to_uppercase());
    match (kind.far, item.is(flag::LOCAL)) {
        (false, _) => (format!("kind:{}", item.kind), name),
        (_, true) => (format!("kind:{} is:local", item.kind), format!("{name} on this Mac")),
        (_, false) => (format!("kind:{} !is:local", item.kind), format!("{name} elsewhere")),
    }
}

/// Write these rows down for a level of the config, or say nothing there.
fn say(preview: &mut PreviewSettings, level: &Level, rows: Option<Arrangement>) {
    let Level::Like(when) = level else {
        return preview.set(rows.unwrap_or_default());
    };
    let at = preview.layouts.iter().position(|one| **one.when.text() == **when);
    let Some(rows) = rows else {
        preview.layouts.extract_if(.., |one| **one.when.text() == **when).next();
        return;
    };
    let at = at.unwrap_or_else(|| {
        preview.layouts.push(Layout { when: when.into(), ..Layout::default() });
        preview.layouts.len() - 1
    });
    preview.layouts[at].set(rows);
}

impl Host {
    /// The levels of an item with their names, the closest first.
    pub fn levels(&self, item: &Item) -> [(Level, String); 3] {
        let (own, name) = alike(item, &self.kind(&item.kind));
        // One that the user wrote for such items is as good as ours.
        let config = self.config();
        let like = match config.preview.layout(item, self.world.now()) {
            Some(layout) if **layout.when.text() != *own => {
                (layout.when.to_string(), layout.when.to_string())
            }
            _ => (own, name),
        };
        [
            (Level::Item, format!("Only {}", item.name)),
            (Level::Like(like.0), like.1),
            (Level::All, "All items".to_string()),
        ]
    }

    /// What holds for an item, and the level that says so.
    pub fn layout(&self, item: &Item) -> (Level, Arrangement) {
        if let Some(own) = self.marked(&item.id).previews {
            return (Level::Item, own);
        }
        let preview = &self.config().preview;
        match preview.layout(item, self.world.now()) {
            Some(layout) => (Level::Like(layout.when.to_string()), layout.rows()),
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
            let mut preview = Config::parse(text, self.world.product())?.preview;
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
        if *level > Level::Item && self.marked(&item.id).previews.is_some() {
            self.set_layout(item, &Level::Item, None)?;
        }
        if *level == Level::All {
            // Several can fit, and each of them would hide the change.
            while let Some(layout) = self.config().preview.layout(item, self.world.now()) {
                self.set_layout(item, &Level::Like(layout.when.to_string()), None)?;
            }
        }
        match rows {
            Some(rows) => self.set_layout(item, level, Some(rows)),
            None => Ok(()),
        }
    }
}
