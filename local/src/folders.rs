//! Repos, worktrees, groups and folders on this disk.

mod branches;
mod items;
mod options;
mod places;
mod summary;
mod walk;

use crate::{
    files::paths,
    git::{
        dirty,
        read::{self, Found, Repo},
    },
};
use items::Place;
use navgator_core::{
    command::Command,
    doc::Doc,
    item::{flag, kind, Icon, Item, ItemId},
    plugin::{
        Action, Batch, Cancel, Effect, Info, Outcome, Plugin, Scan, Sink, Step, Suggestion, Tab,
        Values, SOURCE,
    },
    problem::Problem,
    query::{Query, Test},
};
use options::Options;
pub use places::with_repos;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};
use walk::Walk;

pub const ID: &str = "folders";
const PRIVACY: &str = "open-privacy";
/// Items in one batch, so the first ones show early.
const BATCH: usize = 200;

/// What the last look found. It tells a small look what is gone.
#[derive(Default)]
struct Known {
    items: BTreeMap<ItemId, Item>,
    /// The shared git folder and the item of each repo.
    repos: Vec<(Repo, ItemId)>,
    /// Someone looked at everything before.
    looked: bool,
}

type Shelf = Arc<Mutex<Known>>;

#[derive(Default)]
pub struct Folders {
    /// By the options of the source. Two looks at one source wait for each
    /// other, so a small one never works with half of a list.
    known: Mutex<HashMap<String, Shelf>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // After a panic the memory is old, never broken: each look replaces it.
    mutex.lock().unwrap_or_else(|bad| bad.into_inner())
}

impl Folders {
    fn shelf(&self, scan: &Scan) -> Shelf {
        let key = format!("{} {}", scan.source, scan.options);
        Arc::clone(lock(&self.known).entry(key).or_default())
    }

    fn look(&self, scan: &Scan, sink: &Sink<Batch>) -> Result<(), Problem> {
        let options = Options::read(&scan.options)?;
        if scan.trial {
            return Known::default().look_at_all(&options, sink);
        }
        let shelf = self.shelf(scan);
        let mut known = lock(&shelf);
        if let Some(text) = &scan.search {
            if asks_for_changes(text) {
                dirty::flags().want_all();
            }
            let source = scan.source.as_str();
            let found = branches::search(&known.items, &known.repos, text, source, &sink.cancel);
            sink.put(Batch::Put(found));
            return Ok(());
        }
        if scan.changed.is_empty() || !known.looked {
            return known.look_at_all(&options, sink);
        }
        let changed = scan.changed.iter().map(|path| paths::real(Path::new(path)));
        match known.touched(&options, changed) {
            Touched::Repos(repos) => {
                for id in repos {
                    if !known.look_at_repo(&id, sink) {
                        return known.look_at_all(&options, sink);
                    }
                }
                Ok(())
            }
            Touched::Tree => known.look_at_all(&options, sink),
        }
    }
}

/// `is:dirty`, also turned around.
fn asks_for_changes(text: &str) -> bool {
    let query = Query::parse(text);
    let mut terms = query.terms.iter();
    terms.any(|term| matches!(&term.test, Test::Is(word) if word.eq_ignore_ascii_case(flag::DIRTY)))
}

enum Touched {
    Repos(BTreeSet<ItemId>),
    /// Something came, went, or turned into something else.
    Tree,
}

impl Known {
    fn look_at_all(&mut self, options: &Options, sink: &Sink<Batch>) -> Result<(), Problem> {
        let walk = Walk::of(options, &sink.cancel).map_err(|error| cannot_read(options, &error))?;
        let found = items::all(&walk, &sink.cancel);
        if sink.cancel.is_cancelled() {
            return Ok(());
        }
        let fresh = found.iter().map(|item| (item.id.clone(), item.clone()));
        let fresh = fresh.collect::<BTreeMap<_, _>>();
        let unread = walk.nodes.iter().filter(|node| node.unread.is_some());
        let mut unsure = unread.map(|node| items::id(&node.path)).collect::<Vec<_>>();
        if walk.too_many {
            // It did not come to every folder.
            unsure.extend(fresh.keys().cloned());
            unsure.extend(self.items.keys().cloned());
        }
        // The host ignores `Complete` for a small look, so say it here too.
        let gone = self.items.keys().filter(|id| !fresh.contains_key(*id));
        let gone = gone.filter(|id| !self.is_below(id, &unsure)).cloned();
        let gone = gone.collect::<Vec<_>>();
        for part in found.chunks(BATCH) {
            sink.put(Batch::Put(part.to_vec()));
        }
        if !gone.is_empty() {
            sink.put(Batch::Gone(gone));
        }
        if !walk.too_many {
            sink.put(Batch::Unsure(unsure));
            sink.put(Batch::Complete);
        }
        self.items = fresh;
        self.repos = walk
            .nodes
            .iter()
            .filter_map(|node| match &node.kind {
                walk::Kind::Repo(repo) => Some((repo.as_ref().clone(), items::id(&node.path))),
                _ => None,
            })
            .collect();
        self.looked = true;
        problems(options, &walk)
    }

