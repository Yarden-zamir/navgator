//! Commits that only the log of a worktree leads to. Its log goes with the
//! worktree, so they get a name of their own first.

use super::{
    read::{is_id, Head, Repo},
    run::{Failed, Git},
};
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Where they are after that, each under its id.
pub const KEPT: &str = "refs/navgator/kept";
/// Ids in one command.
const PART: usize = 500;

/// Keep what nothing leads to without the git folders `going`. The result
/// says where it is, for the end of a message.
pub fn keep(repo: &Repo, going: &[PathBuf]) -> Result<Option<String>, Failed> {
    let mut mine = BTreeSet::new();
    for gitdir in going {
        if !repo.head(gitdir, gitdir).is_known() {
            return Err(Failed {
                cause: format!("Cannot read the HEAD in {}", gitdir.display()),
                cancelled: false,
            });
        }
        mine.extend(ids_of(repo, gitdir)?);
    }
    let mut others = HashSet::new();
    logs_below(&repo.common.join("logs"), &mut others)?;
    for other in entries(&repo.common.join("worktrees"))? {
        if !going.contains(&other) {
            others.extend(ids_of(repo, &other)?);
        }
    }
    mine.retain(|id| !others.contains(id));

    // What a branch, a tag or the log of another has below it is safe too.
    let git = Git::at(&repo.common);
    let mine = mine.into_iter().collect::<Vec<_>>();
    let mut only = Vec::new();
    for part in mine.chunks(PART) {
        // The other worktrees count by their logs, and `going` not at all.
        let mut args = vec!["rev-list", "--no-walk", "--ignore-missing"];
        args.extend(part.iter().map(String::as_str));
        let there = git.read(&args)?;
        let there = there.lines().collect::<Vec<_>>();
        if there.is_empty() {
            continue;
        }
        let mut args = vec!["rev-list", "--single-worktree", "--ignore-missing"];
        args.extend(&there);
        args.extend(["--not", "--all"]);
        let new = git.read(&args)?;
        let new = new.lines().collect::<HashSet<_>>();
        let there = there.into_iter().filter(|id| new.contains(id));
        only.extend(there.map(str::to_string));
    }
    let others = others.into_iter().collect::<Vec<_>>();
    for part in others.chunks(PART) {
        if only.is_empty() {
            return Ok(None);
        }
        let mut args = vec!["rev-list", "--ignore-missing"];
        args.extend(only.iter().map(String::as_str));
        args.push("--not");
        args.extend(part.iter().map(String::as_str));
        let new = git.read(&args)?;
        let new = new.lines().collect::<HashSet<_>>();
        only.retain(|id| new.contains(id.as_str()));
    }
    if only.is_empty() {
        return Ok(None);
    }

    // The last commit of a line leads to the ones before it.
    let mut args = vec!["rev-list", "--single-worktree", "--parents"];
    args.extend(only.iter().map(String::as_str));
    args.extend(["--not", "--all"]);
    let lines = git.read(&args)?;
    let parents = lines.lines().flat_map(|line| line.split(' ').skip(1));
    let parents = parents.collect::<HashSet<_>>();
    only.retain(|id| !parents.contains(id.as_str()));
    for id in &only {
        git.read(&["update-ref", &format!("{KEPT}/{id}"), id])?;
    }
    Ok(Some(match &only[..] {
        [id] => format!("A commit that no branch has is kept as {KEPT}/{id}."),
        _ => format!(
            "{} commits that no branch has are kept under {KEPT}/.",
            only.len()
        ),
    }))
}

/// Every commit that this worktree was on.
fn ids_of(repo: &Repo, gitdir: &Path) -> Result<HashSet<String>, Failed> {
    let mut ids = HashSet::new();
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

fn logs_below(folder: &Path, ids: &mut HashSet<String>) -> Result<(), Failed> {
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
fn read_log(file: &Path, ids: &mut HashSet<String>) -> Result<(), Failed> {
    let text = match fs::read(file) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(failed(file, &error)),
    };
    for line in String::from_utf8_lossy(&text).lines() {
        let two = line.split(' ').take(2).filter(|id| is_id(id));
        ids.extend(two.map(str::to_string));
    }
    Ok(())
}

fn entries(folder: &Path) -> Result<Vec<PathBuf>, Failed> {
    match fs::read_dir(folder) {
        Ok(entries) => entries
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<_, _>>()
            .map_err(|error| failed(folder, &error)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(failed(folder, &error)),
    }
}

fn failed(path: &Path, error: &std::io::Error) -> Failed {
    Failed {
        cause: format!("Cannot read {}: {error}", path.display()),
        cancelled: false,
    }
}
