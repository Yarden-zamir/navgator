//! Items from what a walk found.

use super::walk::{Kind, Node, Walk};
use crate::{
    files::paths,
    git::dirty,
    git::read::{Checkout, Head, Layout, Repo},
};
use navgator_core::{
    item::{flag, kind, Item, ItemId},
    plugin::Cancel,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::UNIX_EPOCH,
};

/// Names of files that an item carries for `has:`.
const NAMES: usize = 200;
/// Reading many small files waits more than it works.
const READERS: usize = 6;

/// Where an item belongs in the tree.
#[derive(Clone, Default)]
pub struct Place {
    pub name: String,
    pub parent: Option<ItemId>,
    pub prefix: Option<String>,
}

pub fn id(path: &Path) -> ItemId {
    ItemId::path(&path.to_string_lossy())
}

/// The items of the whole walk, in the order of the walk.
pub fn all(walk: &Walk, cancel: &Cancel) -> Vec<Item> {
    let shown = walk.shown().collect::<Vec<_>>();
    let repos = walk.nodes.iter().filter_map(|node| match &node.kind {
        Kind::Repo(repo) => Some(repo.common.as_path()),
        _ => None,
    });
    let repos = repos.collect::<HashSet<_>>();
    let next = AtomicUsize::new(0);
    let work = || {
        let mut found = Vec::new();
        while let Some(&(at, node)) = shown.get(next.fetch_add(1, Ordering::Relaxed)) {
            if cancel.is_cancelled() {
                break;
            }
            found.push((at, of_node(walk, at, node, &repos)));
        }
        found
    };
    let mut found = thread::scope(|scope| {
        let readers = (0..READERS).map(|_| scope.spawn(work)).collect::<Vec<_>>();
        let found = readers.into_iter().flat_map(|reader| {
            // A panic here is a bug; do not turn it into a short list.
            reader.join().expect("no reader panics")
        });
        found.collect::<Vec<_>>()
    });
    found.sort_by_key(|(at, _)| *at);
    let items = found.into_iter().flat_map(|(_, items)| items);
    let mut items = items.collect::<Vec<_>>();
    count_groups(&mut items);
    items
}

fn of_node(walk: &Walk, at: usize, node: &Node, repos: &HashSet<&Path>) -> Vec<Item> {
    let above = walk.above(at);
    let owners = above.iter().map(|&at| format!("{}/", walk.nodes[at].name));
    let prefix = owners.collect::<String>();
    let place = Place {
        name: node.name.trim_end_matches(".git").to_string(),
        parent: above.last().map(|&at| id(&walk.nodes[at].path)),
        prefix: Some(prefix).filter(|prefix| !prefix.is_empty()),
    };
    match &node.kind {
        Kind::Repo(repo) => of_repo(repo, &place),
        // Its repo brings it.
        Kind::Worktree(repo) if repos.contains(repo.common.as_path()) => Vec::new(),
        Kind::Worktree(repo) => {
            let linked = repo.linked().map(|(linked, _)| linked).unwrap_or_default();
            let mine = linked.iter().find(|one| one.path == node.path);
            let mut items = Vec::from_iter(mine.map(|one| of_worktree(repo, one)));
            for item in &mut items {
                // The repo is not in this list, so say its name here.
                item.prefix = Some(format!("{}/", repo.name()));
            }
            items
        }
        Kind::Group => vec![of_folder(&node.path, kind::GROUP, &place)],
        Kind::File => vec![of_folder(&node.path, kind::FILE, &place)],
        Kind::Folder => {
            let mut item = of_folder(&node.path, kind::FOLDER, &place);
            if let Some(cause) = &node.unread {
                item.flags.insert("unreadable".to_string());
                item.about = Some(format!("Cannot look inside: {cause}"));
            }
            vec![item]
        }
    }
}

/// The repo, then its worktrees.
pub fn of_repo(repo: &Repo, place: &Place) -> Vec<Item> {
    let mut item = local(&repo.root, kind::REPO, place);
    let linked = repo.linked().map(|(linked, _)| linked);
    if let Err(error) = &linked {
        item.about = Some(format!("Cannot read its worktrees: {error}"));
    }
    let mut checkouts = Vec::from_iter(repo.own());
    checkouts.extend(linked.unwrap_or_default());

    let layout = match repo.layout {
        Layout::Clone => "clone",
        Layout::Container | Layout::Bare => "bare",
    };
    fact(&mut item, "layout", layout);
    if let Some(remote) = repo.remote() {
        item.url = remote.page();
        item.same_as = vec![remote.same_as()];
    }
    if let Some(branch) = repo.default_branch() {
        fact(&mut item, "default", &branch);
    }
    if let Some(best) = repo.best(&checkouts) {
        // The folder to open when someone opens the repo as a whole.
        fact(&mut item, "checkout", &best.path.to_string_lossy());
        look_inside(&mut item, &best.path);
    }
    match checkouts.first().filter(|own| !own.linked) {
        Some(own) => on_checkout(&mut item, own),
        // Its worktrees say when something changed. Without one, the last
        // fetch does.
        None if checkouts.is_empty() => {
            item.changed = crate::git::read::modified(&repo.common);
        }
        None => {}
    }
    let mut items = vec![item];
    let linked = checkouts.iter().filter(|one| one.linked);
    items.extend(linked.map(|one| of_worktree(repo, one)));
    items
}

