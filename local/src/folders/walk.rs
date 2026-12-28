//! Finds out what is in a folder: repos, groups of repos, or just files.

use super::options::Options;
use crate::{
    files::paths::home,
    git::read::{self, Found, Repo},
};
use navgator_core::plugin::Cancel;
use std::{
    collections::{HashSet, VecDeque},
    fs, io,
    iter::successors,
    path::{Path, PathBuf},
};

/// How deep to look when the source does not say.
const DEPTH: usize = 4;
/// Enough for thousands of repos, and an end for a folder like `/`.
const MOST: usize = 20_000;

#[derive(Debug)]
pub enum Kind {
    Repo(Box<Repo>),
    /// A worktree with its repo, which can be anywhere.
    Worktree(Box<Repo>),
    /// Only leads to other things.
    Group,
    Folder,
    File,
}

#[derive(Debug)]
pub struct Node {
    pub path: PathBuf,
    /// The name at the place where it was found; a link has its own.
    pub name: String,
    /// In `Walk::nodes`. It always comes before its children.
    pub parent: Option<usize>,
    pub kind: Kind,
    /// Why nobody could look inside.
    pub unread: Option<String>,
}

/// A folder to look at.
struct Stop {
    path: PathBuf,
    name: String,
    parent: Option<usize>,
    depth: usize,
}

#[derive(Debug, Default)]
pub struct Walk {
    /// The first one is the folder of the source.
    pub nodes: Vec<Node>,
    /// There was more than one source should have.
    pub too_many: bool,
}

/// Folders that are no project of the user, and can be huge.
pub fn is_noise(path: &Path, name: &str) -> bool {
    let odd = name.starts_with('.')
        || name.ends_with(".app")
        || name.ends_with(".photoslibrary")
        || matches!(name, "node_modules" | "target" | "__pycache__" | "venv")
        || path == home().join("Library");
    if name.contains(crate::git::UNFINISHED) {
        return true;
    }
    // A repo can have any name, such as `.github`.
    odd && !path.join(".git").exists() && !path.join(".bare").exists()
}

impl Walk {
    /// `Err` when the folder itself cannot be read.
    pub fn of(options: &Options, cancel: &Cancel) -> io::Result<Self> {
        let root = options.path.canonicalize()?;
        let deepest = options.depth.unwrap_or(DEPTH);
        let mut walk = Self::default();
        let mut seen = HashSet::new();
        let mut next = VecDeque::from([Stop {
            name: read::name(&root),
            path: root.clone(),
            parent: None,
            depth: 0,
        }]);
        // Links come last, so a repo has its real place when it has one here.
        let mut links = VecDeque::new();
        while let Some(stop) = next.pop_front().or_else(|| links.pop_front()) {
            if cancel.is_cancelled() {
                break;
            }
            if !seen.insert(stop.path.clone()) {
                continue;
            }
            if walk.nodes.len() == MOST {
                walk.too_many = true;
                break;
            }
            let at = walk.nodes.len();
            let mut children = Vec::new();
            let looked = look(&stop.path).and_then(|kind| {
                if matches!(kind, Kind::Folder) && stop.depth < deepest {
                    children = folders(&stop.path, options)?;
                }
                Ok(kind)
            });
            let (kind, unread) = match looked {
                Ok(kind) => (kind, None),
                Err(error) if at == 0 => return Err(error),
                Err(error) => (Kind::Folder, Some(error.to_string())),
            };
            for (name, is_link) in children {
                let mut path = stop.path.join(&name);
                if is_link {
                    // One to somewhere above would lead around in circles.
                    match path.canonicalize() {
                        Ok(to) if to.is_dir() && !root.starts_with(&to) => path = to,
                        _ => continue,
                    }
                }
                let queue = if is_link { &mut links } else { &mut next };
                queue.push_back(Stop { path, name, parent: Some(at), depth: stop.depth + 1 });
            }
            walk.nodes.push(Node {
                path: stop.path,
                name: stop.name,
                parent: stop.parent,
                kind,
                unread,
            });
        }
        walk.sort_out(options.depth);
        Ok(walk)
    }

    /// A folder that leads to a repo is a group.
    fn sort_out(&mut self, asked: Option<usize>) {
        for at in (1..self.nodes.len()).rev() {
            let node = &self.nodes[at];
            let leads = matches!(node.kind, Kind::Repo(_) | Kind::Worktree(_) | Kind::Group);
            // Nobody knows what an unreadable one has. Say so in the list.
            if leads || node.unread.is_some() {
                if let Some(parent) = node.parent {
                    self.nodes[parent].kind = Kind::Group;
                }
            }
        }
        let Some(first) = self.nodes.first_mut() else {
            return;
        };
        if matches!(first.kind, Kind::Folder) && asked.is_some_and(|depth| depth > 0) {
            // The user asked for what is in there, repos or not.
            first.kind = Kind::Group;
        }
    }

    /// The folders that nobody could look into.
    pub fn unread(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|node| node.unread.is_some())
    }

    /// The nodes to show, each with the group that it belongs to.
    pub fn shown(&self) -> impl Iterator<Item = (usize, &Node)> {
        self.nodes.iter().enumerate().filter(|(at, node)| {
            match node.parent {
                // A source that leads to things is not one of them.
                None => !matches!(node.kind, Kind::Group),
                Some(parent) => *at > 0 && matches!(self.nodes[parent].kind, Kind::Group),
            }
        })
    }

    /// The groups above a node, the nearest last, without the source itself.
    pub fn above(&self, at: usize) -> Vec<usize> {
        let parent = |at: &usize| self.nodes[*at].parent.filter(|at| *at > 0);
        let mut above = successors(parent(&at), parent).collect::<Vec<_>>();
        above.reverse();
        above
    }
}

fn look(path: &Path) -> io::Result<Kind> {
    if !fs::metadata(path)?.is_dir() {
        return Ok(Kind::File);
    }
    Ok(match read::look(path)? {
        Found::Repo(repo) => Kind::Repo(Box::new(repo)),
        Found::Worktree(repo) => Kind::Worktree(Box::new(repo)),
        Found::Nothing => Kind::Folder,
    })
}

/// The folders in a folder, sorted by name, and whether each is a link.
fn folders(path: &Path, options: &Options) -> io::Result<Vec<(String, bool)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if !kind.is_dir() && !kind.is_symlink() {
            continue;
        }
        // A name that is no text has no id either.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let path = entry.path();
        if !is_noise(&path, &name) && !options.hides(&path, &name) {
            found.push((name, kind.is_symlink()));
        }
    }
    found.sort();
    Ok(found)
}
