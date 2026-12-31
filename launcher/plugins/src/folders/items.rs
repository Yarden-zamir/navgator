//! Items from what a walk found.

use super::{
    options::like,
    walk::{Kind, Node, Walk},
};
use crate::{
    git::{
        dirty,
        read::{modified, name, Checkout, Head, Layout, Repo},
    },
    paths,
};
use navgator_core::{
    item::{Item, ItemId, Name},
    plugin::Cancel,
};
use navgator_product::{flag, kind};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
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
    let found = thread::scope(|scope| {
        let readers = (0..READERS).map(|_| scope.spawn(work)).collect::<Vec<_>>();
        // A panic here is a bug; do not turn it into a short list.
        let found = readers.into_iter().flat_map(|reader| reader.join().expect("no reader panics"));
        found.collect::<BTreeMap<_, _>>()
    });
    let mut items = found.into_values().flatten().collect::<Vec<_>>();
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

    fact(&mut item, "layout", if repo.layout == Layout::Clone { "clone" } else { "bare" });
    if repo.layout != Layout::Clone {
        item.flags.insert(flag::HOLLOW.to_string());
    }
    if let Some(remote) = repo.remote() {
        item.url = remote.page();
        item.same_as = vec![remote.same_as().into()];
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
        Some(own) => {
            on_checkout(&mut item, own);
            item.same_as.extend(branch_name(repo, own));
        }
        // Its worktrees say when something changed. Without one, the last
        // fetch does.
        None if checkouts.is_empty() => {
            item.changed = modified(&repo.common);
        }
        None => {}
    }
    let mut items = vec![item];
    let linked = checkouts.iter().filter(|one| one.linked);
    items.extend(linked.map(|one| of_worktree(repo, one)));
    items
}

fn of_worktree(repo: &Repo, checkout: &Checkout) -> Item {
    let place = Place { name: name(&checkout.path), parent: Some(id(&repo.root)), prefix: None };
    let mut item = local(&checkout.path, kind::WORKTREE, &place);
    look_inside(&mut item, &checkout.path);
    on_checkout(&mut item, checkout);
    if checkout.locked.is_some() {
        item.flags.insert("locked".to_string());
    }
    let remote = repo.remote();
    // Only when the branch is there under this name.
    let is_there = |branch: &&str| repo.upstream(branch).is_some_and(|(_, there)| there == *branch);
    let branch = checkout.branch().filter(is_there);
    // Without a branch on the remote, it still belongs to its repo there.
    item.url = remote.and_then(|remote| match branch {
        Some(branch) => remote.branch_page(branch),
        None => remote.page(),
    });
    item.same_as.extend(branch_name(repo, checkout));
    item
}

/// What a pull request calls the branch of a checkout.
fn branch_name(repo: &Repo, checkout: &Checkout) -> Option<Name> {
    let there = repo.remote()?.same_as().replacen("git:", "branch:", 1);
    Some(format!("{there}#{}", checkout.branch()?).into())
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
    item.changed = modified(path);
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
    let since = created.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    item.created = since.map(|time| time.as_secs() as i64);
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

/// The files that tell the language, by the name that GitHub has for it.
const LANGUAGES: [(&str, &str); 13] = [
    ("Rust", "Cargo.toml"),
    ("JavaScript", "package.json deno.json"),
    ("Go", "go.mod"),
    ("Python", "pyproject.toml setup.py requirements.txt"),
    ("Java", "pom.xml build.gradle"),
    ("Kotlin", "build.gradle.kts"),
    ("Ruby", "Gemfile"),
    ("Swift", "Package.swift *.xcodeproj"),
    ("C#", "*.sln *.csproj"),
    ("Elixir", "mix.exs"),
    ("PHP", "composer.json"),
    ("Zig", "build.zig"),
    ("C++", "CMakeLists.txt"),
];

/// With signs of two languages there is none, and another source can say it
/// better.
fn language(names: &[String]) -> Option<&'static str> {
    let has = |sign: &str| names.iter().any(|name| like(sign, name));
    let mut found = LANGUAGES.iter().filter(|(_, signs)| signs.split(' ').any(has));
    match (found.next()?.0, found.next()) {
        (_, Some(_)) => None,
        ("JavaScript", _) if has("tsconfig.json") || has("deno.json") => Some("TypeScript"),
        (language, _) => Some(language),
    }
}

/// Say what is in each group, and which owner on the web it stands for.
fn count_groups(items: &mut [Item]) {
    let mut inside = HashMap::<ItemId, Vec<Option<String>>>::new();
    for item in items.iter() {
        if let Some(parent) = &item.parent {
            // `git:github.com/acorn` of `git:github.com/acorn/tidepool`
            let owner = item.same_as.first().and_then(|name| name.rsplit_once('/'));
            let owner = owner.map_or(String::new(), |(owner, _)| owner.to_string());
            let repo = (item.kind == kind::REPO).then_some(owner);
            inside.entry(parent.clone()).or_default().push(repo);
        }
    }
    for item in items.iter_mut().filter(|item| item.kind == kind::GROUP) {
        let Some(inside) = inside.remove(&item.id) else {
            continue;
        };
        let all = inside.len();
        let owners = inside.into_iter().flatten().collect::<Vec<_>>();
        let (repos, others) = (owners.len(), all - owners.len());
        item.about = Some(match (repos, others) {
            (0, _) => paths::count(others, "folder"),
            (_, 0) => paths::count(repos, "repo"),
            _ => format!("{}, {}", paths::count(repos, "repo"), paths::count(others, "other")),
        });
        // The folder has the name of an owner, and holds a repo of that owner.
        let end = format!("/{}", item.name.to_lowercase());
        let owner = owners.into_iter().find(|owner| owner.ends_with(&end));
        item.same_as = owner.map(Name::from).into_iter().collect();
    }
}