    fn is_below(&self, id: &ItemId, tops: &[ItemId]) -> bool {
        let mut at = Some(id);
        while let Some(id) = at {
            if tops.contains(id) {
                return true;
            }
            at = self.items.get(id).and_then(|item| item.parent.as_ref());
        }
        false
    }

    /// Which part of the tree the paths belong to.
    fn touched(&self, options: &Options, paths: impl Iterator<Item = PathBuf>) -> Touched {
        let root = paths::real(&options.path);
        let mut repos = BTreeSet::new();
        for path in paths {
            let by_git = self.repos.iter().find(|(repo, _)| {
                path.starts_with(&repo.common) && repo.layout != read::Layout::Bare
            });
            if let Some((_, id)) = by_git {
                repos.insert(id.clone());
                continue;
            }
            let above = path.ancestors();
            let near = above.map(items::id).find_map(|id| self.items.get(&id));
            match near {
                Some(item) if item.kind == kind::REPO => {
                    repos.insert(item.id.clone());
                }
                Some(item) if item.kind == kind::WORKTREE => match &item.parent {
                    Some(parent) if self.items.contains_key(parent) => {
                        repos.insert(parent.clone());
                    }
                    _ => return Touched::Tree,
                },
                // In a folder without repos only a new repo matters, and the
                // folder itself.
                Some(item) if item.kind != kind::GROUP => {
                    let new = !matches!(read::look(&path), Ok(Found::Nothing));
                    if new || item.path.as_deref().map(Path::new) == Some(&path) {
                        return Touched::Tree;
                    }
                }
                _ if path.starts_with(&root) => return Touched::Tree,
                // Another source has it.
                _ => {}
            }
        }
        Touched::Repos(repos)
    }

    /// `false` when the repo is no repo any more.
    fn look_at_repo(&mut self, id: &ItemId, sink: &Sink<Batch>) -> bool {
        let Some(old) = self.items.get(id) else {
            return false;
        };
        let place = Place {
            name: old.name.clone(),
            parent: old.parent.clone(),
            prefix: old.prefix.clone(),
        };
        let folder = PathBuf::from(old.path.clone().unwrap_or_default());
        let Ok(Found::Repo(repo)) = read::look(&folder) else {
            return false;
        };
        let fresh = items::of_repo(&repo, &place);
        let gone = self.items.values().filter(|item| {
            item.parent.as_ref() == Some(id) && !fresh.iter().any(|new| new.id == item.id)
        });
        let gone = gone.map(|item| item.id.clone()).collect::<Vec<_>>();
        for id in &gone {
            self.items.remove(id);
        }
        let news = fresh
            .into_iter()
            .filter(|item| self.items.get(&item.id) != Some(item))
            .collect::<Vec<_>>();
        for item in &news {
            self.items.insert(item.id.clone(), item.clone());
        }
        if let Some(have) = self.repos.iter_mut().find(|(_, have)| have == id) {
            have.0 = repo;
        }
        if !gone.is_empty() {
            sink.put(Batch::Gone(gone));
        }
        if !news.is_empty() {
            sink.put(Batch::Put(news));
        }
        true
    }
}

fn cannot_read(options: &Options, error: &std::io::Error) -> Problem {
    let path = paths::show(&options.path);
    if error.kind() == ErrorKind::NotFound {
        return Problem::new(format!("There is no {path}"))
            .because("A source in the config names it. What it had before stays in the list.")
            .fix(Action {
                label: "Open the sources".to_string(),
                ..Action::command(Command::Sources)
            })
            .try_again();
    }
    let problem = Problem::new(format!("Cannot read {path}")).because(error);
    allow(
        problem.try_again(),
        error.raw_os_error() == Some(libc::EPERM),
    )
}

