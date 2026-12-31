//! Keeps the list of names true, with as little work as it takes.
//!
//! Nothing is watched. macOS writes down which folders change, so the list
//! asks for that when the user opens the panel, and reads only those again.
//! What is new stands beside the saved list until it is worth a new one.
//! A disk with many builds and agents makes macOS lose some changes when one
//! listens all day, and a full look at a home folder can take a minute.

// spec: docs/specs/files.md

use super::{
    crawl::{self, Doubt},
    index::{Ask, List, Saved},
};
use crate::paths;
use navgator_core::sync::Held;
use navgator_mac::watch as events;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// With so many new names, each search takes a little longer.
const MANY: usize = 20_000;
/// Between two new lists, in seconds.
const OLD: u64 = 6 * 3600;
/// Between two looks at the date of each folder. It takes minutes on a large
/// disk, and finds next to nothing.
const DATES: u64 = 24 * 3600;
/// After a long time without a look there is much to tell.
const PATIENCE: Duration = Duration::from_secs(120);

/// The names in a folder that the saved list does not have.
#[derive(Clone, Debug, Default, PartialEq)]
struct Late {
    names: Vec<String>,
}

#[derive(Clone, Default)]
struct Now {
    saved: Option<Arc<Saved>>,
    /// The folders that changed since. The saved list may have them.
    late: Arc<BTreeMap<PathBuf, Late>>,
}

#[derive(Default)]
struct State {
    now: Now,
    /// All that happened before this event is known.
    event: u64,
    lost: BTreeSet<PathBuf>,
}

pub struct Keeper {
    file: PathBuf,
    top: PathBuf,
    state: Mutex<State>,
    /// One look at a time.
    busy: Mutex<()>,
    stop: AtomicBool,
}

fn seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

