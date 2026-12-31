//! The two rows of previews: which one a preview is in, and how it gets to
//! another place. What the user changes holds for the level that counts now: the
//! item, the items like it, or all of them.

use navgator_core::{
    config::Arrangement,
    host::{layout::Level, Host, TabOf},
    item::Item,
    problem::Problem,
};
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

/// The user changed the rows at one level. The same can be said for another one.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    /// What the user did, such as "Readme moved".
    pub what: String,
    pub level: Level,
    pub before: Arrangement,
    pub now: Arrangement,
}

impl Rows {
    pub fn of(host: &Host, item: &Item) -> Self {
        let (_, layout) = host.layout(item);
        let mut rows = Self::default();
        for tab in host.all_tabs(item) {
            let key = tab.key();
            let row = if layout.off.contains(&key) {
                &mut rows.off
            } else if layout.is_below(&key) {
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
                false => at.checked_sub(1).map(|before| To::Before(row[before].key())),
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

fn change(
    host: &Arc<Host>,
    what: &str,
    item: &Item,
    change: impl FnOnce(&mut Arrangement),
) -> Result<Moved, Problem> {
    let (level, before) = host.layout(item);
    let mut now = before.clone();
    change(&mut now);
    host.set_layout(what, item, &level, Some(&now))?;
    Ok(Moved { what: what.to_string(), level, before, now })
}

/// Put those that the user sees in the order in which they see them. A website
/// that came to the front is elsewhere in the config.
fn as_seen(row: &mut [String], seen: &[String]) {
    let mut order = seen.iter().filter(|key| row.contains(key));
    let order = order.by_ref().cloned().collect::<Vec<_>>();
    let places = row.iter_mut().filter(|key| seen.contains(key));
    for (place, key) in places.zip(order) {
        *place = key;
    }
}

/// Move a preview at the level that counts for the item. `seen` has the tabs of
/// a row as they are on the screen.
pub fn shift(
    host: &Arc<Host>,
    what: &str,
    item: &Item,
    key: &str,
    to: &To,
    seen: &[String],
) -> Result<Moved, Problem> {
    let rows = Rows::of(host, item);
    let keys = |row: &[TabOf]| row.iter().map(TabOf::key).collect::<Vec<_>>();
    let (mut top, mut bottom) = (keys(&rows.top), keys(&rows.bottom));
    as_seen(&mut top, seen);
    as_seen(&mut bottom, seen);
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
            }
        }
    }
    change(host, what, item, |rows| {
        // Without a choice of the user, the plugins say what comes first.
        rows.arrange(&top, &bottom, top != rest);
    })
}

/// Show a preview, or leave it out.
pub fn switch(
    host: &Arc<Host>,
    what: &str,
    item: &Item,
    key: &str,
    on: bool,
) -> Result<Moved, Problem> {
    change(host, what, item, |rows| {
        rows.off.retain(|have| have != key);
        if !on {
            rows.off.push(key.to_string());
        }
    })
}

/// Say the same for another level than the one where it was said.
pub fn instead(host: &Arc<Host>, item: &Item, moved: &Moved, level: &Level) -> Result<(), Problem> {
    if host.layout(item) != (moved.level.clone(), moved.now.clone()) {
        return Err(Problem::new("The rows are others by now")
            .because("Something changed them after the move, and that stays."));
    }
    host.move_level(&moved.what, item, (&moved.level, &moved.before), (level, &moved.now))
}
