//! Repos that are new on this disk.

// spec: docs/specs/checkouts.md

use super::{
    place::{NewLayout, Settings},
    read::{branch_ref, name, Repo},
    remote::Remote,
    run::{Failed, Git},
    scratch::Scratch,
    worktree::done,
};
use crate::paths;
use navgator_core::{
    item::Item,
    plugin::{typed, Cancel, Outcome, Values},
    problem::Problem,
};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

/// The address that git gets, and the owner and name in it.
struct Address {
    url: String,
    owner: Option<String>,
    name: String,
}

impl Address {
    /// `acorn/tidepool` is on GitHub; everything else is what git takes.
    fn read(text: &str) -> Result<Self, String> {
        let text = text.trim().trim_end_matches('/');
        if text.is_empty() {
            return Err("Give an address, or owner/name on GitHub".to_string());
        }
        if text.starts_with('-') {
            return Err("An address cannot start with a dash".to_string());
        }
        let is_name = |part: &str| {
            !part.is_empty()
                && part.chars().all(|ch| ch.is_ascii_alphanumeric() || "-_.".contains(ch))
        };
        let on_github = |owner: &str, name: &str| format!("https://github.com/{owner}/{name}");
        let url = match (text.split_once('/'), paths::full(text)) {
            (Some((owner, name)), _)
                if is_name(owner) && is_name(name) && !owner.starts_with('.') =>
            {
                on_github(owner, name)
            }
            (_, Some(path)) => path.to_string_lossy().into_owned(),
            _ => text.to_string(),
        };
        let Some(remote) = Remote::parse(&url) else {
            let name = url.rsplit('/').next().unwrap_or_default();
            let name = name.trim_end_matches(".git").to_string();
            if !url.starts_with('/') && !url.starts_with("file://") || name.is_empty() {
                return Err("This is no address of a repo".to_string());
            }
            return Ok(Self { url, owner: None, name });
        };
        // The page of a file or a pull request leads to its repo.
        if let ("github.com", [owner, name, _, ..]) =
            (remote.host.as_str(), &remote.path.split('/').collect::<Vec<_>>()[..])
        {
            let (url, owner) = (on_github(owner, name), Some((*owner).to_string()));
            return Ok(Self { url, owner, name: (*name).to_string() });
        }
        let owner = remote.owner().map(str::to_string);
        Ok(Self { owner, name: remote.name().to_string(), url })
    }
}

/// The folder that a form leads to. An error names its field.
pub fn target(
    settings: &Settings,
    near: Option<&Item>,
    action: &str,
    values: &Values,
) -> Result<PathBuf, (&'static str, String)> {
    let field = if action == "clone" { "url" } else { "name" };
    let wrong = |text: &str| (field, text.to_string());
    let (owner, name) = if action == "clone" {
        let address = Address::read(typed(values, "url")).map_err(|text| wrong(&text))?;
        (address.owner, address.name)
    } else {
        let name = typed(values, "name");
        if name.is_empty() {
            return Err(wrong("Give it a name"));
        }
        if name.contains(['/', ':']) || name.starts_with('.') && name != ".github" {
            return Err(wrong("A name has no slash and starts with no dot"));
        }
        (None, name.to_string())
    };
    let path = match typed(values, "inside") {
        "" => settings.repo(near, owner.as_deref(), &name).ok_or("Say which folder it goes into"),
        inside => paths::full(inside).map(|path| path.join(name)).ok_or("Start with / or ~/"),
    };
    let path = path.map_err(|text| ("inside", text.to_string()))?;
    match path.symlink_metadata() {
        Ok(_) => Err(wrong(&already(&path))),
        Err(_) => Ok(path),
    }
}

fn already(path: &Path) -> String {
    format!("{} is already there", paths::show(path))
}

fn layout(settings: &Settings, values: &Values) -> NewLayout {
    match typed(values, "layout") {
        "bare" => NewLayout::Bare,
        "clone" => NewLayout::Clone,
        _ => settings.layout,
    }
}

/// In the name of a folder that is not finished. The list leaves them out.
pub const UNFINISHED: &str = ".navgator-new-";

/// Fill a hidden folder beside `path`, and give it its name at the end. So
/// there is a whole repo or none, also when the Mac loses its power.
fn fill(path: &Path, work: impl FnOnce(&Path) -> Result<(), Failed>) -> Result<PathBuf, Failed> {
    let (Some(parent), Some(file)) = (path.parent(), path.file_name()) else {
        return Err(format!("{} is no name for it", paths::show(path)).into());
    };
    fs::create_dir_all(parent)?;
    let parent = paths::real(parent);
    clean_up(&parent);
    let path = parent.join(file);
    let new = Scratch::beside(&path, &format!(".{}{UNFINISHED}", name(&path)));
    fs::create_dir(&new.0)?;
    work(&new.0)?;
    if path.symlink_metadata().is_ok() {
        return Err(already(&path).into());
    }
    fs::rename(&new.0, &path).map_err(|error| match error.kind() {
        ErrorKind::DirectoryNotEmpty | ErrorKind::NotADirectory => already(&path).into(),
        _ => Failed::from(error),
    })?;
    Ok(path)
}

