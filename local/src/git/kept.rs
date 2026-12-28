//! Commits that only the log of a worktree leads to. Its log goes with the
//! worktree, so they get a name of their own first.

use super::{
    read::{entries, Head, Repo},
    run::{Failed, Git},
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// Where they are after that, each under its id.
pub const KEPT: &str = "refs/navgator/kept";

/// Keep what nothing leads to without the git folders `going`. The result
/// says where it is, for the end of a message.
pub fn keep(repo: &Repo, going: &[PathBuf]) -> Result<Option<String>, Failed> {
    // The last commits of the lines that are only there.
    let mut only = BTreeSet::new();
    for gitdir in going {
        let head = match repo.head(gitdir, gitdir) {
            head if !head.is_known() => {
                return Err(format!("Cannot read the HEAD in {}", gitdir.display()).into());
            }
            // Git writes no log when the config says so.
            Head::Detached(id) => id,
            Head::Branch(_) => String::new(),
        };
        // Its own log, and with it those of all branches.
        let ids = list(gitdir, &["--no-walk", "--ignore-missing", "--stdin", "--reflog"], &head)?;
        only.extend(ids.lines().map(str::to_string));
    }
    // What a branch, a tag or a log leads to is safe, with all below it.
    let mut others = entries(&repo.common.join("worktrees"))?;
    others.retain(|gitdir| !going.contains(gitdir));
    only = beyond(&repo.common, &only)?;
    for gitdir in others {
        if !only.is_empty() {
            // One that nobody can read keeps nothing safe.
            only = beyond(&gitdir, &only).unwrap_or(only);
        }
    }
    let git = Git::at(&repo.common);
    for id in &only {
        git.set(&["update-ref", &format!("{KEPT}/{id}"), id])?;
    }
    Ok(match (only.len(), only.first()) {
        (_, None) => None,
        (1, Some(id)) => Some(format!("A commit that no branch has is kept as {KEPT}/{id}.")),
        (all, _) => Some(format!("{all} commits that no branch has are kept under {KEPT}/.")),
    })
}

/// The last commits of what `ids` lead to, but no ref and no log that counts in
/// this git folder.
fn beyond(gitdir: &Path, ids: &BTreeSet<String>) -> Result<BTreeSet<String>, Failed> {
    let ids = Vec::from_iter(ids.iter().map(String::as_str)).join("\n");
    let args = ["--parents", "--ignore-missing", "--stdin", "--not", "--all", "--reflog"];
    let list = list(gitdir, &args, &ids)?;
    let (mut found, mut below) = (BTreeSet::new(), BTreeSet::new());
    for line in list.lines() {
        let mut ids = line.split(' ').map(str::to_string);
        found.extend(ids.next());
        below.extend(ids);
    }
    Ok(&found - &below)
}

/// Ask only this git folder. Git would look for another one when it is broken,
/// and nobody would hear that its log is missing.
fn list(gitdir: &Path, args: &[&str], ids: &str) -> Result<String, Failed> {
    let only_it = ["--git-dir=.", "rev-list", "--single-worktree"];
    Git::at(gitdir).given(ids).read(&[&only_it, args].concat())
}
