//! Tells the host when something changed on the disk.
//!
//! Agents and builds write all the time. Only what can change an item counts:
//! the files of git, and folders that come and go.

mod events;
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
    path::{Component, Path, PathBuf},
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

/// To watch a folder takes no time, unless macOS asks the user first.
const ASKED: Duration = Duration::from_secs(1);
/// Between two looks for a folder that is not there. A question for one name
/// costs nothing, and a whole home folder would have a lot to tell.
const LATER: Duration = Duration::from_secs(5);

enum News {
    Changed(Vec<Event>),
    /// Another config or another list can have other folders.
    Config,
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
    host.on_change(move |change| {
        if matches!(change, Change::Config | Change::Catalog) {
            bell.ring(News::Config);
        }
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
        let mut stream = watch(&roots.there, &send);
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
                        if event.lost && !is_inside(&event.path, &catalog) {
                            dirty::flags().edited_below(&event.path);
                            // Look at the whole source again.
                            let source = roots.there.iter().find(|one| {
                                event.path.starts_with(one) || one.starts_with(&event.path)
                            });
                            again |= source.is_some_and(|one| one.starts_with(&event.path));
                            waiting.extend(source.cloned());
                            continue;
                        }
                        if let Some(checkout) = edited(&event.path, &catalog) {
                            dirty::flags().edited(&checkout);
                        }
                        waiting.extend(relevant(&event.path, &catalog));
                    }
                    if let Some(id) = events.iter().map(|event| event.id).max() {
                        dirty::flags().heard(id);
                    }
                    if !waiting.is_empty() && due.is_none() {
                        let soon = Instant::now() + SETTLE;
                        due = Some(last.map_or(soon, |last| soon.max(last + GAP)));
                    }
                }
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
                stream = watch(&roots.there, &send);
            }
            if back {
                // Only a look at everything takes back that it was not there.
                host.refresh(&[]);
            }
        }
    };
    thread::Builder::new()
        .name("navgator-watch".to_string())
        .spawn(work)
        .expect("the system starts a thread");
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
        let paths = sources
            .filter_map(|source| paths::full(source.options.get("path")?.as_str()?))
            .map(|path| paths::real(&path));
        let mut roots = Self::default();
        for path in paths {
            if path.is_dir() {
                roots.there.push(path);
            } else if !path.exists() {
                roots.missing.push(path);
            }
        }
        let catalog = host.catalog();
        let items = catalog.entries.iter().map(|entry| &entry.item);
        let trees = items.filter(|item| item.kind == kind::WORKTREE && item.is(flag::LOCAL));
        let trees = trees.filter_map(|item| item.path.as_ref()).map(Path::new);
        let sources = roots.there.iter().chain(&roots.missing);
        let sources = sources.cloned().collect::<Vec<_>>();
        let mut trees = trees
            .filter(|path| !sources.iter().any(|source| path.starts_with(source)))
            .filter(|path| path.is_dir())
            .map(Path::to_path_buf)
            .collect::<Vec<_>>();
        // The list has another order after each use.
        trees.sort();
        trees.dedup();
        roots.there.extend(trees);
        roots
    }
}

fn watch(folders: &[PathBuf], send: &Sender<News>) -> Option<Stream> {
    let send = send.clone();
    // Also what someone edited since the app ran last.
    let since = dirty::flags().event();
    Stream::new(folders, LATENCY, since, move |events| {
        // The thread is gone only when nobody needs the news.
        let _ = send.send(News::Changed(events));
    })
}

/// The nearest thing in the list that has `path`.
fn near(path: &Path, catalog: &Catalog) -> Option<(PathBuf, String)> {
    path.ancestors().find_map(|path| {
        let entry = catalog.get(&ItemId::path(&path.to_string_lossy()))?;
        Some((path.to_path_buf(), entry.item.kind.clone()))
    })
}

/// Below the folder of a checkout. When the system loses count there, as in
/// the first `npm install`, nothing outside of it is in question. It names the
/// folder that has everything it lost.
fn is_inside(path: &Path, catalog: &Catalog) -> bool {
    let checkout = |word: &str| word == kind::REPO || word == kind::WORKTREE;
    // The git folder of a repo knows about worktrees elsewhere.
    let git = |part: Component| part.as_os_str() == ".git" || part.as_os_str() == ".bare";
    !path.components().any(git)
        && near(path, catalog).is_some_and(|(place, word)| checkout(&word) && place != path)
}

/// The checkout that has other files now. What git or a build writes for
/// itself is no edit; what git does shows in the time of its files.
fn edited(path: &Path, catalog: &Catalog) -> Option<String> {
    const NOISE: [&str; 7] = [
        ".git",
        ".bare",
        "node_modules",
        "target",
        "__pycache__",
        "venv",
        ".venv",
    ];
    let noise = |part: Component| NOISE.iter().any(|name| part.as_os_str() == *name);
    if path.components().any(noise) {
        return None;
    }
    let (place, word) = near(path, catalog)?;
    let checkout = word == kind::REPO || word == kind::WORKTREE;
    checkout.then(|| place.to_string_lossy().into_owned())
}

/// The path that the folders plugin should look at, when a change there can
/// change an item.
fn relevant(path: &Path, catalog: &Catalog) -> Option<PathBuf> {
    let checkout = |word: &str| word == kind::REPO || word == kind::WORKTREE;
    let parts = path.components().collect::<Vec<_>>();
    let git = |part: &Component| part.as_os_str() == ".git" || part.as_os_str() == ".bare";
    if let Some(at) = parts.iter().position(git) {
        let inside = parts[at + 1..]
            .iter()
            .map(|part| part.as_os_str().to_string_lossy());
        let inside = inside.collect::<Vec<_>>();
        let inside = inside.iter().map(AsRef::as_ref).collect::<Vec<&str>>();
        // Commits, fetched branches and submodules change no item.
        if matches!(
            inside[..],
            [
                "objects" | "refs" | "lfs" | "modules" | "hooks" | "info" | "rr-cache",
                ..
            ] | ["logs", _, ..]
        ) {
            return None;
        }
        let folder = parts[..at].iter().collect::<PathBuf>();
        return match near(&folder, catalog) {
            // A repo that a test or a build made inside a project.
            Some((place, word)) if checkout(&word) && place != folder => None,
            _ => Some(folder.join(parts[at])),
        };
    }
    match near(path, catalog) {
        Some((place, word)) if word != kind::GROUP => {
            let inside = path.strip_prefix(&place).ok()?;
            // A bare repo without a `.git` keeps its worktrees here.
            let trees = word == kind::REPO && inside.starts_with("worktrees");
            (trees || inside.as_os_str().is_empty()).then(|| path.to_path_buf())
        }
        // Something new in a group or in the source itself.
        _ => Some(path.to_path_buf()),
    }
}

#[cfg(test)]
mod tests;
