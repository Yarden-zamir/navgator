//! What the user said about items, in files that outlive every scan.

// spec: docs/specs/user-data.md

use super::{items::State, Host};
use crate::{
    catalog::{Mark, Marks},
    item::{kind, Item, ItemId},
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

impl State {
    /// A branch that the user opened has a checkout from then on, and a search
    /// finds it for as long as it exists. So it stays in the list only for
    /// what the user said about it, and only while its repo is there.
    pub(super) fn stays(&self, id: &ItemId) -> bool {
        let Some((_, item)) = self.kept.get(id) else {
            return false;
        };
        let said = self.marks.get(id).is_some_and(|mark| {
            let only_opened = Mark { opened: mark.opened, ..Mark::default() };
            *mark != only_opened
        });
        item.kind != kind::BRANCH
            || said && item.parent.as_ref().is_some_and(|repo| self.is_listed(repo))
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

    /// Change what the user said about an item. Nothing changes when it cannot
    /// be saved.
    pub fn mark(
        self: &Arc<Self>,
        id: &ItemId,
        change: impl FnOnce(&mut Mark),
    ) -> Result<(), Problem> {
        let names = self.catalog().names(id);
        let mut state = self.state.held();
        for id in &names {
            // An item of the live search that the user cared for stays.
            if let Some(found) = state.found_live(id) {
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
        self.mark(id, |mark| mark.opened = Some(now))
    }
}
