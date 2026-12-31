//! Reads folders for the list of names.
//!
//! To open a folder costs more than all that is in it, above all where a
//! security program looks at each one. So a list that is there already gives
//! everything about the folders that did not change.

use super::index::{List, View};
use std::{
    collections::{HashMap, HashSet},
    ffi::{CStr, CString},
    fs,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Mutex, PoisonError,
    },
    thread,
};

/// Folders of tools. What is in them, nobody looks for by its name.
const DULL: &[&str] =
    &["Library", "node_modules", "target", "DerivedData", "__pycache__", "Pods", "vendor"];
/// Folders that people take for one file.
const WHOLE: &[&str] = &[".app", ".photoslibrary", ".musiclibrary", ".tvlibrary"];
/// More of them do not make it faster, only the Mac slower.
const WORKERS: usize = 3;

/// Whether nobody looks for something inside a folder with this name.
pub fn is_dull(name: &str) -> bool {
    DULL.contains(&name) || WHOLE.iter().any(|end| name.ends_with(end))
}

/// What is in one folder.
#[derive(Debug, Default, PartialEq)]
pub struct Inside {
    pub changed: i64,
    pub files: Vec<String>,
    /// Those that are worth a look. The others are in `files`.
    pub folders: Vec<String>,
}

extern "C" {
    fn setiopolicy_np(what: i32, scope: i32, policy: i32) -> i32;
    fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
}

/// The rest of this thread goes after what the user does, and never downloads
/// a file that is only in a cloud.
pub fn be_quiet() {
    const ONLINE_FILES: i32 = 3;
    const THREAD: i32 = 1;
    const OFF: i32 = 1;
    const UTILITY: u32 = 0x11;
    // SAFETY: plain calls about our own thread. Without them it only works
    // with less care.
    unsafe {
        setiopolicy_np(ONLINE_FILES, THREAD, OFF);
        pthread_set_qos_class_self_np(UTILITY, 0);
    }
}

fn nanos(about: &libc::stat) -> i64 {
    about.st_mtime.wrapping_mul(1_000_000_000).wrapping_add(about.st_mtime_nsec)
}

/// Read a folder on this disk. `None` when there is none, or we may not.
pub fn read(path: &Path, disk: u64) -> Option<Inside> {
    let place = CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: `folder` is open until `closedir`, and each entry is read before
    // the next one comes.
    unsafe {
        let folder = libc::opendir(place.as_ptr());
        if folder.is_null() {
            let why = std::io::Error::last_os_error();
            // It is there, and one day the user may let us in.
            let closed = why.kind() == std::io::ErrorKind::PermissionDenied;
            return closed.then(Inside::default);
        }
        let mut about = std::mem::zeroed::<libc::stat>();
        let known = libc::fstat(libc::dirfd(folder), &mut about) == 0;
        // Before the names: one that comes meanwhile makes it look old.
        let mut inside = Inside { changed: nanos(&about), ..Inside::default() };
        if known && about.st_dev as u64 == disk {
            loop {
                let entry = libc::readdir(folder);
                if entry.is_null() {
                    break;
                }
                let name = CStr::from_ptr((&raw const (*entry).d_name).cast()).to_str();
                // Hidden ones are no answer, and neither is a broken name.
                let Some(name) = name.ok().filter(|name| !name.starts_with('.')) else {
                    continue;
                };
                match (*entry).d_type {
                    libc::DT_DIR if !is_dull(name) => inside.folders.push(name.to_string()),
                    _ => inside.files.push(name.to_string()),
                }
            }
        }
        libc::closedir(folder);
        (known && about.st_dev as u64 == disk).then_some(inside)
    }
}

pub fn disk_of(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|about| about.dev())
}

/// Where the old list may be wrong.
#[derive(Default)]
pub struct Doubt {
    /// These folders changed.
    pub folders: HashSet<usize>,
    /// Here and in all below, only the date of a folder says whether it did.
    pub below: HashSet<usize>,
}

struct Place {
    above: Option<u32>,
    name: Name,
    old: Option<usize>,
    /// Compare its date.
    ask: bool,
}

enum Name {
    Known(u32),
    New(String),
}

enum Found {
    Same,
    Gone,
    Other(Inside),
}

