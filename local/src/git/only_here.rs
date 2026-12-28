//! What a checkout has that exists nowhere else.
//!
//! Everything that removes a checkout or writes other files into it asks here
//! first. Git protects what it knows of; this also knows what git was told to
//! ignore, and the repos of others inside.

use super::{
    read::{Checkout, Repo},
    run::{go_on, Failed, Git, PART},
};
use navgator_core::plugin::Cancel;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Paths are relative to the checkout, except for `inside`.
#[derive(Debug, Default)]
pub struct OnlyHere {
    /// Other than in the last commit.
    pub changed: Vec<String>,
    pub new: Vec<String>,
    /// Changed, but someone told git not to look.
    pub hidden: Vec<String>,
    /// Files and folders that git ignores. A link is not among them, because
    /// what it leads to stays.
    pub ignored: Vec<String>,
    /// Worktrees and repos below the checkout, whoever they belong to.
    pub inside: Vec<PathBuf>,
}

/// Everything that goes when the folder goes.
pub fn all(repo: &Repo, checkout: &Checkout, cancel: &Cancel) -> Result<OnlyHere, Failed> {
    let folder = &checkout.path;
    let status = Git::at(folder).until(cancel).names(&[
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
        "--ignored=matching",
    ])?;
    let mut only = OnlyHere { hidden: hidden(checkout, cancel)?, ..OnlyHere::default() };
    for line in status.iter().filter(|line| line.len() > 3) {
        let (sign, file) = line.split_at(3);
        match sign.trim() {
            "??" => only.new.push(file.to_string()),
            "!!" if folder.join(file).is_symlink() => {}
            "!!" => only.ignored.push(file.to_string()),
            _ => only.changed.push(file.to_string()),
        }
    }
    let linked = repo.linked()?.0.into_iter().map(|one| one.path);
    only.inside = linked.filter(|path| path != folder && path.starts_with(folder)).collect();
    for file in only.new.iter().chain(&only.ignored) {
        repos_below(folder.join(file), &mut only.inside, cancel)?;
    }
    only.inside.sort();
    only.inside.dedup();
    Ok(only)
}

/// The files that get lost when the checkout goes to the commit `to`. Git
/// itself refuses for changes that it knows of, so they are not among them.
pub fn overwritten(checkout: &Checkout, to: &str, cancel: &Cancel) -> Result<Vec<String>, Failed> {
    let git = Git::at(&checkout.path).until(cancel);
    let to = format!("{to}^{{commit}}");
    let list = git.names(&["diff", "--name-status", "--no-renames", "-z", "HEAD", &to])?;
    let (mut added, mut touched, mut gone) = (Vec::new(), HashSet::new(), HashSet::new());
    for pair in list.chunks_exact(2) {
        let (sign, file) = (pair[0].as_str(), pair[1].as_str());
        if sign == "A" {
            added.push(file);
        } else {
            touched.insert(file);
        }
        if sign == "D" {
            gone.insert(file.to_lowercase());
        }
    }
    // A new name in another case is the same file on most Macs.
    added.retain(|file| !gone.contains(&file.to_lowercase()));
    let ways = added.iter().filter_map(|file| in_the_way(&checkout.path, file));
    let ways = ways.collect::<Vec<_>>();
    // What git tracks is not only here, also when a folder becomes a file.
    let mut lost = Vec::new();
    for part in ways.chunks(PART) {
        let mut args = vec!["--literal-pathspecs", "ls-files", "--others", "-z", "--"];
        args.extend(part.iter().map(String::as_str));
        lost.extend(git.names(&args)?);
    }
    let hidden = hidden(checkout, cancel)?.into_iter();
    lost.extend(hidden.filter(|file| touched.contains(file.as_str())));
    lost.sort();
    lost.dedup();
    Ok(lost)
}

/// What is on the disk where git wants to write the new `file`: the file, or
/// something else in the place of one of its folders.
fn in_the_way(checkout: &Path, file: &str) -> Option<String> {
    let mut at = PathBuf::new();
    let mut parts = Path::new(file).components().peekable();
    while let Some(part) = parts.next() {
        at.push(part);
        let info = checkout.join(&at).symlink_metadata().ok()?;
        if parts.peek().is_none() || !info.is_dir() {
            return Some(at.to_string_lossy().into_owned());
        }
    }
    None
}

/// Changed files that `git status` leaves out, because someone marked them
/// with `--skip-worktree` or `--assume-unchanged`.
fn hidden(checkout: &Checkout, cancel: &Cancel) -> Result<Vec<String>, Failed> {
    let git = Git::at(&checkout.path).until(cancel);
    let list = git.names(&["ls-files", "-v", "-z"])?;
    let marked = list
        .iter()
        .filter_map(|line| line.split_once(' '))
        // `S` is skipped, and a small letter is assumed to be unchanged.
        .filter(|(sign, _)| *sign == "S" || sign.chars().all(|ch| ch.is_ascii_lowercase()))
        .map(|(_, file)| file)
        // A sparse checkout marks what it does not put on the disk.
        .filter(|file| checkout.path.join(file).symlink_metadata().is_ok())
        .collect::<Vec<_>>();
    if marked.is_empty() {
        return Ok(Vec::new());
    }
    // Take the marks off in a copy of the index. Then git compares as always.
    let copy = Copy::of(&checkout.gitdir.join("index"))?;
    let git = git.with_index(&copy.0);
    for part in marked.chunks(PART) {
        for mark in ["--no-skip-worktree", "--no-assume-unchanged"] {
            git.set(&[&["update-index", mark, "--"], part].concat())?;
        }
    }
    git.names(&["diff", "--name-only", "-z", "--no-ext-diff"])
}

/// Every repo and worktree at or below `path`. A folder that nobody can read
/// is an error: nobody knows what is in it.
fn repos_below(path: PathBuf, found: &mut Vec<PathBuf>, cancel: &Cancel) -> Result<(), Failed> {
    let mut open = vec![path];
    while let Some(folder) = open.pop() {
        go_on(cancel)?;
        // A link leads out of the checkout, and what is there stays.
        if !folder.symlink_metadata().is_ok_and(|info| info.is_dir()) {
            continue;
        }
        let entries = fs::read_dir(&folder)?.collect::<Result<Vec<_>, _>>()?;
        let has = |name: &str| entries.iter().any(|entry| entry.file_name() == name);
        if has(".git") || has(".bare") || has("HEAD") && has("objects") && has("refs") {
            found.push(folder);
            continue;
        }
        for entry in entries {
            if entry.file_type()?.is_dir() {
                open.push(entry.path());
            }
        }
    }
    Ok(())
}

/// A copy of a file that goes with this value. It stands beside the original,
/// because an index can name another file next to it.
struct Copy(PathBuf);

impl Copy {
    fn of(file: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("navgator-index-{}-{number}", std::process::id());
        let copy = Self(file.with_file_name(name));
        fs::copy(file, &copy.0)?;
        Ok(copy)
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        // It is only a copy, so a failure loses nothing.
        let _ = fs::remove_file(&self.0);
    }
}
