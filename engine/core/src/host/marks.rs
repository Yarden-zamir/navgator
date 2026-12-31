//! What the user said about items, in files that outlive every scan.

// spec: docs/specs/user-data.md

use super::{items::State, Host};
use crate::{
    catalog::{Mark, Marks},
    item::{Item, ItemId},
    problem::Problem,
    sync::Held,
    world::Place,
};
use serde::{de::DeserializeOwned, Serialize};
use std::{collections::BTreeMap, sync::Arc};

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

impl State {
    /// What is brief ([`crate::plugin::Kind::brief`]) stays in the list only for
    /// what the user said about it, and only while its parent is there. A
    /// search finds it for as long as it exists.
    pub(super) fn stays(&self, id: &ItemId) -> bool {
        let Some((_, item)) = self.kept.get(id) else {
            return false;
        };
        let said = self.marks.get(id).is_some_and(|mark| !is_only_use(mark));
        !self.brief.contains(&item.kind)
            || said && item.parent.as_ref().is_some_and(|parent| self.is_listed(parent))
    }
}

impl Host {
    pub(super) fn read_user<T: Default + DeserializeOwned>(
        &self,
        name: &str,
    ) -> Result<T, Problem> {
        self.parse_user(name, self.world.read(Place::User, name)?)
    }

    fn parse_user<T: Default + DeserializeOwned>(
        &self,
        name: &str,
        text: Option<String>,
    ) -> Result<T, Problem> {
        let all = text.map_or_else(|| Ok(T::default()), |text| serde_json::from_str(&text));
        all.map_err(|error| {
            let path = self.world.path(Place::User, name);
            let path = path.map_or_else(|| name.to_string(), |path| self.world.show_path(&path));
            Problem::new("Cannot read your tags and notes")
                .because(format!("{path}: {error}. Nothing changes until it is right."))
        })
    }

    /// Change a file of the user. Another program, such as the command line,
    /// may have changed it since we read it, so this starts from what is there.
    fn change_user<T: Default + DeserializeOwned + Serialize>(
        &self,
        name: &str,
        change: impl FnOnce(&mut T),
    ) -> Result<T, Problem> {
        let failed = || Problem::new("Cannot save your change");
        let mut change = Some(change);
        let mut result = None;
        self.world.change(Place::User, name, &mut |text| {
            let mut all = self.parse_user::<T>(name, text)?;
            change.take().ok_or_else(failed)?(&mut all);
            let text = serde_json::to_string_pretty(&all);
            result = Some(all);
            text.map_err(|error| failed().because(error))
        })?;
        result.ok_or_else(failed)
    }

    /// Another program changed the tags and notes.
    pub fn reload_user(self: &Arc<Self>) -> Result<(), Problem> {
        let (marks, kept) = (self.read_user(MARKS)?, self.read_user(KEPT)?);
        let mut state = self.state.held();
        if (&state.marks, &state.kept) != (&marks, &kept) {
            (state.marks, state.kept) = (marks, kept);
            drop(state);
            self.later();
        }
        Ok(())
    }

    /// When something private is gone, no note says when it was used. What the
    /// user said about it stays: only they take that back.
    pub(super) fn forget_uses(&self, number: u64) -> Result<(), Problem> {
        let mut state = self.state.held();
        let Some(found) = state.found.iter().find(|found| found.number == number) else {
            return Ok(());
        };
        let is_gone = |id: &ItemId, mark: &Mark| {
            is_only_use(mark)
                && space(id).is_some_and(|space| found.spaces.contains(space))
                && !found.items.contains_key(id)
        };
        if state.marks.iter().any(|(id, mark)| is_gone(id, mark)) {
            state.marks = self.change_user(MARKS, |marks: &mut Marks| {
                marks.retain(|id, mark| !is_gone(id, mark));
            })?;
        }
        Ok(())
    }

    /// Older versions kept a copy of each private item that the user opened
    /// from a search, such as a command of the shell history.
    pub(super) fn let_go_of_private(&self) -> Result<(), Problem> {
        let (kept, marks) = {
            let state = self.state.held();
            (state.kept.clone(), state.marks.clone())
        };
        let goes = |id: &ItemId, (source, item): &(String, Item)| {
            let item = Item { sources: vec![source.clone()], ..item.clone() };
            marks.get(id).is_none_or(is_only_use) && self.is_private(&item)
        };
        let gone = kept.iter().filter(|(id, one)| goes(id, one)).map(|(id, _)| id.clone());
        let gone = gone.collect::<Vec<_>>();
        if !gone.is_empty() {
            let mut state = self.state.held();
            state.kept = self.change_user(KEPT, |kept: &mut Kept| {
                kept.retain(|id, _| !gone.contains(id));
            })?;
        }
        Ok(())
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
        let mut state = self.state.held();
        for id in &names {
            // An item of the live search that the user cared for stays.
            if let Some(found) = state.found_live(id).filter(|_| keep) {
                state.kept = self.change_user(KEPT, |kept: &mut Kept| {
                    kept.insert(id.clone(), found);
                })?;
            }
        }
        state.marks = self.change_user(MARKS, |marks: &mut Marks| {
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
        drop(state);
        self.later();
        Ok(())
    }

    pub fn marked(&self, id: &ItemId) -> Mark {
        Mark::of(&self.catalog().names(id), &self.state.held().marks)
    }

    /// The user opened the item now.
    pub fn opened(self: &Arc<Self>, id: &ItemId) -> Result<(), Problem> {
        let now = self.world.now();
        // To run a command of the shell history says nothing about it, and
        // would copy it into a file for ever.
        let item = self.catalog().get(id).map(|entry| entry.item.clone());
        let keep = !item.is_some_and(|item| self.is_private(&item));
        self.mark_as(id, keep, |mark| mark.opened = Some(now))
    }
}
