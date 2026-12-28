//! Folders of this Mac that hold repos, to offer them as a source.

use super::{
    options::Options,
    walk::{is_noise, Kind, Walk},
};
use crate::{files::paths, git::read};
use navgator_core::plugin::{Cancel, Suggestion};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Deep enough for `~/work/github/owner/repo`.
const DEPTH: usize = 3;
const MOST: usize = 8;

/// macOS asks the user before an app may look into some of these. A
/// suggestion is no reason for such a question, and the others hold no repos.
const PRIVATE: &[&str] = &[
    "Applications",
    "Desktop",
    "Documents",
    "Downloads",
    "Library",
    "Movies",
    "Music",
    "Pictures",
    "Public",
];

/// The folders in `home` that lead to repos, the one with the most first.
pub fn with_repos(home: &Path, cancel: &Cancel) -> Vec<Suggestion> {
    let entries = fs::read_dir(home).into_iter().flatten().flatten();
    let mut found = entries
        .filter_map(|entry| {
            let (path, name) = (entry.path(), entry.file_name().into_string().ok()?);
            let fits = path.is_dir() && !PRIVATE.contains(&&*name) && !is_noise(&path, &name);
            (fits && !cancel.is_cancelled()).then(|| best(&path, cancel))?
        })
        .collect::<Vec<_>>();
    found.sort_by(|(left, most), (right, more)| more.cmp(most).then_with(|| left.cmp(right)));
    found.truncate(MOST);
    found
        .into_iter()
        .map(|(path, repos)| {
            let about = paths::count(repos, "repo");
            Suggestion::new(paths::show(&path)).about(about).icon("\u{f07b}")
        })
        .collect()
}

/// The folder at or below `top` that has all of its repos and little else.
/// `None` without repos, and for a repo itself.
fn best(top: &Path, cancel: &Cancel) -> Option<(PathBuf, usize)> {
    let walk = Walk::of(&Options::below(top.to_path_buf(), DEPTH), cancel).ok()?;
    let is_repo = |kind: &Kind| matches!(kind, Kind::Repo(_));
    if is_repo(&walk.nodes.first()?.kind) {
        return None;
    }
    let repos = walk.nodes.iter().filter(|node| is_repo(&node.kind)).count();
    // As the user knows it, also when it is a link.
    let (mut at, mut path) = (0, top);
    loop {
        let children = walk.nodes.iter().enumerate().filter(|(_, node)| node.parent == Some(at));
        let children = children.collect::<Vec<_>>();
        let mut leading = children.iter().filter(|(_, node)| !matches!(node.kind, Kind::Folder));
        match (leading.next(), leading.next()) {
            // Beside other folders, only this one is about repos.
            (Some((only, node)), None) if children.len() > 1 && !has_repo(node) => {
                (at, path) = (*only, &node.path);
            }
            _ => break,
        }
    }
    (repos > 0).then(|| (path.to_path_buf(), repos))
}

fn has_repo(node: &super::walk::Node) -> bool {
    matches!(node.kind, Kind::Repo(_) | Kind::Worktree(_))
        || !matches!(read::look(&node.path), Ok(read::Found::Nothing))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_with_repos_come_with_their_count() {
        let home = tempfile::tempdir().expect("a folder");
        let repo = |path: &str| {
            let git = home.path().join(path).join(".git");
            fs::create_dir_all(git.join("objects")).expect("a folder");
            fs::create_dir_all(git.join("refs")).expect("a folder");
            fs::write(git.join("HEAD"), "ref: refs/heads/main\n").expect("written");
        };
        for path in [
            "code/acorn/tide",
            "code/acorn/reef",
            "code/ferry/kelp",
            "work/src/lamp",
            "Documents/secret",
            "alone",
        ] {
            repo(path);
        }
        fs::create_dir_all(home.path().join("work/drawings")).expect("a folder");
        fs::create_dir_all(home.path().join("photos/2020")).expect("a folder");
        let found = with_repos(home.path(), &Cancel::default());
        let told = found
            .iter()
            .map(|one| {
                let name = one.value.rsplit('/').next().expect("a name");
                (name, one.about.as_str())
            })
            .collect::<Vec<_>>();
        assert_eq!(told, [("code", "3 repos"), ("src", "1 repo")]);
    }
}
