//! Which checkouts have changes that no commit has.
//!
//! Only `git status` knows, and it takes far longer than reading the files of
//! git. So a scan uses the last known answer from here, and `watch` looks for
//! a new one behind it. The answers live in the cache folder, because the app
//! finds them and the command line shows them too.

use super::run::{Failed, Git};
use navgator_core::plugin::Cancel;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    sync::{Condvar, Mutex, MutexGuard, OnceLock},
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

#[derive(Default)]
pub struct Flags {
    /// `None` keeps them in memory only.
    file: Option<PathBuf>,
    state: Mutex<State>,
    bell: Condvar,
}

/// The flags of this Mac. They are facts about the disk, so there is one set.
pub fn flags() -> &'static Flags {
    static FLAGS: OnceLock<Flags> = OnceLock::new();
    // A test must not touch the files of the user.
    FLAGS.get_or_init(|| Flags::at((!cfg!(test)).then(|| cache().join("dirty.json"))))
}

/// The cache folder of `world::Mac::new`. Nobody hands the world to a source.
fn cache() -> PathBuf {
    if let Some(all) = env::var_os("NAVGATOR_HOME") {
        return PathBuf::from(all).join("cache");
    }
    env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| crate::files::paths::home().join(".cache"))
        .join("navgator")
}

/// Ask git. It stops at the first change, and it runs with a low priority.
pub fn look(checkout: &Path, cancel: &Cancel) -> Result<bool, Failed> {
    // The config can hide new files, and those are only here too.
    let args = [
        "status",
        "--porcelain",
        "-z",
        "--no-renames",
        "--untracked-files=normal",
    ];
    Git::at(checkout).until(cancel).says_anything(&args)
}

impl Flags {
    pub fn at(file: Option<PathBuf>) -> Self {
        // A cache that cannot be read is no cache.
        let kept = file
            .as_ref()
            .and_then(|file| fs::read(file).ok())
            .and_then(|text| serde_json::from_slice(&text).ok());
        Self {
            file,
            state: Mutex::new(State {
                kept: kept.unwrap_or_default(),
                ..State::default()
            }),
            bell: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|bad| bad.into_inner())
    }

    pub fn get(&self, checkout: &str) -> Option<Known> {
        self.lock().kept.checkouts.get(checkout).cloned()
    }

    pub fn is_dirty(&self, checkout: &str) -> bool {
        self.get(checkout).is_some_and(|known| known.dirty)
    }

    /// A look starts now. What is edited from here on needs another one.
    pub fn begin(&self, checkout: &str) {
        self.lock().edited.remove(checkout);
    }

    /// The answer of a look that began at `began`, when the files of git had
    /// changed last at `changed`.
    pub fn learn(&self, checkout: &str, dirty: bool, changed: Option<i64>, began: i64) {
        let changed = changed.unwrap_or(0);
        // A change in the same second can be before or after the look. A time
        // in the future says nothing.
        let unsure = (began - 1..began + 60).contains(&changed);
        let mut state = self.lock();
        let old = unsure || state.edited.contains(checkout);
        let new = Known {
            dirty,
            changed: (!old).then_some(changed),
        };
        let before = state
            .kept
            .checkouts
            .insert(checkout.to_string(), new.clone());
        state.unsaved |= before.as_ref() != Some(&new);
        if before.is_some_and(|before| before.dirty) != dirty {
            state.rings += 1;
            self.bell.notify_all();
        }
    }

    /// The look that began gave no answer.
    pub fn still_old(&self, checkout: &str) {
        self.lock().edited.insert(checkout.to_string());
    }

    pub fn is_unsaved(&self) -> bool {
        self.lock().unsaved
    }

    /// Someone wrote a file in there.
    pub fn edited(&self, checkout: &str) {
        let mut state = self.lock();
        state.edited.insert(checkout.to_string());
        let known = state.kept.checkouts.entry(checkout.to_string());
        let known = known.or_insert(Known {
            dirty: false,
            changed: Some(0),
        });
        if known.changed.take().is_some() {
            state.unsaved = true;
        }
        state.rings += 1;
        self.bell.notify_all();
    }

    /// The system lost count below `folder`.
    pub fn edited_below(&self, folder: &Path) {
        let known = self
            .lock()
            .kept
            .checkouts
            .keys()
            .cloned()
            .collect::<Vec<_>>();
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
        let waited = self
            .bell
            .wait_timeout_while(state, limit, |state| state.rings == rings);
        waited.unwrap_or_else(|bad| bad.into_inner()).0.rings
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
        let text = serde_json::to_vec(&state.kept);
        drop(state);
        let new = file.with_extension(format!("{}.new", std::process::id()));
        let saved = text.map_err(Into::into).and_then(|text| {
            fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
            fs::write(&new, text)?;
            fs::rename(&new, file)
        });
        if let Err(error) = saved {
            // Only the next start is slower. The app has the answers.
            let error: std::io::Error = error;
            eprintln!("navgator: cannot keep what changed: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::fixture::Desk, *};

    #[test]
    fn git_says_what_no_commit_has() {
        let desk = Desk::new();
        let clone = desk.clone_of("acorn/tidepool");
        let look = || look(&clone, &Cancel::default()).expect("git answers");
        fs::write(clone.join(".env"), "").expect("written");
        assert!(!look(), "git ignores it");
        fs::write(clone.join("new"), "").expect("written");
        assert!(look());
        fs::remove_file(clone.join("new")).expect("removed");
        fs::write(clone.join("file.txt"), "mine").expect("written");
        assert!(look());
        assert!(super::look(&desk.path("nowhere"), &Cancel::default()).is_err());
        // Someone does not want to see new files, but they are only here.
        desk.git_in(&clone, &["checkout", "-q", "file.txt"]);
        desk.git_in(&clone, &["config", "status.showUntrackedFiles", "no"]);
        assert!(!look());
        fs::write(clone.join("new"), "").expect("written");
        assert!(look());
    }

    #[test]
    fn an_answer_is_old_after_an_edit() {
        let folder = tempfile::tempdir().expect("a folder");
        let there = folder.path().to_str().expect("text");
        let file = folder.path().join("cache/dirty.json");
        let flags = Flags::at(Some(file.clone()));
        let changed = || flags.get(there).expect("known").changed;
        flags.begin(there);
        flags.learn(there, true, Some(10), 100);
        flags.learn("/nowhere", true, Some(10), 100);
        assert_eq!(changed(), Some(10));
        flags.heard(7);
        flags.save(false);
        let again = Flags::at(Some(file));
        assert!(again.is_dirty(there) && again.event() == Some(7));
        assert_eq!(again.get("/nowhere"), None, "it is gone");

        flags.edited(there);
        assert!(
            flags.is_dirty(there) && changed().is_none(),
            "the old flag stays"
        );
        flags.begin(there);
        flags.edited(there);
        flags.learn(there, false, Some(10), 100);
        assert_eq!(changed(), None, "someone wrote during the look");
        flags.begin(there);
        flags.learn(there, false, Some(100), 100);
        assert_eq!(changed(), None, "the same second");
        flags.learn(there, false, Some(9_000), 100);
        assert_eq!(changed(), Some(9_000), "a wrong clock");
        flags.edited_below(folder.path().parent().expect("a folder"));
        assert_eq!(changed(), None);
    }
}
