//! Repos, worktrees, groups and folders on this disk.

mod branches;
mod items;
mod options;
mod places;
mod summary;
mod walk;
mod watch;

use crate::{
    git::{
        dirty::Flags,
        read::{self, Found, Repo},
    },
    paths,
};
use items::Place;
use navgator_core::{
    command::Command,
    doc::Doc,
    item::{Icon, Item, ItemId},
    plugin::{
        Action, Base, Batch, Cancel, Effect, Info, Out, Outcome, Plugin, Scan, Sink, Step,
        Suggestion, Tab, Values, SOURCE,
    },
    problem::Problem,
    query::Query,
    sync::Held,
};
use navgator_product::{flag, kind};
use options::Options;
pub use places::with_repos;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::ErrorKind,
    iter::successors,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex, OnceLock},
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
    repos: Vec<Repo>,
    /// Someone looked at everything before.
    looked: bool,
}

type Shelf = Arc<Mutex<Known>>;

#[derive(Default)]
pub struct Folders {
    /// By the options of the source. Two looks at one source wait for each
    /// other, so a small one never works with half of a list.
    known: Mutex<HashMap<String, Shelf>>,
    /// Which checkouts have changes. The watcher looks for them.
    flags: Arc<Flags>,
    /// Only the app has it: the command line never watches.
    bell: OnceLock<watch::Bell>,
}

impl Folders {
    pub fn new(flags: Arc<Flags>) -> Self {
        Self { flags, ..Self::default() }
    }

    fn shelf(&self, scan: &Scan) -> Shelf {
        let key = format!("{} {}", scan.source, scan.options);
        Arc::clone(self.known.held().entry(key).or_default())
    }

    fn look(&self, scan: &Scan, out: &Out<Batch>) -> Result<(), Problem> {
        let options = Options::read(&scan.options)?;
        if scan.trial {
            return Known::default().look_at_all(&options, &self.flags, out);
        }
        let shelf = self.shelf(scan);
        let mut known = shelf.held();
        if scan.changed.is_empty() || !known.looked {
            return known.look_at_all(&options, &self.flags, out);
        }
        let changed = scan.changed.iter().map(|path| paths::real(Path::new(path)));
        let repos = known.touched(&options, changed);
        if repos
            .is_some_and(|repos| repos.iter().all(|id| known.look_at_repo(id, &self.flags, out)))
        {
            return Ok(());
        }
        known.look_at_all(&options, &self.flags, out)
    }
}

fn is_checkout(item: &Item) -> bool {
    let clone = || item.facts.get("layout").is_some_and(|layout| layout == "clone");
    item.is(flag::LOCAL) && (item.kind == kind::WORKTREE || item.kind == kind::REPO && clone())
}

/// `git status` takes long, so its last answer counts.
fn say_what_is_dirty(items: &mut [Item], flags: &Flags) {
    for item in items.iter_mut().filter(|item| is_checkout(item)) {
        if item.path.as_ref().is_some_and(|path| flags.is_dirty(path)) {
            item.flags.insert(flag::DIRTY.to_string());
        }
    }
}

/// `is:dirty`, also turned around.
fn asks_for_changes(text: &str) -> bool {
    let query = Query::parse(text);
    let mut terms = query.terms.iter();
    terms.any(|term| term.test.asks("is:", flag::DIRTY))
}

