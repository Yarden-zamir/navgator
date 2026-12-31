//! Hears when something changed on the disk.
//!
//! Agents and builds write all the time. Only what can change an item counts:
//! the files of git, and folders that come and go.

// spec: docs/specs/freshness.md

mod status;

use crate::{git::dirty::Flags, paths};
use navgator_core::{catalog::Catalog, item::ItemId, plugin::Base};
use navgator_mac::watch::{last, start, stream, Event, Stream};
use navgator_product::{flag, kind};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::{
        mpsc::{Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

/// A git command writes many files; look when it is done.
const SETTLE: Duration = Duration::from_millis(200);
/// Between two looks, however busy the disk is.
const GAP: Duration = Duration::from_secs(2);

/// The same while nobody looks at the list.
const REST: Duration = Duration::from_secs(120);

/// To watch a folder takes no time, unless macOS asks the user first.
const ASKED: Duration = Duration::from_secs(1);
/// Between two looks for a folder that is not there. A question for one name
/// costs nothing, and a whole home folder would have a lot to tell.
const LATER: Duration = Duration::from_secs(5);

pub enum News {
    Changed(Vec<Event>),
    /// Another config or another list can have other folders.
    Config,
    /// The user looks at the list now.
    Awake,
    End,
}

/// Wakes the threads, and ends them when the plugin goes with its host.
pub struct Bell {
    send: Sender<News>,
    flags: Arc<Flags>,
}

impl Bell {
    pub fn new(send: Sender<News>, flags: Arc<Flags>) -> Self {
        Self { send, flags }
    }

    pub fn shown(&self) {
        self.ring(News::Awake);
    }

    pub fn listed(&self) {
        self.ring(News::Config);
        // Each change of the list can bring a checkout with other files.
        self.flags.ring();
    }

    fn ring(&self, news: News) {
        // Without the thread nobody watches, and nobody needs the news.
        let _ = self.send.send(news);
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        self.ring(News::End);
        self.flags.ring();
    }
}

pub fn follow(base: Base, flags: Arc<Flags>, send: Sender<News>, news: Receiver<News>) {
    status::follow(&base, &flags);
    if flags.event().is_none() {
        // The stream comes a little later, and the next start wants to know
        // where this one began, also when nothing happens until then.
        flags.heard(last());
    }
    let work = move || {
        let start = Instant::now();
        let mut roots = Roots::of(&base);
        // Also what someone edited since the app ran last.
        let mut stream = watch(&roots.there, flags.event(), &send);
        if start.elapsed() > ASKED {
            // The user answered a question of macOS. What was hidden before
            // can be there now, and nobody watched meanwhile.
            base.refresh();
        }
        let mut waiting = BTreeSet::new();
        let mut due: Option<Instant> = None;
        let mut last: Option<Instant> = None;
        let mut look = Instant::now() + LATER;
        loop {
            let missing = !roots.missing.is_empty();
            let until = due.into_iter().chain(missing.then_some(look)).min();
            let next = match until {
                Some(until) => news.recv_timeout(until.saturating_duration_since(Instant::now())),
                None => news.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            // Watch other folders, or the same ones that are new on the disk.
            let mut again = false;
            match next {
                Ok(News::Changed(events)) => {
                    let catalog = base.catalog();
                    for event in &events {
                        again |= roots.hear(event, &catalog, &flags, &mut waiting);
                    }
                    // Only now: the next start asks for what came after it.
                    if let Some(id) = events.iter().map(|event| event.id).max() {
                        flags.heard(id);
                    }
                    if !waiting.is_empty() && due.is_none() {
                        let soon = Instant::now() + SETTLE;
                        let gap = if base.awake() { GAP } else { REST };
                        due = Some(last.map_or(soon, |last| soon.max(last + gap)));
                    }
                }
                Ok(News::Awake) => due = due.map(|due| due.min(Instant::now())),
                Ok(News::Config) => again = Roots::of(&base) != roots,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(News::End) | Err(RecvTimeoutError::Disconnected) => {
                    drop(stream);
                    return;
                }
            }
            if due.is_some_and(|due| due <= Instant::now()) {
                let paths = std::mem::take(&mut waiting).into_iter();
                let paths = paths.map(|path: PathBuf| path.to_string_lossy().into_owned());
                base.changed(&paths.collect::<Vec<_>>());
                (last, due) = (Some(Instant::now()), None);
            }
            let mut back = false;
            if missing && (again || look <= Instant::now()) {
                look = Instant::now() + LATER;
                back = roots.missing.iter().any(|path| path.exists());
            }
            if again || back {
                roots = Roots::of(&base);
                stream = watch(&roots.there, flags.event(), &send);
            }
            if back {
                // Only a look at everything takes back that it was not there.
                base.refresh();
            }
        }
    };
    start("watch", work);
}

/// The folders of the sources, without links, and the worktrees that are
/// somewhere else.
#[derive(Debug, Default, PartialEq)]
struct Roots {
    there: Vec<PathBuf>,
    /// On a disk that is not here, or nobody made them yet.
    missing: Vec<PathBuf>,
}

impl Roots {
    fn of(base: &Base) -> Self {
        let mut roots = Self::default();
        for source in base.sources() {
            let path = source.options.get("path").and_then(|path| paths::full(path.as_str()?));
            match path.map(|path| paths::real(&path)) {
                Some(path) if path.is_dir() => roots.there.push(path),
                Some(path) if !path.exists() => roots.missing.push(path),
                _ => {}
            }
        }
        let catalog = base.catalog();
        let items = catalog.entries.iter().map(|entry| &entry.item);
        let trees = items.filter(|item| item.kind == kind::WORKTREE && item.is(flag::LOCAL));
        let trees = trees.filter_map(|item| item.path.as_ref()).map(PathBuf::from);
        let is_in_source = |path: &PathBuf| {
            roots.there.iter().chain(&roots.missing).any(|source| path.starts_with(source))
        };
        // The list has another order after each use.
        let trees = trees.filter(|path| !is_in_source(path) && path.is_dir());
        let trees = trees.collect::<BTreeSet<_>>();
        roots.there.extend(trees);
        roots
    }

    /// Remember an edit, and put what the host should look at into `waiting`.
    /// The result says whether the watched folders themselves are in question.
    fn hear(
        &self,
        event: &Event,
        catalog: &Catalog,
        flags: &Flags,
        waiting: &mut BTreeSet<PathBuf>,
    ) -> bool {
        let path = &event.path;
        if event.lost && !is_inside(path, catalog) {
            flags.edited_below(path);
            // Look at the whole source again.
            let mut sources = self.there.iter();
            let source = sources.find(|one| path.starts_with(one) || one.starts_with(path));
            waiting.extend(source.cloned());
            return source.is_some_and(|one| one.starts_with(path));
        }
        if let Some(checkout) = edited(path, catalog) {
            flags.edited(&checkout);
        }
        waiting.extend(relevant(path, catalog));
        false
    }
}

fn watch(folders: &[PathBuf], since: Option<u64>, send: &Sender<News>) -> Option<Stream> {
    let send = send.clone();
    // The thread is gone only when nobody needs the news.
    stream(folders, since, move |events| drop(send.send(News::Changed(events))))
}

/// The nearest thing in the list that has `path`: its folder and its kind.
fn near<'a>(path: &'a Path, catalog: &'a Catalog) -> Option<(&'a Path, &'a str)> {
    path.ancestors().find_map(|path| {
        let entry = catalog.get(&ItemId::path(&path.to_string_lossy()))?;
        Some((path, entry.item.kind.as_str()))
    })
}

fn has_files(kind: &str) -> bool {
    kind == kind::REPO || kind == kind::WORKTREE
}

fn is_git(part: &OsStr) -> bool {
    part == ".git" || part == ".bare"
}

/// Below the folder of a checkout. When the system loses count there, as in
/// the first `npm install`, nothing outside of it is in question. It names the
/// folder that has everything it lost.
fn is_inside(path: &Path, catalog: &Catalog) -> bool {
    // The git folder of a repo knows about worktrees elsewhere.
    !path.iter().any(is_git)
        && near(path, catalog).is_some_and(|(place, kind)| has_files(kind) && place != path)
}

/// The checkout that has other files now. What git or a build writes for
/// itself is no edit; what git does shows in the time of its files.
fn edited(path: &Path, catalog: &Catalog) -> Option<String> {
    const NOISE: [&str; 5] = ["node_modules", "target", "__pycache__", "venv", ".venv"];
    if path.iter().any(|part| is_git(part) || NOISE.iter().any(|name| part == *name)) {
        return None;
    }
    let (place, kind) = near(path, catalog)?;
    has_files(kind).then(|| place.to_string_lossy().into_owned())
}

/// The path that the folders plugin should look at, when a change there can
/// change an item.
fn relevant(path: &Path, catalog: &Catalog) -> Option<PathBuf> {
    let parts = path.iter().collect::<Vec<_>>();
    let Some(at) = parts.iter().position(|part| is_git(part)) else {
        return match near(path, catalog) {
            Some((place, kind)) if kind != kind::GROUP => {
                let inside = path.strip_prefix(place).ok()?;
                // A bare repo without a `.git` keeps its worktrees here.
                let trees = kind == kind::REPO && inside.starts_with("worktrees");
                (trees || inside.as_os_str().is_empty()).then(|| path.to_path_buf())
            }
            // Something new in a group or in the source itself.
            _ => Some(path.to_path_buf()),
        };
    };
    let inside = parts[at + 1..].iter().map(|part| part.to_str().unwrap_or_default());
    // Commits, fetched branches and submodules change no item.
    if matches!(
        inside.collect::<Vec<_>>()[..],
        ["objects" | "refs" | "lfs" | "modules" | "hooks" | "info" | "rr-cache", ..]
            | ["logs", _, ..]
    ) {
        return None;
    }
    let folder = parts[..at].iter().collect::<PathBuf>();
    match near(&folder, catalog) {
        // A repo that a test or a build made inside a project.
        Some((place, kind)) if has_files(kind) && place != folder => None,
        _ => Some(folder.join(parts[at])),
    }
}

#[cfg(test)]
mod tests;
