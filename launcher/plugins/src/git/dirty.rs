//! Which checkouts have changes that no commit has.
//!
//! Only `git status` knows, and it takes far longer than reading the files of
//! git. So a scan uses the last known answer from here, and the watcher of the
//! folders looks for a new one behind it. The answers live in the cache folder, because the app
//! finds them and the command line shows them too.

use super::run::{Failed, Git};
use crate::paths;
use navgator_core::{plugin::Cancel, sync::Held};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// The answer for one checkout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Known {
    pub dirty: bool,
    /// `Item::changed` at that time. `None` when something may have changed
    /// since, so the answer is old.
    pub changed: Option<i64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    checkouts: BTreeMap<String, Known>,
    /// The last event of the disk that is in here.
    event: Option<u64>,
}

#[derive(Default)]
struct State {
    kept: Kept,
    /// Edited since the last look began.
    edited: HashSet<String>,
    unsaved: bool,
    /// Someone asked for all of them, also the old ones.
    all: bool,
    rings: u64,
}

/// They are facts about the disk, so there is one set, which `git` and `folders`
/// share.
#[derive(Default)]
pub struct Flags {
    /// `None` keeps them in memory only.
    file: Option<PathBuf>,
    state: Mutex<State>,
    bell: Condvar,
}

/// Ask git. It stops at the first change, and it runs with a low priority.
pub fn look(checkout: &Path, cancel: &Cancel) -> Result<bool, Failed> {
    // The config can hide new files, and those are only here too.
    let args = ["status", "--porcelain", "-z", "--no-renames", "--untracked-files=normal"];
    Git::at(checkout).until(cancel).says_anything(&args)
}