impl Keeper {
    pub fn new(file: PathBuf, top: &Path) -> Self {
        Self {
            file,
            // macOS tells of real paths.
            top: paths::real(top),
            state: Mutex::default(),
            busy: Mutex::default(),
            stop: AtomicBool::new(false),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.state.held().now.saved.is_some()
    }

    /// Whether a path can be in the list.
    fn counts(&self, path: &Path) -> bool {
        path.strip_prefix(&self.top).is_ok_and(|rest| {
            rest.iter().all(|part| {
                part.to_str().is_some_and(|part| !part.starts_with('.') && !crawl::is_dull(part))
            })
        })
    }

    /// Learn what changed since the last time. The first time takes a minute
    /// or two, and every other one a moment.
    pub fn refresh(&self) {
        let Ok(_busy) = self.busy.try_lock() else { return };
        crawl::be_quiet();
        if !self.is_ready() && !self.open() {
            return self.renew(None, false);
        }
        let (now, since) = {
            let state = self.state.held();
            (state.now.clone(), state.event)
        };
        let event = events::last();
        let mut changed = BTreeSet::new();
        let mut lost = BTreeSet::new();
        match events::past(&self.top, since, PATIENCE) {
            Some(events) => {
                for event in events {
                    let set = if event.lost { &mut lost } else { &mut changed };
                    set.insert(event.path);
                }
            }
            None => drop(lost.insert(self.top.clone())),
        }
        changed.retain(|path| self.counts(path));
        lost.retain(|path| self.counts(path));
        let late = self.read(&now, changed);
        let mut state = self.state.held();
        (state.now.late, state.event) = (Arc::new(late), event);
        state.lost.append(&mut lost);
        let made = state.now.saved.as_ref().map_or(0, |saved| saved.view().made);
        let age = seconds().saturating_sub(made);
        let count = state.now.late.values().map(|late| late.names.len() + 1).sum::<usize>();
        let dated = state.now.saved.as_ref().map_or(0, |saved| saved.view().dated);
        let dates = !state.lost.is_empty() && seconds().saturating_sub(dated) > DATES;
        let due = dates || count > MANY || !state.now.late.is_empty() && age > OLD;
        let now = state.now.clone();
        drop(state);
        if due {
            self.renew(Some(now), dates);
        }
    }

    fn open(&self) -> bool {
        let saved = Saved::open(&self.file).filter(|saved| {
            let view = saved.view();
            let top = view.folders.first().and_then(|name| view.name(*name));
            top.is_some_and(|top| Path::new(top) == self.top)
        });
        let Some(saved) = saved else { return false };
        let mut state = self.state.held();
        state.event = saved.view().event;
        state.now.saved = Some(Arc::new(saved));
        true
    }

    /// Read the folders that changed, and what is new in them.
    fn read(&self, now: &Now, changed: BTreeSet<PathBuf>) -> BTreeMap<PathBuf, Late> {
        let mut late = BTreeMap::clone(&now.late);
        let (Some(saved), Some(disk)) = (&now.saved, crawl::disk_of(&self.top)) else {
            return late;
        };
        let view = saved.view();
        // A folder comes before those in it, so a new one is known in time.
        for path in changed {
            let known = view.find(&path);
            if known.is_none() && !late.contains_key(&path) {
                continue;
            }
            let Some(inside) = crawl::read(&path, disk) else {
                late.remove(&path);
                continue;
            };
            let folders = known.map_or(0..0, |at| view.folders_of(at));
            let old = folders.map(|at| view.folders[at]);
            let old = old.chain(known.into_iter().flat_map(|at| view.files_of(at)).copied());
            let old = old.filter_map(|name| view.name(name)).collect::<HashSet<_>>();
            for name in inside.folders.iter().filter(|name| !old.contains(name.as_str())) {
                let path = path.join(name);
                if late.contains_key(&path) {
                    continue;
                }
                for (path, inside) in crawl::all_in(path, disk, &self.stop) {
                    let names = [inside.files, inside.folders].concat();
                    late.insert(path, Late { names });
                }
            }
            let names = inside.files.into_iter().chain(inside.folders);
            let names = names.filter(|name| !old.contains(name.as_str())).collect();
            late.insert(path, Late { names });
        }
        late
    }

    /// Make a new list, from the old one where there is one. With `dates`, also
    /// look for what macOS lost.
    fn renew(&self, now: Option<Now>, dates: bool) {
        let event = events::last();
        let saved = now.as_ref().and_then(|now| now.saved.as_ref());
        let view = saved.map(|saved| saved.view());
        let doubt = view.map(|view| {
            let find = |path: &PathBuf| view.find(path);
            let late = now.iter().flat_map(|now| now.late.keys());
            let state = self.state.held();
            // What macOS lost can be in a folder that is new itself.
            let lost = state
                .lost
                .iter()
                .filter(|_| dates)
                .map(|path| path.ancestors().find_map(|at| view.find(at)));
            Doubt { folders: late.filter_map(find).collect(), below: lost.flatten().collect() }
        });
        // It is not from the moment of the event: what changed since the last
        // look comes again with the next one.
        let event = if view.is_some() { self.state.held().event } else { event };
        let old = view.zip(doubt.as_ref());
        let old_dates = view.map(|view| view.dated).filter(|_| !dates);
        let list = crawl::grow(&self.top, old, event, seconds(), &self.stop);
        let list = list.map(|list| List { dated: old_dates.unwrap_or(list.made), ..list });
        let Some(list) = list.map(|list| tidy(list, view.map(|view| view.masks.len()))) else {
            return;
        };
        if list.save(&self.file).is_err() {
            // It works without a file, only the next start is slow.
            return;
        }
        drop(list);
        let Some(saved) = Saved::open(&self.file) else { return };
        let mut state = self.state.held();
        *state = State {
            event: saved.view().event,
            now: Now { saved: Some(Arc::new(saved)), late: Arc::default() },
            lost: if dates { BTreeSet::new() } else { std::mem::take(&mut state.lost) },
        };
    }

    /// As if macOS had lost all changes.
    #[cfg(test)]
    pub fn look_again(&self) {
        crawl::be_quiet();
        self.state.held().lost.insert(self.top.clone());
        let now = self.state.held().now.clone();
        self.renew(Some(now), true);
    }

    /// The files and folders with these words, and how well they fit.
    pub fn search(&self, ask: &Ask) -> Option<Vec<(PathBuf, u8)>> {
        let now = self.state.held().now.clone();
        let mut found = now.saved.as_ref()?.view().search(ask);
        let all = ((1_u16 << ask.words.len().min(8)) - 1) as u8;
        for (folder, late) in now.late.iter() {
            let mut above = None;
            for name in &late.names {
                let (held, fit) = ask.look(name);
                if fit == 0 {
                    continue;
                }
                let above = above.get_or_insert_with(|| {
                    let parts = folder.iter().filter_map(|part| part.to_str());
                    parts.fold(0, |all, part| all | ask.look(part).0)
                });
                if held | *above == all {
                    found.push((folder.join(name), fit));
                }
            }
        }
        Some(found)
    }
}

/// Without the names that nobody has any more, once they are many.
fn tidy(list: List, before: Option<usize>) -> List {
    let names = list.ends.len();
    if before.is_none() {
        return list;
    }
    let mut used = vec![false; names];
    list.folders.iter().chain(&list.files).for_each(|name| used[*name as usize] = true);
    if used.iter().filter(|used| !**used).count() * 5 < names {
        return list;
    }
    let mut new = List {
        event: list.event,
        made: list.made,
        dated: list.dated,
        changed: list.changed.clone(),
        above: list.above.clone(),
        first: list.first.clone(),
        ..List::default()
    };
    let view = list.view();
    let ids = used.iter().enumerate().map(|(id, used)| {
        let name = view.name(id as u32).filter(|_| *used);
        name.map_or(0, |name| new.name(name))
    });
    let ids = ids.collect::<Vec<_>>();
    let other = |names: &[u32]| names.iter().map(|name| ids[*name as usize]).collect();
    (new.folders, new.files) = (other(&list.folders), other(&list.files));
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, thread, time::Instant};

