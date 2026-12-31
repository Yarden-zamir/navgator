//! Tells the host when something changed on the disk.
//!
//! Agents and builds write all the time. Only what can change an item counts:
//! the files of git, and folders that come and go.

// spec: docs/specs/freshness.md

pub(crate) mod events;
mod home;
mod status;

use crate::{files::paths, folders, git::dirty};
use events::{Event, Stream};
pub use home::follow_config;
use navgator_core::{
    catalog::Catalog,
    host::{Change, Host},
    item::{flag, kind, ItemId},
};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, RecvTimeoutError, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

/// Seconds in which the system collects changes.
const LATENCY: f64 = 0.3;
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

enum News {
    Changed(Vec<Event>),
    /// Another config or another list can have other folders.
    Config,
    /// The user looks at the list now.
    Awake,
    End,
}

/// Ends the thread when the host goes and takes its listeners with it.
struct Bell(Sender<News>);

impl Bell {
    fn ring(&self, news: News) {
        // Without the thread nobody watches, and nobody needs the news.
        let _ = self.0.send(news);
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        self.ring(News::End);
    }
}

pub fn follow(host: &Arc<Host>) {
    let (send, news) = mpsc::channel();
    let bell = Bell(send.clone());
    host.on_change(move |change| match change {
        Change::Config | Change::Catalog => bell.ring(News::Config),
        Change::Awake => bell.ring(News::Awake),
        _ => {}
    });
    status::follow(host);
    let mut roots = Roots::of(host);
    if dirty::flags().event().is_none() {
        // The stream comes a little later, and the next start wants to know
        // where this one began, also when nothing happens until then.
        dirty::flags().heard(events::last());
    }
    let host = Arc::downgrade(host);
    let work = move || {
        let start = Instant::now();
        // Also what someone edited since the app ran last.
        let mut stream = watch(&roots.there, dirty::flags().event(), &send);
        if start.elapsed() > ASKED {
            // The user answered a question of macOS. What was hidden before
            // can be there now, and nobody watched meanwhile.
            if let Some(host) = host.upgrade() {
                host.refresh(&[]);
            }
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
            let Some(host) = host.upgrade() else { return };
            // Watch other folders, or the same ones that are new on the disk.
            let mut again = false;
            match next {
                Ok(News::Changed(events)) => {
                    let catalog = host.catalog();
                    for event in &events {
                        again |= roots.hear(event, &catalog, &mut waiting);
                    }
                    // Only now: the next start asks for what came after it.
                    if let Some(id) = events.iter().map(|event| event.id).max() {
                        dirty::flags().heard(id);
                    }
                    if !waiting.is_empty() && due.is_none() {
                        let soon = Instant::now() + SETTLE;
                        let gap = if host.is_awake() { GAP } else { REST };
                        due = Some(last.map_or(soon, |last| soon.max(last + gap)));
                    }
                }
                Ok(News::Awake) => due = due.map(|due| due.min(Instant::now())),
                Ok(News::Config) => again = Roots::of(&host) != roots,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(News::End) | Err(RecvTimeoutError::Disconnected) => {
                    drop(stream);
                    return;
                }
            }
            if due.is_some_and(|due| due <= Instant::now()) {
                let paths = std::mem::take(&mut waiting).into_iter();
                let paths = paths.map(|path: PathBuf| path.to_string_lossy().into_owned());
                host.refresh(&paths.collect::<Vec<_>>());
                (last, due) = (Some(Instant::now()), None);
            }
            let mut back = false;
            if missing && (again || look <= Instant::now()) {
                look = Instant::now() + LATER;
                back = roots.missing.iter().any(|path| path.exists());
            }
            if again || back {
                roots = Roots::of(&host);
                stream = watch(&roots.there, dirty::flags().event(), &send);
            }
            if back {
                // Only a look at everything takes back that it was not there.
                host.refresh(&[]);
            }
        }
    };
    start("navgator-watch", work);
}

fn start(name: &str, work: impl FnOnce() + Send + 'static) {
    let thread = thread::Builder::new().name(name.to_string()).spawn(work);
    thread.expect("the system starts a thread");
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
    fn of(host: &Host) -> Self {
        let config = host.config();
        let sources = config.sources.iter();
        let sources = sources.filter(|source| source.plugin == folders::ID && !source.off);
        let mut roots = Self::default();
        for source in sources {
            let path = source.options.get("path").and_then(|path| paths::full(path.as_str()?));
            match path.map(|path| paths::real(&path)) {
                Some(path) if path.is_dir() => roots.there.push(path),
                Some(path) if !path.exists() => roots.missing.push(path),
                _ => {}
            }
        }
        let catalog = host.catalog();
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
    fn hear(&self, event: &Event, catalog: &Catalog, waiting: &mut BTreeSet<PathBuf>) -> bool {
        let (flags, path) = (dirty::flags(), &event.path);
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

/// `since` is an event of the past: what came after it counts too.
fn watch(folders: &[PathBuf], since: Option<u64>, send: &Sender<News>) -> Option<Stream> {
    let send = send.clone();
    Stream::new(folders, LATENCY, since, move |events| {
        // The thread is gone only when nobody needs the news.
        let _ = send.send(News::Changed(events));
    })
}

/// The nearest thing in the list that has `path`: its folder and its kind.
fn near<'a>(path: &'a Path, catalog: &'a Catalog) -> Option<(&'a Path, &'a str)> {
    path.ancestors().find_map(|path| {
        let entry = catalog.get(&ItemId::path(&path.to_string_lossy()))?;
        Some((path, entry.item.kind.as_str()))
    })
}

fn is_checkout(kind: &str) -> bool {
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
        && near(path, catalog).is_some_and(|(place, kind)| is_checkout(kind) && place != path)
}

/// The checkout that has other files now. What git or a build writes for
/// itself is no edit; what git does shows in the time of its files.
fn edited(path: &Path, catalog: &Catalog) -> Option<String> {
    const NOISE: [&str; 5] = ["node_modules", "target", "__pycache__", "venv", ".venv"];
    if path.iter().any(|part| is_git(part) || NOISE.iter().any(|name| part == *name)) {
        return None;
    }
    let (place, kind) = near(path, catalog)?;
    is_checkout(kind).then(|| place.to_string_lossy().into_owned())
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
        Some((place, kind)) if is_checkout(kind) && place != folder => None,
        _ => Some(folder.join(parts[at])),
    }
}

#[cfg(test)]
mod tests;
