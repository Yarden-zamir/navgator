//! What the user said about items, in files that outlive every scan.

// spec: docs/specs/user-data.md

use super::{items::State, Host};
use crate::{
    catalog::{Mark, Marks},
    item::{Item, ItemId},
    problem::Problem,
    sync::{Held, Shared},
    world::{Place, World},
};
use serde::{de::DeserializeOwned, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, RwLock},
};

/// So long, a value stands before it counts as what the user wants.
const DAY: i64 = 86_400;

/// Files of the user in [`Place::User`]. After another program changed one,
/// call [`Host::reload_user`].
pub const MARKS: &str = "marks.json";
pub const KEPT: &str = "kept.json";

/// Items of a live search that the user cared for, with their source.
pub type Kept = BTreeMap<ItemId, (String, Item)>;

/// The user said nothing about it, and only used it.
fn is_only_use(mark: &Mark) -> bool {
    *mark == Mark { opened: mark.opened, ..Mark::default() }
}

/// The part of an id before the first `:`, which is of one plugin. That of a
/// path is of many.
pub(super) fn space(id: &ItemId) -> Option<&str> {
    let (space, _) = id.as_str().split_once(':')?;
    (space != "path").then_some(space)
}

/// A file of the user and what it says. A change goes to the disk first and
/// counts then. That can wait for another program, and whoever only asks what
/// it says does not wait with it.
pub(super) struct Said<T> {
    name: &'static str,
    now: RwLock<Arc<T>>,
    /// Held by the one that changes it.
    turn: Mutex<()>,
}

impl<T: Default + PartialEq + Serialize + DeserializeOwned> Said<T> {
    pub(super) fn new(name: &'static str) -> Self {
        Self { name, now: RwLock::default(), turn: Mutex::default() }
    }

    pub(super) fn now(&self) -> Arc<T> {
        Arc::clone(&self.now.seen())
    }

    /// Gives whether it says something else now.
    pub(super) fn read(&self, world: &dyn World) -> Result<bool, Problem> {
        let _turn = self.turn.held();
        let new = self.parse(world, world.read(Place::User, self.name)?)?;
        let old = std::mem::replace(&mut *self.now.changed(), Arc::new(new));
        Ok(old != self.now())
    }

    fn parse(&self, world: &dyn World, text: Option<String>) -> Result<T, Problem> {
        let all = text.map_or_else(|| Ok(T::default()), |text| serde_json::from_str(&text));
        all.map_err(|error| {
            let path = world.path(Place::User, self.name);
            let path = path.map_or_else(|| self.name.to_string(), |path| world.show_path(&path));
            Problem::new("Cannot read your tags and notes")
                .because(format!("{path}: {error}. Nothing changes until it is right."))
        })
    }

    /// Another program, such as the command line, may have changed it since we
    /// read it, so this starts from what is there.
    fn change(&self, world: &dyn World, change: impl FnOnce(&mut T)) -> Result<(), Problem> {
        let failed = || Problem::new("Cannot save your change");
        let _turn = self.turn.held();
        let mut change = Some(change);
        let mut result = None;
        world.change(Place::User, self.name, &mut |text| {
            let mut all = self.parse(world, text)?;
            change.take().ok_or_else(failed)?(&mut all);
            let text = serde_json::to_string_pretty(&all);
            result = Some(all);
            text.map_err(|error| failed().because(error))
        })?;
        *self.now.changed() = Arc::new(result.ok_or_else(failed)?);
        Ok(())
    }
}

impl State {
    /// What is brief ([`crate::plugin::Kind::brief`]) stays in the list only for
    /// what the user said about it, and only while its parent is there. A
    /// search finds it for as long as it exists.
    pub(super) fn stays(&self, id: &ItemId, kept: &Kept, marks: &Marks) -> bool {
        let Some((_, item)) = kept.get(id) else {
            return false;
        };
        let said = marks.get(id).is_some_and(|mark| !is_only_use(mark));
        !self.brief.contains(&item.kind)
            || said && item.parent.as_ref().is_some_and(|parent| self.is_listed(parent))
    }
}