fn of_worktree(repo: &Repo, checkout: &Checkout) -> Item {
    let place = Place {
        name: crate::git::read::name(&checkout.path),
        parent: Some(id(&repo.root)),
        prefix: None,
    };
    let mut item = local(&checkout.path, kind::WORKTREE, &place);
    look_inside(&mut item, &checkout.path);
    on_checkout(&mut item, checkout);
    if checkout.locked.is_some() {
        item.flags.insert("locked".to_string());
    }
    let remote = repo.remote();
    let branch = checkout.branch().filter(|branch| {
        // Only when the branch is there under this name.
        let there = repo.upstream(branch);
        there.is_some_and(|(_, there)| there == *branch)
    });
    // Without a branch on the remote, it still belongs to its repo there.
    item.url = remote.and_then(|remote| match branch {
        Some(branch) => remote.branch_page(branch),
        None => remote.page(),
    });
    item
}

fn on_checkout(item: &mut Item, checkout: &Checkout) {
    item.changed = checkout.changed();
    if dirty::flags().is_dirty(&checkout.path.to_string_lossy()) {
        item.flags.insert(flag::DIRTY.to_string());
    }
    match &checkout.head {
        Head::Branch(branch) => fact(item, "branch", branch),
        Head::Detached(_) => {
            item.flags.insert("detached".to_string());
        }
    }
}

pub fn of_folder(path: &Path, word: &str, place: &Place) -> Item {
    let mut item = local(path, word, place);
    item.changed = crate::git::read::modified(path);
    if word == kind::FOLDER {
        look_inside(&mut item, path);
    }
    item
}

fn local(path: &Path, word: &str, place: &Place) -> Item {
    let mut item = Item::new(id(path), word, place.name.clone());
    item.parent.clone_from(&place.parent);
    item.prefix.clone_from(&place.prefix);
    item.path = Some(path.to_string_lossy().into_owned());
    item.flags.insert(flag::LOCAL.to_string());
    let created = fs::metadata(path).and_then(|facts| facts.created()).ok();
    item.created = created
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|time| time.as_secs() as i64);
    item
}

fn fact(item: &mut Item, key: &str, value: &str) {
    item.facts.insert(key.to_string(), value.to_string());
}

/// The names of the files, and the language when they leave no doubt.
fn look_inside(item: &mut Item, folder: &Path) {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names = entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name != ".git" && name != ".DS_Store")
        .collect::<Vec<_>>();
    if names.is_empty() {
        return;
    }
    names.sort();
    if let Some(lang) = language(&names) {
        fact(item, "lang", lang);
    }
    names.truncate(NAMES);
    fact(item, "files", &names.join("\n"));
}

/// The names are those of GitHub. With signs of two languages there is none,
/// and another source can say it better.
fn language(names: &[String]) -> Option<&'static str> {
    let has = |name: &str| names.iter().any(|have| have == name);
    let ends = |end: &str| names.iter().any(|have| have.ends_with(end));
    let script = if has("tsconfig.json") || has("deno.json") {
        "TypeScript"
    } else {
        "JavaScript"
    };
    let signs = [
        (has("Cargo.toml"), "Rust"),
        (has("package.json") || has("deno.json"), script),
        (has("go.mod"), "Go"),
        (
            has("pyproject.toml") || has("setup.py") || has("requirements.txt"),
            "Python",
        ),
        (has("pom.xml") || has("build.gradle"), "Java"),
        (has("build.gradle.kts"), "Kotlin"),
        (has("Gemfile"), "Ruby"),
        (has("Package.swift") || ends(".xcodeproj"), "Swift"),
        (ends(".sln") || ends(".csproj"), "C#"),
        (has("mix.exs"), "Elixir"),
        (has("composer.json"), "PHP"),
        (has("build.zig"), "Zig"),
        (has("CMakeLists.txt"), "C++"),
    ];
    let mut found = signs.iter().filter(|(there, _)| *there);
    let (_, lang) = found.next()?;
    found.next().is_none().then_some(*lang)
}

/// Say what is in each group, and which owner on the web it stands for.
fn count_groups(items: &mut [Item]) {
    #[derive(Default)]
    struct Group {
        repos: usize,
        others: usize,
        owners: HashSet<Option<String>>,
    }
    let mut groups = HashMap::<ItemId, Group>::new();
    for item in items.iter() {
        let Some(parent) = &item.parent else { continue };
        let group = groups.entry(parent.clone()).or_default();
        if item.kind != kind::REPO {
            group.others += 1;
            continue;
        }
        group.repos += 1;
        // `git:github.com/acorn` of `git:github.com/acorn/tidepool`
        let name = item.same_as.first();
        let owner = name.and_then(|name| Some(name.rsplit_once('/')?.0.to_string()));
        group.owners.insert(owner);
    }
    for item in items.iter_mut().filter(|item| item.kind == kind::GROUP) {
        let Some(group) = groups.remove(&item.id) else {
            continue;
        };
        let mut parts = Vec::new();
        if group.repos > 0 {
            parts.push(paths::count(group.repos, "repo"));
        }
        if group.others > 0 {
            let word = if group.repos > 0 { "other" } else { "folder" };
            parts.push(paths::count(group.others, word));
        }
        item.about = Some(parts.join(", "));
        // The folder has the name of an owner, and holds a repo of that owner.
        let end = format!("/{}", item.name.to_lowercase());
        let owner = group.owners.into_iter().flatten();
        item.same_as = owner
            .filter(|owner| owner.ends_with(&end))
            .take(1)
            .collect();
    }
}
