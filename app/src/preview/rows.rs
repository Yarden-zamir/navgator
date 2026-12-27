//! The two rows of previews: which one a preview is in, and how it gets to
//! another place. The config remembers it by the name of the preview, so it
//! holds for each item that has it.

use navgator_core::{
    host::{Host, TabOf},
    item::Item,
    problem::Problem,
};
use serde_json::{json, Value};
use std::sync::Arc;

/// All previews of an item.
#[derive(Default)]
pub struct Rows {
    pub top: Vec<TabOf>,
    pub bottom: Vec<TabOf>,
    pub off: Vec<TabOf>,
}

/// A place in the rows, seen from another preview or from the ends.
#[derive(Clone, Debug, PartialEq)]
pub enum To {
    Before(String),
    After(String),
    /// The start or the end of a row. `below` is the lower one.
    First {
        below: bool,
    },
    Last {
        below: bool,
    },
}

impl Rows {
    pub fn of(host: &Host, item: &Item) -> Self {
        let config = host.config();
        let mut rows = Self::default();
        for tab in host.all_tabs(item) {
            let key = tab.key();
            let row = if config.preview.off.contains(&key) {
                &mut rows.off
            } else if config.preview.is_below(&key) {
                &mut rows.bottom
            } else {
                &mut rows.top
            };
            row.push(tab);
        }
        rows
    }

    /// Where a step up or down leads. From the end of a row it goes on in the
    /// other one.
    pub fn step(&self, key: &str, down: bool) -> Option<To> {
        for (below, row) in [(false, &self.top), (true, &self.bottom)] {
            let Some(at) = row.iter().position(|tab| tab.key() == key) else {
                continue;
            };
            let next = match down {
                true => row.get(at + 1).map(|tab| To::After(tab.key())),
                false => at
                    .checked_sub(1)
                    .map(|before| To::Before(row[before].key())),
            };
            return next.or(match (below, down) {
                (false, true) => Some(To::First { below: true }),
                (true, false) => Some(To::Last { below: false }),
                _ => None,
            });
        }
        None
    }
}

/// Move a preview, and remember it.
pub fn shift(host: &Arc<Host>, item: &Item, key: &str, to: &To) -> Result<(), Problem> {
    let rows = Rows::of(host, item);
    let keys = |row: &[TabOf]| row.iter().map(TabOf::key).collect::<Vec<_>>();
    let (mut top, mut bottom) = (keys(&rows.top), keys(&rows.bottom));
    top.retain(|have| have != key);
    bottom.retain(|have| have != key);
    let rest = top.clone();
    let find = |row: &[String], beside: &String| row.iter().position(|have| have == beside);
    match to {
        To::First { below: true } => bottom.insert(0, key.to_string()),
        To::Last { below: true } => bottom.push(key.to_string()),
        To::First { below: false } => top.insert(0, key.to_string()),
        To::Last { below: false } => top.push(key.to_string()),
        To::Before(beside) | To::After(beside) => {
            let after = usize::from(matches!(to, To::After(_)));
            if let Some(at) = find(&top, beside) {
                top.insert(at + after, key.to_string());
            } else if let Some(at) = find(&bottom, beside) {
                bottom.insert(at + after, key.to_string());
            } else {
                return Ok(());
            }
        }
    }
    let mut settings = host.config().preview.clone();
    // Without a choice of the user, the plugins say what comes first.
    settings.arrange(&top, &bottom, top != rest);
    let mut value = json!(settings);
    if let (true, Value::Object(value)) = (settings.off.is_empty(), &mut value) {
        value.remove("off");
    }
    host.set_config("preview", &value)
}

/// Show a preview, or leave it out.
pub fn switch(host: &Arc<Host>, key: &str, on: bool) -> Result<(), Problem> {
    let mut off = host.config().preview.off.clone();
    off.retain(|have| have != key);
    if !on {
        off.push(key.to_string());
    }
    host.set_config("preview.off", &json!(off))
}