impl Host {
    /// Another program changed the tags and notes.
    pub fn reload_user(self: &Arc<Self>) -> Result<(), Problem> {
        let news = [self.marks.read(&*self.world)?, self.kept.read(&*self.world)?];
        if news.contains(&true) {
            self.later();
        }
        Ok(())
    }

    /// When something private is gone, no note says when it was used. What the
    /// user said about it stays: only they take that back. What only other settings
    /// bring is gone when those of now stood for a day, because a form writes each
    /// value that the user passes.
    pub(super) fn forget_uses(&self, number: u64) -> Result<(), Problem> {
        let marks = self.marks.now();
        let used = marks.iter().filter(|(_, mark)| is_only_use(mark)).map(|(id, _)| id);
        let state = self.state.held();
        let Some(found) = state.found.iter().find(|found| found.number == number) else {
            return Ok(());
        };
        let quiet = self.world.now() >= found.since + DAY;
        let gone = used.filter(|id| {
            space(id).is_some_and(|space| found.spaces.contains(space))
                && !found.items.contains_key(*id)
                && (quiet || !found.spared.contains(*id))
        });
        let gone = gone.collect::<Vec<_>>();
        drop(state);
        if gone.is_empty() {
            return Ok(());
        }
        self.marks.change(&*self.world, |marks| {
            marks.retain(|id, mark| !(is_only_use(mark) && gone.contains(&id)));
        })
    }

    /// What the user said about a private item of a search keeps a copy of it, and
    /// that goes at the next start when they took all of it back.
    pub(super) fn forget_private(&self) -> Result<(), Problem> {
        let text = self.world.read(Place::User, MARKS);
        if text.and_then(|text| self.marks.parse(&*self.world, text)).is_err() {
            // Nobody knows what they said, and they heard of that already.
            return Ok(());
        }
        let (kept, marks) = (self.kept.now(), self.marks.now());
        let state = self.state.held();
        let goes = |(id, (source, _)): &(&ItemId, &(String, Item))| {
            marks.get(id).is_none_or(is_only_use) && self.can_be_private(&state, source)
        };
        let gone = kept.iter().filter(goes).map(|(id, _)| id).collect::<Vec<_>>();
        drop(state);
        if gone.is_empty() {
            return Ok(());
        }
        self.kept.change(&*self.world, |kept| kept.retain(|id, _| !gone.contains(&id)))
    }

    /// Change what the user said about an item. Nothing changes when it cannot
    /// be saved.
    pub fn mark(
        self: &Arc<Self>,
        id: &ItemId,
        change: impl FnOnce(&mut Mark),
    ) -> Result<(), Problem> {
        self.mark_as(id, true, change)
    }

    /// With `keep`, an item of the live search stays from now on.
    fn mark_as(
        self: &Arc<Self>,
        id: &ItemId,
        keep: bool,
        change: impl FnOnce(&mut Mark),
    ) -> Result<(), Problem> {
        let names = self.catalog().names(id);
        for id in names.iter().filter(|_| keep) {
            // An item of the live search that the user cared for stays.
            let found = self.state.held().found_live(id);
            if let Some(found) = found {
                self.kept.change(&*self.world, |kept| {
                    kept.insert(id.clone(), found);
                })?;
            }
        }
        self.marks.change(&*self.world, |marks| {
            let mut mark = Mark::of(&names, marks);
            change(&mut mark);
            // Every name that has a mark says the same, so that a note on a
            // repo stays when its clone comes and when it goes.
            for (at, id) in names.iter().enumerate() {
                if mark == Mark::default() {
                    marks.remove(id);
                } else if at == 0 || marks.contains_key(id) {
                    marks.insert(id.clone(), mark.clone());
                }
            }
        })?;
        self.later();
        Ok(())
    }

    pub fn marked(&self, id: &ItemId) -> Mark {
        Mark::of(&self.catalog().names(id), &self.marks.now())
    }

    /// The user opened the item now.
    pub fn opened(self: &Arc<Self>, id: &ItemId) -> Result<(), Problem> {
        let now = self.world.now();
        // To run a command of the shell history says nothing about it, and
        // would copy it into a file for ever.
        let keep = !self.is_private(id);
        self.mark_as(id, keep, |mark| mark.opened = Some(now))
    }
}