/// Make a list from what is on the disk and an old one. `None` when `stop`
/// says so, or when there is no such folder.
pub fn grow(
    top: &Path,
    old: Option<(View<'_>, &Doubt)>,
    event: u64,
    made: u64,
    stop: &AtomicBool,
) -> Option<List> {
    let disk = disk_of(top)?;
    let mut list = List { event, made, ..List::default() };
    let mut new = HashMap::<String, u32>::new();
    let nobody = Doubt::default();
    let (old, doubt) = old.map_or((None, &nobody), |(view, doubt)| (Some(view), doubt));
    if let Some(old) = old {
        list.masks.extend(old.masks);
        list.ends.extend(old.ends);
        list.text.extend(old.text);
        list.files.reserve(old.files.len());
    }
    let first = match old {
        Some(old) => Name::Known(*old.folders.first()?),
        None => Name::New(top.to_str()?.to_string()),
    };
    let mut level = vec![Place { above: None, name: first, old: old.map(|_| 0), ask: false }];
    while !level.is_empty() {
        let found = look(top, &level, &list, old, doubt, disk, stop);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let mut next = Vec::new();
        for (place, found) in level.into_iter().zip(found) {
            let was = place.old.zip(old);
            let changed = match &found {
                Found::Gone => continue,
                Found::Other(inside) => inside.changed,
                Found::Same => was.map_or(0, |(at, old)| old.changed[at]),
            };
            let name = match place.name {
                Name::Known(name) => name,
                Name::New(name) => id_of(&mut list, &mut new, name),
            };
            let id = list.folder(name, place.above, changed);
            let ask = place.ask || place.old.is_some_and(|at| doubt.below.contains(&at));
            let below = |name, old| Place { above: Some(id), name, old, ask };
            match (found, was) {
                (Found::Other(inside), was) => {
                    // Most names in a folder that changed were there before.
                    let files = was.map_or(&[][..], |(at, old)| old.files_of(at)).iter();
                    let named = |id: &u32| Some((was?.1.name(*id)?, *id));
                    let files = files.filter_map(named).collect::<HashMap<_, _>>();
                    let folders = was.map_or(0..0, |(at, old)| old.folders_of(at));
                    let named = |at: usize| Some((was?.1.name(was?.1.folders[at])?, at));
                    let folders = folders.filter_map(named).collect::<HashMap<_, _>>();
                    for name in inside.files {
                        let known = files.get(name.as_str()).copied();
                        let id = known.unwrap_or_else(|| id_of(&mut list, &mut new, name));
                        list.files.push(id);
                    }
                    next.extend(inside.folders.into_iter().map(|name| {
                        let old = folders.get(name.as_str()).copied();
                        below(Name::New(name), old)
                    }));
                }
                (_, Some((at, old))) => {
                    list.files.extend(old.files_of(at));
                    let folders = old.folders_of(at);
                    next.extend(folders.map(|at| below(Name::Known(old.folders[at]), Some(at))));
                }
                _ => {}
            }
        }
        level = next;
    }
    (!list.folders.is_empty()).then_some(list)
}

fn id_of(list: &mut List, new: &mut HashMap<String, u32>, name: String) -> u32 {
    if let Some(id) = new.get(&name) {
        return *id;
    }
    let id = list.name(&name);
    new.insert(name, id);
    id
}

/// Read those of one level that need it.
fn look(
    top: &Path,
    level: &[Place],
    list: &List,
    old: Option<View<'_>>,
    doubt: &Doubt,
    disk: u64,
    stop: &AtomicBool,
) -> Vec<Found> {
    let mut found = level.iter().map(|_| Found::Same).collect::<Vec<_>>();
    let need = |place: &Place| match place.old {
        None => true,
        Some(at) => {
            let closed = old.is_some_and(|old| old.changed[at] == 0);
            place.ask || closed || doubt.folders.contains(&at) || doubt.below.contains(&at)
        }
    };
    let work = (0..level.len()).filter(|at| need(&level[*at])).collect::<Vec<_>>();
    if work.is_empty() {
        return found;
    }
    let view = list.view();
    let one = |place: &Place| {
        let path = match place.above {
            None => top.to_path_buf(),
            Some(above) => {
                let mut path = view.path(above as usize).unwrap_or_default();
                path.push(match &place.name {
                    Name::New(name) => name,
                    Name::Known(name) => view.name(*name).unwrap_or_default(),
                });
                path
            }
        };
        let sure = place.old.is_none_or(|at| doubt.folders.contains(&at));
        if let Some((at, old)) = place.old.zip(old).filter(|_| !sure) {
            // A question for the date costs much less than to open it.
            if date(&path) == Some(old.changed[at]) {
                return Found::Same;
            }
        }
        read(&path, disk).map_or(Found::Gone, Found::Other)
    };
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(work.len()));
    let run = || {
        let mut mine = Vec::new();
        while let Some(at) = work.get(next.fetch_add(1, Ordering::Relaxed)) {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            mine.push((*at, one(&level[*at])));
        }
        done.lock().unwrap_or_else(PoisonError::into_inner).append(&mut mine);
    };
    match work.len() {
        ..64 => run(),
        _ => thread::scope(|scope| {
            for _ in 0..WORKERS {
                scope.spawn(|| {
                    be_quiet();
                    run();
                });
            }
        }),
    }
    for (at, what) in done.into_inner().unwrap_or_else(PoisonError::into_inner) {
        found[at] = what;
    }
    found
}