impl Known {
    fn look_at_all(
        &mut self,
        options: &Options,
        flags: &Flags,
        out: &Out<Batch>,
    ) -> Result<(), Problem> {
        let walk = Walk::of(options, &out.cancel).map_err(|error| cannot_read(options, &error))?;
        let mut found = items::all(&walk, &out.cancel);
        say_what_is_dirty(&mut found, flags);
        if out.cancel.is_cancelled() {
            return Ok(());
        }
        let fresh = found.iter().map(|item| (item.id.clone(), item.clone()));
        let fresh = fresh.collect::<BTreeMap<_, _>>();
        let mut unsure = walk.unread().map(|node| items::id(&node.path)).collect::<Vec<_>>();
        if walk.too_many {
            // It did not come to every folder.
            unsure.extend(fresh.keys().cloned());
            unsure.extend(self.items.keys().cloned());
        }
        for part in found.chunks(BATCH) {
            out.put(Batch::Put(part.to_vec()));
        }
        // The host ignores `Complete` for a small look, so say it here too.
        let gone = self.items.keys().filter(|id| !fresh.contains_key(*id));
        let gone = gone.filter(|id| !self.is_below(id, &unsure)).cloned();
        tell(out, Batch::Gone, gone.collect());
        if !walk.too_many {
            out.put(Batch::Unsure(unsure));
            out.put(Batch::Complete);
        }
        self.items = fresh;
        let repo = |node: &walk::Node| match &node.kind {
            walk::Kind::Repo(repo) => Some(repo.as_ref().clone()),
            _ => None,
        };
        self.repos = walk.nodes.iter().filter_map(repo).collect();
        self.looked = true;
        problems(options, &walk)
    }

    fn is_below(&self, id: &ItemId, tops: &[ItemId]) -> bool {
        let above = |id: &&ItemId| self.items.get(*id)?.parent.as_ref();
        successors(Some(id), above).any(|id| tops.contains(id))
    }

    /// The repos that the paths belong to. `None` when something came, went,
    /// or turned into something else.
    fn touched(
        &self,
        options: &Options,
        paths: impl Iterator<Item = PathBuf>,
    ) -> Option<BTreeSet<ItemId>> {
        let root = paths::real(&options.path);
        let mut repos = BTreeSet::new();
        for path in paths {
            let by_git = self
                .repos
                .iter()
                .find(|repo| path.starts_with(&repo.common) && repo.layout != read::Layout::Bare);
            if let Some(repo) = by_git {
                repos.insert(items::id(&repo.root));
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
                    _ => return None,
                },
                // In a folder without repos only a new repo matters, and the
                // folder itself.
                Some(item) if item.kind != kind::GROUP => {
                    let new = !matches!(read::look(&path), Ok(Found::Nothing));
                    if new || item.path.as_deref().map(Path::new) == Some(&path) {
                        return None;
                    }
                }
                _ if path.starts_with(&root) => return None,
                // Another source has it.
                _ => {}
            }
        }
        Some(repos)
    }

    /// `false` when the repo is no repo any more.
    fn look_at_repo(&mut self, id: &ItemId, flags: &Flags, out: &Out<Batch>) -> bool {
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
        let mut fresh = items::of_repo(&repo, &place);
        say_what_is_dirty(&mut fresh, flags);
        let gone = self.items.values().filter(|item| {
            item.parent.as_ref() == Some(id) && !fresh.iter().any(|new| new.id == item.id)
        });
        let gone = gone.map(|item| item.id.clone()).collect::<Vec<_>>();
        self.items.retain(|id, _| !gone.contains(id));
        let is_new = |item: &Item| self.items.get(&item.id) != Some(item);
        let news = fresh.into_iter().filter(is_new).collect::<Vec<_>>();
        self.items.extend(news.iter().map(|item| (item.id.clone(), item.clone())));
        if let Some(have) = self.repos.iter_mut().find(|have| have.root == repo.root) {
            *have = repo;
        }
        tell(out, Batch::Gone, gone);
        tell(out, Batch::Put, news);
        true
    }
}

fn tell<T>(out: &Out<Batch>, what: fn(Vec<T>) -> Batch, news: Vec<T>) {
    if !news.is_empty() {
        out.put(what(news));
    }
}

fn cannot_read(options: &Options, error: &std::io::Error) -> Problem {
    let path = paths::show(&options.path);
    if error.kind() == ErrorKind::NotFound {
        let sources = Action::command(Command::Sources);
        return Problem::new(format!("There is no {path}"))
            .because("A source in the config names it. What it had before stays in the list.")
            .fix(Action { label: "Open the sources".to_string(), ..sources })
            .try_again();
    }
    let problem = Problem::new(format!("Cannot read {path}")).because(error).try_again();
    if error.raw_os_error() != Some(libc::EPERM) {
        return problem;
    }
    // macOS keeps folders such as Desktop from apps until the user agrees.
    problem.fix(Action::new(PRIVACY, "Open the privacy settings", "\u{f023}").of(ID))
}

