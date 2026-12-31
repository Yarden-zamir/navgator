//! Which previews an item has, in which row and in which order. There are three
//! levels, and the closest one that says anything counts: the item itself, the
//! items like it, and all items.

// spec: docs/specs/previews.md

use super::{
    past::{Change, Turn},
    Host,
};
use crate::{
    config::{
        change::{rewrite, with_value},
        Arrangement, Config, Layout, PreviewSettings,
    },
    edit::toml_to_json,
    item::{flag, Item},
    plugin::Kind,
    problem::Problem,
    product::Product,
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

/// What the config and the item itself say about the rows.
#[derive(Clone, PartialEq)]
struct Levels {
    own: Option<Arrangement>,
    all: PreviewSettings,
}

impl Levels {
    /// Write these rows down for a level, or say nothing there.
    fn set(&mut self, level: &Level, rows: Option<Arrangement>) {
        let when = match level {
            Level::Item => return self.own = rows,
            Level::All => return self.all.set(rows.unwrap_or_default()),
            Level::Like(when) => when,
        };
        let layouts = &mut self.all.layouts;
        let at = layouts.iter().position(|one| **one.when.text() == **when);
        match (at, rows) {
            (Some(at), Some(rows)) => layouts[at].set(rows),
            (Some(at), None) => drop(layouts.remove(at)),
            (None, Some(rows)) => {
                let mut new = Layout { when: when.into(), ..Layout::default() };
                new.set(rows);
                layouts.push(new);
            }
            (None, None) => {}
        }
    }

    /// Let a level decide for this item. What is closer to the item goes away,
    /// or nobody would see the change.
    fn give(&mut self, item: &Item, level: &Level, rows: Option<Arrangement>, now: i64) {
        if *level > Level::Item {
            self.own = None;
        }
        if *level == Level::All {
            // Several can fit, and each of them would hide the change.
            self.all.layouts.retain(|layout| !layout.when.matches(item, now));
        }
        if rows.is_some() {
            self.set(level, rows);
        }
    }
}

/// The text of the config with these previews. What stays the same stays as the
/// user wrote it.
fn write_down(
    text: &str,
    before: &PreviewSettings,
    after: &PreviewSettings,
    product: &Product,
) -> Result<String, Problem> {
    let mut text = text.to_string();
    let rows = [
        ("preview.off", &before.off, &after.off),
        ("preview.top", &before.top, &after.top),
        ("preview.bottom", &before.bottom, &after.bottom),
    ];
    for (path, before, after) in rows {
        if before != after {
            text = with_value(&text, path, &json!(after), product)?;
        }
    }
    if before.layouts != after.layouts {
        let written = &toml_to_json(&text)?["preview"]["layouts"];
        let layouts = after.layouts.iter().map(|layout| {
            let at = before.layouts.iter().position(|have| have == layout);
            at.map_or_else(|| json!(layout), |at| written[at].clone())
        });
        let layouts = Value::Array(layouts.collect());
        text = with_value(&text, "preview.layouts", &layouts, product)?;
    }
    Ok(text)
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

    /// Say it for a level, or say nothing there any more. `what` is for the undo.
    pub fn set_layout(
        self: &Arc<Self>,
        what: &str,
        item: &Item,
        level: &Level,
        rows: Option<&Arrangement>,
    ) -> Result<(), Problem> {
        self.arrange(what, item, |levels| levels.set(level, rows.cloned()))
    }

    /// Let a level decide for this item, with these rows. What is closer to the
    /// item goes away, or nobody would see the change.
    pub fn use_level(
        self: &Arc<Self>,
        what: &str,
        item: &Item,
        level: &Level,
        rows: Option<&Arrangement>,
    ) -> Result<(), Problem> {
        let now = self.world.now();
        self.arrange(what, item, |levels| levels.give(item, level, rows.cloned(), now))
    }

    /// Say for another level what was said for `from`, which goes back to the
    /// rows that it had `before`.
    pub fn move_level(
        self: &Arc<Self>,
        what: &str,
        item: &Item,
        (from, before): (&Level, &Arrangement),
        (to, rows): (&Level, &Arrangement),
    ) -> Result<(), Problem> {
        let now = self.world.now();
        self.arrange(what, item, |levels| {
            // A wider level clears the closer ones by itself.
            if to < from {
                levels.set(from, Some(before.clone()));
            }
            levels.give(item, to, Some(rows.clone()), now);
        })
    }

    /// Change the rows at all levels in one step.
    fn arrange(
        self: &Arc<Self>,
        what: &str,
        item: &Item,
        edit: impl Fn(&mut Levels),
    ) -> Result<(), Problem> {
        let own = self.marked(&item.id).previews;
        let before = Levels { own, all: self.config().preview.clone() };
        let mut after = before.clone();
        edit(&mut after);
        let mut changes = Vec::new();
        if after.all != before.all {
            let product = self.world.product();
            let texts = rewrite(&*self.world, |text| {
                // From the file: the user or another program can have changed it.
                let all = Config::parse(text, product)?.preview;
                let mut levels = Levels { own: None, all: all.clone() };
                edit(&mut levels);
                write_down(text, &all, &levels.all, product)
            })?;
            changes.extend(texts.map(Change::Config));
        }
        let mut marked = Ok(());
        if after.own != before.own {
            marked = self.mark(&item.id, |mark| mark.previews.clone_from(&after.own));
            if marked.is_ok() {
                let turn = Turn { before: before.own, after: after.own };
                changes.push(Change::Rows(item.id.clone(), turn));
            }
        }
        self.did(what, changes)?;
        marked
    }
}
