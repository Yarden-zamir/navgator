//! Commits that only the log of a worktree leads to. Its log goes with the
//! worktree, so they get a name of their own first.

use super::{
    read::{self, is_id, Head, Repo},
    run::{Failed, Git, PART},
};
use std::{
    collections::BTreeSet,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Where they are after that, each under its id.
pub const KEPT: &str = "refs/navgator/kept";

type Ids = BTreeSet<String>;

/// Keep what nothing leads to without the git folders `going`. The result
/// says where it is, for the end of a message.
pub fn keep(repo: &Repo, going: &[PathBuf]) -> Result<Option<String>, Failed> {
    let (mut mine, mut others) = (Ids::new(), Ids::new());
    for gitdir in going {
        if !repo.head(gitdir, gitdir).is_known() {
            return Err(format!("Cannot read the HEAD in {}", gitdir.display()).into());
        }
        mine.extend(ids_of(repo, gitdir)?);
    }
    logs_below(&repo.common.join("logs"), &mut others)?;
    for other in entries(&repo.common.join("worktrees"))? {
        if !going.contains(&other) {
            others.extend(ids_of(repo, &other)?);
        }
    }

    let git = Git::at(&repo.common);
    let list = |args: &[&[&str]]| -> Result<Ids, Failed> {
        let ids = git.read(&[&["rev-list"][..], &args.concat()].concat())?;
        Ok(ids.lines().map(str::to_string).collect())
    };
    // What a branch, a tag or the log of another has below it is safe too. The
    // other worktrees count by their logs, and `going` not at all.
    let mut only = Ids::new();
    for part in texts(mine.difference(&others)).chunks(PART) {
        let there = list(&[&["--no-walk", "--ignore-missing"], part])?;
        if !there.is_empty() {
            let args = ["--single-worktree", "--ignore-missing"];
            let new = list(&[&args, &texts(&there), &["--not", "--all"]])?;
            only.extend(there.intersection(&new).cloned());
        }
    }
    for part in texts(&others).chunks(PART) {
        if only.is_empty() {
            break;
        }
        let new = list(&[&["--ignore-missing"], &texts(&only), &["--not"], part])?;
        only.retain(|id| new.contains(id));
    }
    if only.is_empty() {
        return Ok(None);
    }

    // The last commit of a line leads to the ones before it.
    let args = ["rev-list", "--single-worktree", "--parents"];
    let lines = git.read(&[&args[..], &texts(&only), &["--not", "--all"]].concat())?;
    for parent in lines.lines().flat_map(|line| line.split(' ').skip(1)) {
        only.remove(parent);
    }
    for id in &only {
        git.set(&["update-ref", &format!("{KEPT}/{id}"), id])?;
    }
    Ok(Some(match &texts(&only)[..] {
        [id] => format!("A commit that no branch has is kept as {KEPT}/{id}."),
        all => format!("{} commits that no branch has are kept under {KEPT}/.", all.len()),
    }))
}

fn texts<'a>(ids: impl IntoIterator<Item = &'a String>) -> Vec<&'a str> {
    ids.into_iter().map(String::as_str).collect()
}

/// Every commit that this worktree was on.
fn ids_of(repo: &Repo, gitdir: &Path) -> Result<Ids, Failed> {
    let mut ids = Ids::new();
    if repo.uses_reftable() {
        // It has no files to read, and other logs then count for nothing.
        // That keeps more than it must, and never less.
        let log = Git::at(gitdir).read(&["log", "--walk-reflogs", "--format=%H", "HEAD"])?;
        ids.extend(log.lines().map(str::to_string));
    } else {
        read_log(&gitdir.join("logs/HEAD"), &mut ids)?;
    }
    if let Head::Detached(id) = repo.head(gitdir, gitdir) {
        ids.extend(Some(id).filter(|id| is_id(id)));
    }
    Ok(ids)
}

fn logs_below(folder: &Path, ids: &mut Ids) -> Result<(), Failed> {
    for path in entries(folder)? {
        if path.is_dir() {
            logs_below(&path, ids)?;
        } else {
            read_log(&path, ids)?;
        }
    }
    Ok(())
}

/// Each line starts with the commit before and the commit after.
fn read_log(file: &Path, ids: &mut Ids) -> Result<(), Failed> {
    let text = match fs::read(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        text => text.map_err(|error| cannot_read(file, &error))?,
    };
    for line in String::from_utf8_lossy(&text).lines() {
        let two = line.split(' ').take(2).filter(|id| is_id(id));
        ids.extend(two.map(str::to_string));
    }
    Ok(())
}

fn entries(folder: &Path) -> Result<Vec<PathBuf>, Failed> {
    read::entries(folder).map_err(|error| cannot_read(folder, &error))
}

fn cannot_read(path: &Path, error: &std::io::Error) -> Failed {
    format!("Cannot read {}: {error}", path.display()).into()
}