impl Flags {
    pub fn at(file: PathBuf) -> Self {
        // A cache that cannot be read is no cache.
        let text = fs::read(&file).ok();
        let kept = text.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        let state = Mutex::new(State { kept, ..State::default() });
        Self { file: Some(file), state, bell: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.held()
    }

    pub fn get(&self, checkout: &str) -> Option<Known> {
        self.lock().kept.checkouts.get(checkout).cloned()
    }

    pub fn is_dirty(&self, checkout: &str) -> bool {
        self.get(checkout).is_some_and(|known| known.dirty)
    }

    /// Keep what `ask` says about a checkout whose files of git had changed last
    /// at `changed`. What is edited meanwhile needs another look, and so does one
    /// without an answer.
    pub fn look<E>(
        &self,
        checkout: &str,
        changed: Option<i64>,
        ask: impl FnOnce() -> Result<Option<bool>, E>,
    ) -> Result<Option<bool>, E> {
        let began = paths::now();
        self.lock().edited.remove(checkout);
        let dirty = ask();
        match dirty {
            Ok(Some(dirty)) => self.learn(checkout, dirty, changed, began),
            _ => drop(self.lock().edited.insert(checkout.to_string())),
        }
        dirty
    }

    /// The answer of a look that began at `began`.
    pub fn learn(&self, checkout: &str, dirty: bool, changed: Option<i64>, began: i64) {
        let changed = changed.unwrap_or(0);
        // A change in the same second can be before or after the look. A time
        // in the future says nothing.
        let unsure = (began - 1..began + 60).contains(&changed);
        let mut state = self.lock();
        let old = unsure || state.edited.contains(checkout);
        let new = Known { dirty, changed: (!old).then_some(changed) };
        let before = state.kept.checkouts.insert(checkout.to_string(), new.clone());
        state.unsaved |= before.as_ref() != Some(&new);
        drop(state);
        if before.is_some_and(|before| before.dirty) != dirty {
            self.ring();
        }
    }

    pub fn is_unsaved(&self) -> bool {
        self.lock().unsaved
    }

    /// Someone wrote a file in there.
    pub fn edited(&self, checkout: &str) {
        let mut state = self.lock();
        state.edited.insert(checkout.to_string());
        let known = state.kept.checkouts.entry(checkout.to_string());
        let known = known.or_insert(Known { dirty: false, changed: Some(0) });
        let was_new = known.changed.take().is_some();
        state.unsaved |= was_new;
        drop(state);
        self.ring();
    }

    /// The system lost count below `folder`.
    pub fn edited_below(&self, folder: &Path) {
        let known = self.lock().kept.checkouts.keys().cloned().collect::<Vec<_>>();
        for path in known {
            if Path::new(&path).starts_with(folder) || folder.starts_with(&path) {
                self.edited(&path);
            }
        }
    }

    /// Someone searches for them, so look at the old ones too.
    pub fn want_all(&self) {
        self.lock().all = true;
        self.ring();
    }

    pub fn wants_all(&self) -> bool {
        self.lock().all
    }

    pub fn has_all(&self) {
        self.lock().all = false;
    }

    /// The last event of the disk whose edits are in here.
    pub fn event(&self) -> Option<u64> {
        self.lock().kept.event
    }

    pub fn heard(&self, event: u64) {
        let mut state = self.lock();
        state.kept.event = state.kept.event.max(Some(event));
    }

    /// Wake up whoever waits.
    pub fn ring(&self) {
        self.lock().rings += 1;
        self.bell.notify_all();
    }

    /// Wait for news after `rings`, at most for `limit`.
    pub fn wait(&self, rings: u64, limit: Duration) -> u64 {
        let state = self.lock();
        let waited = self.bell.wait_timeout_while(state, limit, |state| state.rings == rings);
        waited.unwrap_or_else(PoisonError::into_inner).0.rings
    }

    /// Keep the answers for the next start. A checkout that is gone goes.
    /// `event` also writes when only that is new.
    pub fn save(&self, event: bool) {
        let Some(file) = &self.file else { return };
        let mut state = self.lock();
        if !state.unsaved && !event {
            return;
        }
        // Without the folder around it, a disk is gone and may come back.
        state.kept.checkouts.retain(|path, _| {
            let path = Path::new(path);
            path.exists() || !path.parent().is_some_and(Path::exists)
        });
        state.unsaved = false;
        let text = serde_json::to_vec(&state.kept).expect("it is JSON");
        drop(state);
        let saved = paths::replace(file, &text);
        if let Err(error) = saved {
            // Only the next start is slower. The app has the answers.
            eprintln!("navgator: cannot keep what changed: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::fixture::Desk, *};
    use std::os::unix::fs::PermissionsExt;

    // spec: docs/specs/user-data.md#6
    #[test]
    fn an_answer_is_old_after_an_edit() {
        let desk = Desk::new();
        let path = desk.clone_of("acorn/tidepool");
        let there = path.to_str().expect("text");
        let file = desk.path("cache/dirty.json");
        let flags = Flags::at(file.clone());
        let changed = || flags.get(there).expect("known").changed;
        let git = || look(&path, &Cancel::default()).map(Some);
        for (script, dirty) in [
            ("echo >.env", false),
            // Someone does not want to see new files, but they are only here.
            ("git config status.showUntrackedFiles no; echo >new", true),
            ("rm new; echo mine >file.txt", true),
        ] {
            desk.sh(&path, script);
            assert_eq!(flags.look(there, Some(10), git), Ok(Some(dirty)), "{script}");
        }
        assert!(look(&desk.path("nowhere"), &Cancel::default()).is_err());
        flags.learn("/nowhere", true, Some(10), 100);
        flags.heard(7);
        flags.save(false);
        let mode = fs::metadata(&file).expect("saved").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "it names the projects");
        let again = Flags::at(file);
        assert!(again.is_dirty(there) && again.event() == Some(7) && changed() == Some(10));
        assert_eq!(again.get("/nowhere"), None, "it is gone");

        flags.edited(there);
        assert!(flags.is_dirty(there) && changed().is_none(), "the old flag stays");
        let clean = Ok::<_, ()>(Some(false));
        flags.look(there, Some(10), || clean.inspect(|_| flags.edited(there))).expect("clean");
        assert_eq!(changed(), None, "someone wrote during the look");
        flags.look(there, Some(10), || Err(())).expect_err("no answer");
        flags.learn(there, false, Some(10), 100);
        assert_eq!(changed(), None, "a look without an answer leaves it old");
        flags.look(there, Some(10), || clean).expect("clean");
        for (time, known, why) in [
            (10, Some(10), "from before the look"),
            (100, None, "the same second"),
            (9_000, Some(9_000), "a wrong clock"),
        ] {
            flags.learn(there, false, Some(time), 100);
            assert_eq!(changed(), known, "{why}");
        }
        flags.edited_below(&desk.path("code"));
        assert_eq!(changed(), None);
    }
}