/// Throw away what an earlier run could not finish. Only a folder with our
/// name counts, and only when the program that made it is gone.
fn clean_up(parent: &Path) {
    // The process that made it.
    let maker = |name: &str| {
        let (_, rest) = name.strip_prefix('.')?.split_once(UNFINISHED)?;
        rest.split_once('-')?.0.parse::<i32>().ok().filter(|maker| *maker > 0)
    };
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        let Some(maker) = maker(&entry.file_name().to_string_lossy()) else {
            continue;
        };
        // SAFETY: signal 0 only asks whether the process is there.
        let gone = unsafe { libc::kill(maker, 0) } != 0
            && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if gone {
            // What stays is hidden, and the next run tries again.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Git writes full paths between a repo and its worktrees. Correct them after
/// the folder got its name.
fn reconnect(path: &Path) -> Result<(), Problem> {
    let bare = path.join(".bare");
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    let trees = entries.map(|entry| entry.path()).filter(|path| path.join(".git").is_file());
    let trees = trees.map(|path| path.to_string_lossy().into_owned()).collect::<Vec<_>>();
    if !bare.is_dir() || trees.is_empty() {
        return Ok(());
    }
    let mut args = vec!["worktree", "repair"];
    args.extend(trees.iter().map(String::as_str));
    let title = || format!("The worktrees in {} need a repair", paths::show(path));
    Git::at(&bare).set(&args).map_err(|failed| failed.so(title()))
}

pub fn clone(
    settings: &Settings,
    near: Option<&Item>,
    values: &Values,
    cancel: &Cancel,
    say: &dyn Fn(&str),
) -> Result<Outcome, Problem> {
    let no = |wrong: String| Problem::new("Nothing cloned").because(wrong);
    let path = target(settings, near, "clone", values).map_err(|(_, wrong)| no(wrong))?;
    let Address { url, name, .. } = Address::read(typed(values, "url")).map_err(no)?;
    say(&format!("Cloning into {}", paths::show(&path)));
    let made = fill(&path, |path| {
        let git = Git::at(path).until(cancel);
        if layout(settings, values) == NewLayout::Clone {
            return git.work(&["clone", "--progress", "--", &url, "."], say);
        }
        // One connection brings all of it, so it comes as a whole or not.
        let apart = ["--no-checkout", "--separate-git-dir=.bare", "--origin=origin"];
        git.work(&[&["clone", "--progress"], &apart[..], &["--", &url, "."]].concat(), say)?;
        fs::remove_file(path.join(".git"))?;
        let bare = path.join(".bare");
        let git = Git::at(&bare).until(cancel);
        git.set(&["config", "core.bare", "true"])?;
        first_worktree(&git, say)
    });
    let made = made.map_err(|failed| failed.so(format!("Cannot clone {name}")))?;
    finish(&made, "Cloned into")
}

pub fn create(
    settings: &Settings,
    near: Option<&Item>,
    values: &Values,
    say: &dyn Fn(&str),
) -> Result<Outcome, Problem> {
    let no = |(_, wrong): (&str, String)| Problem::new("No new repo").because(wrong);
    let path = target(settings, near, "new", values).map_err(no)?;
    say(&format!("Making {}", paths::show(&path)));
    let made = fill(&path, |path| {
        let git = Git::at(path);
        // What the user calls the first branch.
        let branch = git.line(&["config", "init.defaultBranch"]).unwrap_or_default();
        let branch = if branch.is_empty() { "main" } else { &branch };
        if layout(settings, values) == NewLayout::Clone {
            return git.set(&["init", "-b", branch]);
        }
        git.set(&["init", "--bare", "-b", branch, ".bare"])?;
        first_worktree(&Git::at(&path.join(".bare")), say)
    });
    let made = made.map_err(|failed| failed.so("Cannot make the repo"))?;
    finish(&made, "Made")
}

/// Beside `.bare`, on the default branch. The HEAD of a remote can name a branch
/// that is not there. Without any branch it has no commit, so that work can begin.
fn first_worktree(git: &Git, say: &dyn Fn(&str)) -> Result<(), Failed> {
    let list = ["for-each-ref", "--format=%(refname:lstrip=3)", "refs/remotes/origin/"];
    let list = git.read(&list)?;
    let names = list.lines().filter(|name| *name != "HEAD").collect::<Vec<_>>();
    let head = git.line(&["symbolic-ref", "--short", "HEAD"]).unwrap_or_default();
    let usual = [&*head, "main", "master"].into_iter().find(|name| names.contains(name));
    let branch = usual.or(names.first().copied()).unwrap_or(&head);
    git.set(&["symbolic-ref", "HEAD", &branch_ref(branch)])?;
    let (folder, start) = (format!("../{}", branch.replace('/', "-")), format!("origin/{branch}"));
    let args = if names.is_empty() {
        vec!["--orphan", "-b", branch, "--", &folder]
    } else if git.commit(&branch_ref(branch)).is_ok() {
        vec!["--", &folder, branch]
    } else {
        vec!["--track", "-b", branch, "--", &folder, &start]
    };
    git.work(&[&["worktree", "add"], &args[..]].concat(), say)
}

fn finish(path: &Path, what: &str) -> Result<Outcome, Problem> {
    reconnect(path)?;
    let shown = paths::show(path);
    match Repo::around(path) {
        Ok(Some(repo)) => Ok(done(&repo, path, format!("{what} {shown}"))),
        _ => Err(Problem::new("Git said yes, but there is no repo").because(shown)),
    }
}