    struct Home {
        folder: tempfile::TempDir,
        keeper: Keeper,
    }

    impl Home {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            fs::create_dir_all(folder.path().join("home/docs")).unwrap();
            let keeper = keeper(folder.path());
            Self { folder, keeper }
        }

        fn write(&self, file: &str) {
            let path = self.folder.path().join("home").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }

        /// macOS writes down what changed a moment after it did.
        fn until(&self, word: &str, there: bool) {
            let start = Instant::now();
            while found(&self.keeper, word).is_empty() == there {
                assert!(start.elapsed() < Duration::from_secs(30), "{word}");
                thread::sleep(Duration::from_millis(50));
                self.keeper.refresh();
            }
        }
    }

    fn keeper(folder: &Path) -> Keeper {
        Keeper::new(folder.join("list"), &folder.join("home"))
    }

    fn found(keeper: &Keeper, text: &str) -> Vec<PathBuf> {
        let words = text.split(' ').map(str::to_string).collect::<Vec<_>>();
        let ask = Ask { words: &words, ends: &[], fit: &|_| 10 };
        let found = keeper.search(&ask).unwrap_or_default().into_iter();
        found.map(|(path, _)| path).filter(|path| path.exists()).collect()
    }

    // spec: docs/specs/files.md#7,8,10
    #[test]
    fn a_new_file_is_found_without_a_new_list() {
        let home = Home::new();
        home.write("docs/tide.md");
        assert!(!home.keeper.is_ready());
        home.keeper.refresh();
        assert_eq!(found(&home.keeper, "tide").len(), 1);
        let list = fs::read(home.folder.path().join("list")).unwrap();

        home.write("docs/moon.md");
        home.until("moon", true);
        home.write("new/deep/ferry.md");
        home.until("ferry", true);
        // In a folder that the saved list does not know.
        home.write("new/deep/anchor.md");
        home.until("anchor", true);
        assert_eq!(found(&home.keeper, "new anchor").len(), 1, "a word of a folder");
        fs::remove_file(home.folder.path().join("home/docs/tide.md")).unwrap();
        home.until("tide", false);
        assert_eq!(fs::read(home.folder.path().join("list")).unwrap(), list);

        // The next start goes on where this one ended.
        let next = keeper(home.folder.path());
        next.refresh();
        assert_eq!(found(&next, "anchor").len(), 1);
    }

    #[test]
    fn a_new_list_has_what_was_beside_the_old_one() {
        let home = Home::new();
        home.write("docs/tide.md");
        home.keeper.refresh();
        home.write("new/deep/ferry.md");
        home.until("ferry", true);
        let now = home.keeper.state.held().now.clone();
        home.keeper.renew(Some(now), false);
        assert!(home.keeper.state.held().now.late.is_empty());
        assert_eq!(found(&home.keeper, "ferry").len(), 1);
        assert_eq!(found(&home.keeper, "tide").len(), 1);
    }

    // spec: docs/specs/files.md#9
    #[test]
    fn what_macos_lost_is_found_by_the_dates_of_folders() {
        let home = Home::new();
        home.write("docs/tide.md");
        home.keeper.refresh();
        home.write("docs/moon.md");
        home.keeper.state.held().event = events::last();
        home.keeper.look_again();
        assert_eq!(found(&home.keeper, "moon").len(), 1);
    }

    // spec: docs/specs/files.md#9
    #[test]
    fn many_new_files_do_not_bring_a_look_at_every_date() {
        let home = Home::new();
        home.write("docs/tide.md");
        home.keeper.refresh();
        let dated = |keeper: &Keeper| {
            keeper.state.held().now.saved.as_ref().map(|saved| saved.view().dated)
        };
        let first = dated(&home.keeper);
        // macOS lost this one, and told that it lost something.
        home.write("docs/moon.md");
        home.keeper.state.held().event = events::last();
        home.keeper.state.held().lost.insert(home.keeper.top.clone());
        let now = home.keeper.state.held().now.clone();
        home.keeper.renew(Some(now), false);
        assert!(found(&home.keeper, "moon").is_empty());
        assert_eq!(home.keeper.state.held().lost.len(), 1, "it still has to look");
        assert_eq!(dated(&home.keeper), first);
        home.keeper.look_again();
        assert_eq!(found(&home.keeper, "moon").len(), 1);
        assert!(home.keeper.state.held().lost.is_empty());
    }

    #[test]
    fn names_that_nobody_has_go_away() {
        let mut list = List::default();
        let names = ["/h", "old", "older", "tide"].map(|name| list.name(name));
        list.folder(names[0], None, 1);
        list.files.push(names[3]);
        let list = tidy(list, Some(4));
        let view = list.view();
        assert_eq!((view.masks.len(), view.name(view.files[0])), (2, Some("tide")));
    }
}