/// macOS keeps folders such as Desktop from apps until the user agrees.
fn allow(problem: Problem, by_the_system: bool) -> Problem {
    if !by_the_system {
        return problem;
    }
    problem.fix(Action {
        plugin: ID.to_string(),
        ..Action::new(PRIVACY, "Open the privacy settings", "\u{f023}")
    })
}

/// What the look could not do. The list is good all the same.
fn problems(options: &Options, walk: &Walk) -> Result<(), Problem> {
    let path = paths::show(&options.path);
    if walk.too_many {
        let cause = "It has too many folders. Set `depth`, or leave some out with `hide`.";
        return Err(Problem::new(format!("Did not see all of {path}")).because(cause));
    }
    let unread = walk.nodes.iter().filter(|node| node.unread.is_some());
    let unread = unread.collect::<Vec<_>>();
    let Some(first) = unread.first() else {
        return Ok(());
    };
    let why = first.unread.as_deref().unwrap_or_default();
    let first = paths::show(&first.path);
    let more = match unread.len() {
        1 => String::new(),
        count => format!(" and {} more", count - 1),
    };
    Err(Problem::new(format!("Cannot look into {first}{more}"))
        .because(format!(
            "{why}. Add it to `hide` of the source if that is fine."
        ))
        .try_again())
}

impl Plugin for Folders {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Folders".to_string(),
            about: "Repos, worktrees and folders on this Mac".to_string(),
            icon: Some(Icon::Glyph("\u{f07b}".to_string())),
            source: Some(Options::schema()),
            paths: true,
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        let result = self.look(scan, &sink);
        sink.done(result);
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        if item.kind != kind::GROUP || item.path.is_none() {
            return Vec::new();
        }
        vec![Tab {
            id: "summary".to_string(),
            title: "Overview".to_string(),
            icon: Some(Icon::Glyph("\u{f0ca}".to_string())),
            rank: 50,
            ..Tab::default()
        }]
    }

    fn preview(&self, item: &Item, _tab: &str, sink: Sink<Doc>) {
        let shelves = lock(&self.known).values().cloned().collect::<Vec<_>>();
        let below = shelves.iter().find_map(|shelf| {
            let known = lock(shelf);
            known.items.contains_key(&item.id).then(|| {
                let items = known.items.values();
                let below =
                    items.filter(|one| known.is_below(&one.id, std::slice::from_ref(&item.id)));
                below.cloned().collect::<Vec<_>>()
            })
        });
        // Right after the start nobody looked yet.
        let below = below.map_or_else(|| look_below(item, &sink.cancel), Ok);
        sink.done(below.map(|below| sink.put(summary::of(item, &below))));
    }

    fn run(&self, _: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        if action != PRIVACY {
            return sink.done(Err(Problem::new("Folders has no such action")));
        }
        let page =
            "x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders";
        sink.put(Step::Finished(Outcome {
            then: Some(Effect::OpenUrl(page.to_string())),
            ..Outcome::default()
        }));
        sink.done(Ok(()));
    }

    /// For the folder of a new source: those that hold repos, then whatever
    /// the user types.
    fn suggest(
        &self,
        _: Option<&Item>,
        action: &str,
        field: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        if action == SOURCE && field == "path" {
            let text = values.get(field).map_or("", |text| text.trim());
            sink.put(if text.is_empty() {
                places::with_repos(&paths::home(), &sink.cancel)
            } else {
                paths::suggest(text)
            });
        }
        sink.done(Ok(()));
    }
}

fn look_below(group: &Item, cancel: &Cancel) -> Result<Vec<Item>, Problem> {
    let options = Options::read(&serde_json::json!({ "path": group.path }))?;
    let walk = Walk::of(&options, cancel).map_err(|error| cannot_read(&options, &error))?;
    let mut items = items::all(&walk, cancel);
    for item in &mut items {
        // The group is the folder of this look, so it is no item of it.
        item.parent.get_or_insert_with(|| group.id.clone());
    }
    Ok(items)
}

#[cfg(test)]
mod tests;
