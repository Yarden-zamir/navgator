//! Folders of this Mac that hold repos, to offer them as a source.

use super::{
    options::Options,
    walk::{is_noise, Kind, Walk},
};
use crate::{files::paths, git::read};
use navgator_core::{
    item::Icon,
    plugin::{Cancel, Suggestion},
};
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
        .map(|(path, repos)| Suggestion {
            value: paths::show(&path),
            about: paths::count(repos, "repo"),
            icon: Some(Icon::Glyph("\u{f07b}".to_string())),
            ..Suggestion::default()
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
    if repos == 0 {
        return None;
    }
    let mut at = 0;
    loop {
        let children = || {
            let nodes = walk.nodes.iter().enumerate();
            nodes.filter(|(_, node)| node.parent == Some(at))
        };
        let mut leading = children().filter(|(_, node)| !matches!(node.kind, Kind::Folder));
        match (leading.next(), leading.next()) {
            // Beside other folders, only this one is about repos.
            (Some((only, node)), None) if children().count() > 1 && !has_repo(node) => at = only,
            _ => break,
        }
    }
    let path = match at {
        // As the user knows it, also when it is a link.
        0 => top.to_path_buf(),
        at => walk.nodes[at].path.clone(),
    };
    Some((path, repos))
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