/// What the look could not do. The list is good all the same.
fn problems(options: &Options, walk: &Walk) -> Result<(), Problem> {
    let path = paths::show(&options.path);
    if walk.too_many {
        let cause = "It has too many folders. Set `depth`, or leave some out with `hide`.";
        return Err(Problem::new(format!("Did not see all of {path}")).because(cause));
    }
    let mut unread = walk.unread();
    let Some(first) = unread.next() else {
        return Ok(());
    };
    let why = first.unread.as_deref().unwrap_or_default();
    let first = paths::show(&first.path);
    let more = match unread.count() {
        0 => String::new(),
        count => format!(" and {count} more"),
    };
    Err(Problem::new(format!("Cannot look into {first}{more}"))
        .because(format!("{why}. Add it to `hide` of the source if that is fine."))
        .try_again())
}

impl Plugin for Folders {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Folders".to_string(),
            about: "Repos, worktrees and folders on this Mac (reads .git itself, hears of changes from FSEvents)".to_string(),
            icon: Icon::glyph("\u{f07b}"),
            source: Some(Options::schema()),
            paths: true,
            kinds: navgator_product::kinds(),
            names: vec!["branch".to_string()],
            on_request: vec!["is:dirty".to_string()],
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        sink.end_with(|out| self.look(scan, out));
    }

    fn search(&self, scan: &Scan, text: &str, sink: Sink<Batch>) {
        if asks_for_changes(text) {
            self.flags.want_all();
        }
        let shelf = self.shelf(scan);
        let Known { items, repos, .. } = &*shelf.held();
        let found = branches::search(items, repos, text, &scan.source, &sink.cancel);
        sink.end(Ok(Batch::Put(found)));
    }

    /// Hear from the disk what changed.
    fn follow(&self, base: Base) {
        let (send, news) = mpsc::channel();
        let bell = watch::Bell::new(send.clone(), Arc::clone(&self.flags));
        if self.bell.set(bell).is_ok() {
            watch::follow(base, Arc::clone(&self.flags), send, news);
        }
    }

    fn shown(&self) {
        self.bell.get().into_iter().for_each(watch::Bell::shown);
    }

    fn listed(&self) {
        self.bell.get().into_iter().for_each(watch::Bell::listed);
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let group = item.kind == kind::GROUP && item.path.is_some();
        let tab = group.then(|| Tab::new("summary", "Overview", "\u{f0ca}").rank(50));
        tab.into_iter().collect()
    }

    fn preview(&self, item: &Item, _tab: &str, sink: Sink<Doc>) {
        let shelves = self.known.held().values().cloned().collect::<Vec<_>>();
        let below = shelves.iter().find_map(|shelf| {
            let known = shelf.held();
            known.items.get(&item.id)?;
            let below = |one: &&Item| known.is_below(&one.id, std::slice::from_ref(&item.id));
            Some(known.items.values().filter(below).cloned().collect::<Vec<_>>())
        });
        // Right after the start nobody looked yet.
        let below = below.map_or_else(|| look_below(item, &self.flags, &sink.cancel), Ok);
        sink.end(below.map(|below| summary::of(item, &below)));
    }

    fn run(&self, _: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let page =
            "x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders";
        sink.finish(match action {
            PRIVACY => Ok(Outcome::default().then(Effect::OpenUrl(page.to_string()))),
            _ => Err(Problem::new("Folders has no such action")),
        });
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

fn look_below(group: &Item, flags: &Flags, cancel: &Cancel) -> Result<Vec<Item>, Problem> {
    let options = Options::read(&serde_json::json!({ "path": group.path }))?;
    let walk = Walk::of(&options, cancel).map_err(|error| cannot_read(&options, &error))?;
    let mut items = items::all(&walk, cancel);
    say_what_is_dirty(&mut items, flags);
    for item in &mut items {
        // The group is the folder of this look, so it is no item of it.
        item.parent.get_or_insert_with(|| group.id.clone());
    }
    Ok(items)
}

#[cfg(test)]
mod tests;