fn date(path: &Path) -> Option<i64> {
    let about = fs::symlink_metadata(path).ok().filter(fs::Metadata::is_dir)?;
    Some(about.mtime().wrapping_mul(1_000_000_000).wrapping_add(about.mtime_nsec()))
}

/// Everything in a folder that is not in the list yet, folder by folder.
pub fn all_in(path: PathBuf, disk: u64, stop: &AtomicBool) -> Vec<(PathBuf, Inside)> {
    let (mut all, mut open) = (Vec::new(), vec![path]);
    while let Some(path) = open.pop() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if let Some(inside) = read(&path, disk) {
            open.extend(inside.folders.iter().map(|name| path.join(name)));
            all.push((path, inside));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn paths(view: View<'_>, top: &Path) -> Vec<String> {
        let mut all = Vec::new();
        for folder in 0..view.folders.len() {
            let path = view.path(folder).unwrap();
            all.push(path.clone());
            all.extend(view.files_of(folder).iter().map(|id| path.join(view.name(*id).unwrap())));
        }
        let short = |path: PathBuf| path.strip_prefix(top).unwrap().display().to_string();
        let mut all = all.into_iter().map(short).collect::<Vec<_>>();
        all.sort();
        all
    }

    fn write(top: &Path, file: &str) {
        let path = top.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    fn fresh(top: &Path) -> List {
        grow(top, None, 0, 0, &AtomicBool::new(false)).unwrap()
    }

    // spec: docs/specs/files.md#1
    #[test]
    fn tools_and_hidden_files_are_not_in_the_list() {
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path();
        for file in ["a/tide.md", "a/node_modules/x.js", ".git/y", "Moon.app/z", ".hidden"] {
            write(top, file);
        }
        let list = fresh(top);
        // One can look for the folder itself.
        assert_eq!(paths(list.view(), top), ["", "Moon.app", "a", "a/node_modules", "a/tide.md"]);
    }

    // spec: docs/specs/files.md#7
    #[test]
    fn an_old_list_and_what_changed_make_the_same_as_a_new_look() {
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path();
        for file in ["a/one", "a/b/two", "c/three", "d/e/four", "d/five"] {
            write(top, file);
        }
        let old = fresh(top);
        write(top, "a/b/new");
        write(top, "f/g/six");
        fs::remove_file(top.join("a/one")).unwrap();
        fs::remove_dir_all(top.join("d/e")).unwrap();
        let view = old.view();
        let id = |path: &str| view.find(&top.join(path)).unwrap();
        let told = Doubt {
            folders: ["", "a", "a/b", "d"].map(id).into_iter().collect(),
            below: HashSet::new(),
        };
        let lost = Doubt { folders: HashSet::new(), below: HashSet::from([0]) };
        let now = paths(fresh(top).view(), top);
        assert!(now.contains(&"f/g/six".to_string()) && !now.contains(&"a/one".to_string()));
        for doubt in [told, lost] {
            let list = grow(top, Some((view, &doubt)), 0, 0, &AtomicBool::new(false)).unwrap();
            assert_eq!(paths(list.view(), top), now);
        }
        // Without a doubt, nothing on the disk counts.
        let same = grow(top, Some((view, &Doubt::default())), 0, 0, &AtomicBool::new(false));
        assert_eq!(paths(same.unwrap().view(), top), paths(view, top));
    }

    #[test]
    fn it_can_be_stopped() {
        let folder = tempfile::tempdir().unwrap();
        assert!(grow(folder.path(), None, 0, 0, &AtomicBool::new(true)).is_none());
    }
}
