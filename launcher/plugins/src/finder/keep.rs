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
    sync::{Arc, Mutex},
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

#[derive(Clone, Default)]
struct Now {
    saved: Option<Arc<Saved>>,
    /// The folders that changed since, each with the names that the saved list
    /// does not have.
    late: Arc<BTreeMap<PathBuf, Vec<String>>>,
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
        let count = state.now.late.values().map(|late| late.len() + 1).sum::<usize>();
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
    fn read(&self, now: &Now, changed: BTreeSet<PathBuf>) -> BTreeMap<PathBuf, Vec<String>> {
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
                for (path, inside) in crawl::all_in(path, disk) {
                    let names = [inside.files, inside.folders].concat();
                    late.insert(path, names);
                }
            }
            let names = inside.files.into_iter().chain(inside.folders);
            let names = names.filter(|name| !old.contains(name.as_str())).collect();
            late.insert(path, names);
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
        let list = crawl::grow(&self.top, old, event, seconds());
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
        let all = ask.all();
        for (folder, late) in now.late.iter() {
            let mut above = None;
            for name in late {
                let (held, fit) = ask.look(name, |_| true);
                if fit == 0 {
                    continue;
                }
                let above = above.get_or_insert_with(|| {
                    let parts = folder.iter().filter_map(|part| part.to_str());
                    parts.fold(0, |all, part| all | ask.look(part, |_| true).0)
                });
                let path = folder.join(name);
                if held | *above == all && !(ask.dull)(&path) {
                    found.push((path, fit));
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
    use crate::dice::cases;
    use std::{fs, thread, time::Instant};

    fn plain(folder: &Path, all: &mut BTreeSet<PathBuf>) {
        for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
            let (path, name) = (entry.path(), entry.file_name().into_string().unwrap());
            if !name.starts_with('.') {
                if path.is_dir() && !["target", "x.app"].contains(&name.as_str()) {
                    plain(&path, all);
                }
                all.insert(path);
            }
        }
    }

    /// A home with files that come and go, beside a plain look at the disk.
    // spec: docs/specs/files.md#1,7,8,9,10
    #[test]
    fn the_list_is_what_is_on_the_disk() {
        const FOLDERS: &[&str] = &["x", "x/docs-x", "new-x/deep-x", "x/target", ".x", "x.app"];
        cases(4, |dice| {
            let all = tempfile::tempdir().unwrap();
            let (top, list) = (paths::real(all.path()).join("home"), all.path().join("list"));
            fs::create_dir(&top).unwrap();
            let is_right = |keeper: &Keeper| {
                let words = ["".to_string()];
                let (fit, dull) = (|_: &str, _: &str, _| 10, |_: &Path| false);
                let found = keeper.search(&Ask { words: &words, ends: &[], fit, dull, most: 999 });
                let found = found.unwrap().into_iter().map(|(path, _)| path);
                let found = found.filter(|path| *path != top && path.exists());
                let mut wanted = BTreeSet::new();
                plain(&top, &mut wanted);
                found.collect::<BTreeSet<_>>() == wanted
            };
            let mut keeper = Keeper::new(list.clone(), &top);
            assert!(!keeper.is_ready());
            keeper.refresh();
            for step in 0..12 {
                let file = top.join(dice.pick(FOLDERS)).join(format!("x{}", dice.roll(4)));
                if fs::remove_file(&file).is_err() {
                    fs::create_dir_all(file.parent().unwrap()).unwrap();
                    fs::write(&file, "").unwrap();
                }
                match dice.roll(4) {
                    // The next start goes on where this one ended.
                    0 => keeper = Keeper::new(list.clone(), &top),
                    // macOS lost what happened, and told that it did.
                    1 if keeper.is_ready() => {
                        let now = |keeper: &Keeper| keeper.state.held().now.clone();
                        let dated = |keeper: &Keeper| now(keeper).saved.unwrap().view().dated;
                        let before = dated(&keeper);
                        keeper.state.held().event = events::last();
                        keeper.state.held().lost.insert(top.clone());
                        keeper.renew(Some(now(&keeper)), false);
                        // A new list for another reason, and it still has to look.
                        assert_eq!((dated(&keeper), keeper.state.held().lost.len()), (before, 1));
                        keeper.look_again();
                        assert!(is_right(&keeper), "{step}");
                        assert!(
                            now(&keeper).late.is_empty() && keeper.state.held().lost.is_empty()
                        );
                    }
                    _ => {}
                }
                let (start, before) = (Instant::now(), fs::read(&list).unwrap());
                keeper.refresh();
                // macOS writes down what changed a moment after it did.
                while !is_right(&keeper) {
                    assert!(start.elapsed() < Duration::from_secs(30), "{step}");
                    thread::sleep(Duration::from_millis(50));
                    keeper.refresh();
                }
                assert!(fs::read(&list).unwrap() == before, "news need no new list");
            }
        });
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
