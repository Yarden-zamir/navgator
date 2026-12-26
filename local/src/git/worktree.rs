//! Makes, switches and removes checkouts. Nothing here loses work: git runs
//! without force, and a removal first proves that all of it is elsewhere.

use super::{
    place::Settings,
    read::{look, Checkout, Found, Repo},
    run::{self, Failed, Git},
    want::Want,
};
use crate::files::paths;
use navgator_core::{
    item::ItemId,
    plugin::{Action, Cancel, Outcome, Values},
    problem::Problem,
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    thread,
};

/// Pull requests stay apart from branches, so that no fetch cleans them up.
const PULLS: &str = "refs/navgator/pull";

/// What a form means before anything happens.
pub struct Plan {
    pub want: Want,
    pub base: String,
    pub path: PathBuf,
    /// The branch has a checkout, and git allows one.
    pub open: Option<PathBuf>,
}

impl Plan {
    /// Reads only files. An error names its field.
    pub fn new(
        repo: &Repo,
        settings: &Settings,
        values: &Values,
    ) -> Result<Self, (&'static str, String)> {
        let text = |key: &str| values.get(key).map_or("", |value| value.trim());
        let want = Want::read(repo, text("branch")).map_err(|wrong| ("branch", wrong))?;
        let branch = want.branch();
        let open = open(repo, &branch).map_err(|error| ("branch", error))?;
        let path = match text("folder") {
            "" => settings.worktree(repo, &branch),
            text => paths::full(text).ok_or(("folder", "Start with / or ~/".to_string()))?,
        };
        if open.is_none() && path.symlink_metadata().is_ok() {
            let wrong = format!("{} is already there", paths::show(&path));
            return Err(("folder", wrong));
        }
        let base = match text("base") {
            "" => default_base(repo).unwrap_or_else(|| "HEAD".to_string()),
            base => base.to_string(),
        };
        Ok(Self {
            want,
            base,
            path,
            open,
        })
    }
}

fn open(repo: &Repo, branch: &str) -> Result<Option<PathBuf>, String> {
    let checkouts = repo.checkouts().map_err(|error| error.to_string())?;
    let mut open = checkouts
        .into_iter()
        .filter(|one| one.branch() == Some(branch));
    Ok(open.next().map(|one| one.path))
}

/// What a new branch starts from: the default branch as the remote has it.
pub fn default_base(repo: &Repo) -> Option<String> {
    let branch = repo.default_branch()?;
    if let Some(remote) = repo.remote_name() {
        if repo.has_ref(&format!("refs/remotes/{remote}/{branch}")) {
            return Some(format!("{remote}/{branch}"));
        }
    }
    repo.has_ref(&format!("refs/heads/{branch}"))
        .then_some(branch)
}

pub fn done(repo: &Repo, path: &Path, say: String) -> Outcome {
    Outcome {
        say,
        select: Some(ItemId::path(&path.to_string_lossy())),
        changed: vec![repo.root.to_string_lossy().into_owned()],
        then: None,
    }
}

/// Make a worktree, or find the one that has the branch.
pub fn add(
    repo: &Repo,
    settings: &Settings,
    values: &Values,
    cancel: &Cancel,
    say: &dyn Fn(&str),
) -> Result<Outcome, Problem> {
    let no = |wrong: String| Problem::new("No worktree").because(wrong);
    let mut plan = Plan::new(repo, settings, values).map_err(|(_, wrong)| no(wrong))?;
    let git = Git::at(&repo.common).until(cancel);
    if let (Some(path), Want::Pull { remote, number }) = (&plan.open, &plan.want) {
        // It can have new commits since it was opened.
        let state = fetch_pull(repo, remote, *number, &git, say)
            .and_then(|pull| bring_forward(repo, &plan.want.branch(), &pull, Some(path)));
        let what = match state {
            Ok(state) => state.say(),
            Err(problem) => problem.to_string(),
        };
        let text = format!("{} is already open. {what}", paths::show(path));
        return Ok(done(repo, path, text));
    }
    if let Some(path) = &plan.open {
        let text = format!(
            "{} is already open in {}",
            plan.want.branch(),
            paths::show(path)
        );
        return Ok(done(repo, path, text));
    }
    if matches!(plan.want, Want::New(_)) && repo.refs("refs/").is_empty() {
        return Err(no("The repo has no commit yet to start from".to_string()));
    }
    // Both ask the remote, so they go together.
    let (want, mut start) = thread::scope(|scope| {
        let want = scope.spawn(|| plan.want.clone().ask_the_remote(repo, &git));
        let start = fetch(repo, &plan, &git, say);
        (want.join().expect("no question panics"), start)
    });
    if want != plan.want {
        say("The remote has a branch with this name");
        plan.want = want;
        start = fetch(repo, &plan, &git, say);
    }
    let start = start?;
    if cancel.is_cancelled() {
        return Err(no("Stopped".to_string()));
    }
    let branch = plan.want.branch();
    let folder = paths::show(&plan.path);
    say(&format!("Making {folder}"));
    let made = make(repo, settings, &plan, start.as_deref(), say);
    // A hook can fail after git made the worktree, and a program can choose
    // another place. What is there now is what counts.
    let path = match (open(repo, &branch).map_err(no)?, made) {
        (Some(path), Ok(())) => path,
        (Some(path), Err(failed)) => {
            let text = format!("Made {}, but: {failed}", paths::show(&path));
            return Ok(done(repo, &path, text));
        }
        (None, Err(failed)) => {
            if let Some(start) = &start {
                forget_branch(repo, &branch, start);
            }
            return Err(explain(failed, &branch));
        }
        (None, Ok(())) => {
            return Err(no(format!(
                "{} ended well but made no worktree for {branch}",
                settings.run.first().map_or("git", String::as_str)
            )))
        }
    };
    follow(repo, &plan.want, &branch, say);
    let mut text = format!("{branch} is in {}", paths::show(&path));
    if let (Want::Pull { number, .. }, None) = (&plan.want, &start) {
        // The branch is from before.
        let new = format!("{PULLS}/{number}");
        if forward(repo, &branch, &Pull { new, old: None })? == Forward::Differs {
            text = format!("{text}. {}", Forward::Differs.say());
        }
    }
    Ok(done(repo, &path, text))
}

/// Get the commits. The result is where a new local branch starts; `None`
/// when the branch is here.
fn fetch(
    repo: &Repo,
    plan: &Plan,
    git: &Git,
    say: &dyn Fn(&str),
) -> Result<Option<String>, Problem> {
    match &plan.want {
        Want::Local(_) => Ok(None),
        Want::Remote { remote, branch } => {
            say(&format!("Fetching {branch}"));
            let to = format!("refs/remotes/{remote}/{branch}");
            let what = format!("+refs/heads/{branch}:{to}");
            match git.work(&["fetch", "--progress", remote, &what], say) {
                Err(failed) if failed.cancelled || !repo.has_ref(&to) => {
                    Err(failed.so(format!("Cannot get {branch} from {remote}")))
                }
                Err(_) => {
                    say("The remote does not answer. Using the last known state.");
                    Ok(Some(to))
                }
                Ok(_) => Ok(Some(to)),
            }
        }
        Want::Pull { remote, number } => {
            let pull = fetch_pull(repo, remote, *number, git, say)?;
            let branch = plan.want.branch();
            if !repo.has_ref(&format!("refs/heads/{branch}")) {
                return Ok(Some(pull.new));
            }
            // It is here from before. Nobody has it open, so it can move.
            bring_forward(repo, &branch, &pull, None)?;
            Ok(None)
        }
        Want::New(_) => {
            let there = plan.base.split_once('/').filter(|(remote, branch)| {
                repo.remote_names().any(|name| name == *remote)
                    && !repo.has_ref(&format!("refs/heads/{remote}/{branch}"))
            });
            let Some((remote, branch)) = there else {
                return Ok(Some(plan.base.clone()));
            };
            say(&format!("Fetching {branch}"));
            let to = format!("refs/remotes/{remote}/{branch}");
            let what = format!("+refs/heads/{branch}:{to}");
            if let Err(failed) = git.work(&["fetch", "--progress", remote, &what], say) {
                if failed.cancelled || !repo.has_ref(&to) {
                    return Err(failed.so(format!("Cannot get {branch} from {remote}")));
                }
                say("The remote does not answer. Using the last known state.");
            }
            Ok(Some(to))
        }
    }
}

/// The last version of a pull request, and the one that was here before.
struct Pull {
    new: String,
    old: Option<String>,
}

fn fetch_pull(
    repo: &Repo,
    remote: &str,
    number: u64,
    git: &Git,
    say: &dyn Fn(&str),
) -> Result<Pull, Problem> {
    say(&format!("Fetching pull request {number}"));
    let to = format!("{PULLS}/{number}");
    let old = git.read(&["rev-parse", "--verify", "--quiet", &to]);
    let from = match repo.remote() {
        Some(remote) => remote.pull_ref(number),
        None => format!("refs/pull/{number}/head"),
    };
    let what = format!("+{from}:{to}");
    git.work(&["fetch", "--progress", remote, &what], say)
        .map_err(|failed| failed.so(format!("Cannot get pull request {number}")))?;
    Ok(Pull {
        new: to,
        old: old.ok().map(|old| old.trim().to_string()),
    })
}

/// How a branch here stands to the pull request it came from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Forward {
    Same,
    /// It has nothing of its own, so it can follow.
    Behind,
    /// It has commits that the pull request does not have (any more).
    Differs,
}

impl Forward {
    fn say(self) -> String {
        match self {
            Self::Same => "It has the last version of the pull request",
            Self::Behind => "It follows the pull request to its last version",
            Self::Differs => {
                "It differs from the pull request, which has another version now. \
                 Your commits stay as they are"
            }
        }
        .to_string()
    }
}

fn forward(repo: &Repo, branch: &str, pull: &Pull) -> Result<Forward, Problem> {
    let count = |args: &[&str]| {
        let mut all = vec!["rev-list", "--count"];
        all.extend(args);
        let count = Git::at(&repo.common).read(&all);
        let count = count.map(|count| count.trim() != "0");
        count.map_err(|failed| failed.so(format!("Cannot compare {branch} with the pull request")))
    };
    let head = format!("refs/heads/{branch}");
    if !count(&[&pull.new, "--not", &head])? {
        // It has all of it, and maybe more that the user added.
        return Ok(Forward::Same);
    }
    // A pull request can start over with other commits. Those of its last
    // version are not the work of the user.
    let mut own = vec![head.as_str(), "--not", &pull.new];
    own.extend(pull.old.as_deref());
    Ok(if count(&own)? {
        Forward::Differs
    } else {
        Forward::Behind
    })
}

/// Move the branch to the new version when that loses nothing. `open` is its
/// checkout.
fn bring_forward(
    repo: &Repo,
    branch: &str,
    pull: &Pull,
    open: Option<&Path>,
) -> Result<Forward, Problem> {
    let state = forward(repo, branch, pull)?;
    if state != Forward::Behind {
        return Ok(state);
    }
    let title = format!("{branch} is still the old version of the pull request");
    let Some(path) = open else {
        let git = Git::at(&repo.common);
        let name = format!("refs/heads/{branch}");
        // With the old commit in the command, nothing gets lost in between.
        let moved = git
            .read(&["rev-parse", "--verify", &name])
            .and_then(|old| git.read(&["update-ref", &name, &pull.new, old.trim()]));
        moved.map_err(|failed| failed.so(title))?;
        return Ok(state);
    };
    let git = Git::at(path);
    let changes = git.read(&["status", "--porcelain", "-z"]);
    let changes = changes.map_err(|failed| failed.so(title.clone()))?;
    if !changes.is_empty() {
        return Err(Problem::new(title).because("Its files have changes"));
    }
    git.work(&["reset", "--keep", "--quiet", &pull.new], &|_| {})
        .map_err(|failed| failed.so(title))?;
    Ok(state)
}

fn make(
    repo: &Repo,
    settings: &Settings,
    plan: &Plan,
    start: Option<&str>,
    say: &dyn Fn(&str),
) -> Result<(), Failed> {
    let branch = plan.want.branch();
    let path = plan.path.to_string_lossy();
    let git = Git::at(&repo.common);
    if let Some((program, args)) = settings.run.split_first() {
        // The program knows branches and not where they come from.
        let base = match (&plan.want, start) {
            (Want::New(_), _) => plan.base.clone(),
            (_, Some(start)) => {
                git.read(&["branch", "--no-track", &branch, start])?;
                branch.clone()
            }
            (_, None) => branch.clone(),
        };
        let fill = |text: &String| {
            text.replace("{branch}", &branch)
                .replace("{base}", &base)
                .replace("{folder}", &path)
                .replace("{repo}", &repo.root.to_string_lossy())
        };
        let args = args.iter().map(fill).collect::<Vec<_>>();
        let program = paths::full(program).unwrap_or_else(|| PathBuf::from(program));
        let checkouts = repo.checkouts().unwrap_or_default();
        let folder = repo.best(&checkouts).map_or(&repo.common, |one| &one.path);
        return run::program(&program, &args, folder, say).map(|_| ());
    }
    let mut args = vec!["worktree", "add"];
    match start {
        // Following the base would make a push go to the base.
        Some(start) => args.extend(["--no-track", "-b", &branch, "--", &path, start]),
        None => args.extend(["--", &path, &branch]),
    }
    git.work(&args, say).map(|_| ())
}

/// Tell git where the branch comes from, so that pull and push work.
fn follow(repo: &Repo, want: &Want, branch: &str, say: &dyn Fn(&str)) {
    let (remote, merge) = match want {
        Want::Remote { remote, branch } => (remote, format!("refs/heads/{branch}")),
        Want::Pull { remote, number } => {
            let merge = repo.remote().map(|remote| remote.pull_ref(*number));
            (
                remote,
                merge.unwrap_or_else(|| format!("refs/pull/{number}/head")),
            )
        }
        Want::Local(_) | Want::New(_) => return,
    };
    if repo.upstream(branch).is_some() {
        return;
    }
    let git = Git::at(&repo.common);
    for (key, value) in [("remote", remote), ("merge", &merge)] {
        if let Err(failed) = git.read(&["config", &format!("branch.{branch}.{key}"), value]) {
            say(&format!("Git does not follow the remote branch: {failed}"));
        }
    }
}

/// Take back the branch of a worktree that did not come to be. With the
/// commit in the command, git keeps a branch that has anything of its own.
fn forget_branch(repo: &Repo, branch: &str, start: &str) {
    let git = Git::at(&repo.common);
    let commit = format!("{start}^{{commit}}");
    if let Ok(commit) = git.read(&["rev-parse", "--verify", "--quiet", &commit]) {
        // There may be no such branch, and the first error is the one to show.
        let name = format!("refs/heads/{branch}");
        let _ = git.read(&["update-ref", "-d", &name, commit.trim()]);
    }
}

fn explain(failed: Failed, branch: &str) -> Problem {
    let lost = failed.cause.contains("missing but already registered");
    let problem = failed.so(format!("Cannot make a worktree for {branch}"));
    if lost {
        problem.fix(prune_action())
    } else {
        problem
    }
}

pub fn prune_action() -> Action {
    Action {
        plugin: super::ID.to_string(),
        stay: true,
        ..Action::new("prune", "Forget worktrees without a folder", "\u{f12d}")
    }
}

pub fn prune(repo: &Repo) -> Result<Outcome, Problem> {
    let (_, lost) = repo
        .linked()
        .map_err(|error| Problem::new("Cannot read the worktrees").because(error))?;
    Git::at(&repo.common)
        .read(&["worktree", "prune"])
        .map_err(|failed| failed.so("Cannot clean up the worktrees"))?;
    let text = format!("Forgot {}", paths::count(lost.len(), "worktree"));
    Ok(done(repo, &repo.root, text))
}

/// Put another branch into a checkout that is there.
pub fn switch(
    repo: &Repo,
    checkout: &Checkout,
    text: &str,
    cancel: &Cancel,
    say: &dyn Fn(&str),
) -> Result<Outcome, Problem> {
    let no = |wrong: String| Problem::new("The branch stays").because(wrong);
    let git = Git::at(&repo.common).until(cancel);
    let want = Want::read(repo, text).map_err(no)?;
    let branch = want.branch();
    if let Some(path) = open(repo, &branch).map_err(no)? {
        let text = format!("{branch} is already open in {}", paths::show(&path));
        return Ok(done(repo, &path, text));
    }
    let plan = Plan {
        base: "HEAD".to_string(),
        want: want.ask_the_remote(repo, &git),
        path: checkout.path.clone(),
        open: None,
    };
    let start = fetch(repo, &plan, &git, say)?;
    if cancel.is_cancelled() {
        return Err(no("Stopped".to_string()));
    }
    say(&format!("Switching to {branch}"));
    let mut args = vec!["switch"];
    match start.as_deref() {
        Some(start) => args.extend(["--no-track", "-c", &branch, start]),
        None => args.push(&branch),
    }
    Git::at(&checkout.path)
        .work(&args, say)
        .map_err(|failed| failed.so(format!("Cannot switch to {branch}")))?;
    follow(repo, &plan.want, &branch, say);
    let name = super::read::name(&checkout.path);
    Ok(done(repo, &checkout.path, format!("{name} is on {branch}")))
}

/// In the values of a removal: the worktree that the user said yes to.
pub const WORKTREE: &str = "worktree";
/// The ignored files in it, one in each line, that the user agreed to delete.
const IGNORED: &str = "ignored";

/// Remove a worktree when nothing in it would be lost.
pub fn remove(path: &Path, values: &Values, say: &dyn Fn(&str)) -> Result<Outcome, Problem> {
    let name = paths::show(path);
    let keep = |cause: String| Problem::new(format!("{name} stays")).because(cause);
    // The names of ignored files are the same everywhere, so a yes for one
    // worktree must never count for another.
    let meant = values
        .get(WORKTREE)
        .map(|meant| paths::real(Path::new(meant)));
    let fine = values.get(IGNORED).map_or("", String::as_str);
    let other = meant
        .as_ref()
        .is_some_and(|meant| *meant != paths::real(path));
    if other || meant.is_none() && !fine.is_empty() {
        return Err(keep("You said yes to another worktree".to_string()));
    }
    let repo = match look(path) {
        Ok(Found::Worktree(repo)) => repo,
        Ok(Found::Repo(_)) => {
            return Err(keep(
                "It is the repo itself, not a worktree of it".to_string(),
            ))
        }
        Ok(Found::Nothing) => return Err(keep("It is not a git worktree".to_string())),
        Err(error) => return Err(keep(error.to_string())),
    };
    let real = paths::real(path);
    let (linked, _) = repo.linked().map_err(|error| keep(error.to_string()))?;
    let Some(checkout) = linked.into_iter().find(|one| one.path == real) else {
        return Err(keep("Its repo does not know it".to_string()));
    };
    let here = std::env::current_dir().map(|here| paths::real(&here));
    if here.is_ok_and(|here| here.starts_with(&real)) {
        return Err(keep("navgator runs in it".to_string()));
    }
    if let Some(reason) = &checkout.locked {
        let reason = reason.trim();
        let because = if reason.is_empty() {
            "without a reason"
        } else {
            reason
        };
        return Err(keep(format!("Someone locked it: {because}")));
    }
    let git = Git::at(&real);
    let ask = |args: &[&str]| {
        let title = format!("{name} stays, because git cannot say if it is safe");
        git.read(args).map_err(|failed| failed.so(title))
    };

    say("Looking for files that are only here");
    let status = ask(&[
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
        "--ignored=matching",
    ])?;
    let (mut changed, mut new, mut ignored) = (Vec::new(), Vec::new(), Vec::new());
    for line in status.split('\0').filter(|line| line.len() > 3) {
        let (sign, file) = line.split_at(3);
        match sign.trim() {
            "??" => new.push(file),
            // Deleting a link leaves what it leads to.
            "!!" if real.join(file).is_symlink() => {}
            "!!" => ignored.push(file),
            _ => changed.push(file),
        }
    }
    for (files, what) in [(&changed, "changes"), (&new, "new files")] {
        if !files.is_empty() {
            return Err(keep(format!(
                "It has {what} that no commit has: {}",
                some(files)
            )));
        }
    }

    let hidden = hidden_changes(&real, &checkout.gitdir).map_err(|failed| {
        failed.so(format!(
            "{name} stays, because git cannot say if it is safe"
        ))
    })?;
    if !hidden.is_empty() {
        let files = hidden.iter().map(String::as_str).collect::<Vec<_>>();
        return Err(keep(format!(
            "Git was told not to look at some files, and they have changes: {}",
            some(&files)
        )));
    }

    say("Looking for commits that are only here");
    let Some(branch) = checkout.branch() else {
        return Err(keep(
            "It has no branch, so nothing would lead to its commits".to_string(),
        ));
    };
    let pulls = format!("--glob={PULLS}/*");
    let count = ask(&["rev-list", "--count", "HEAD", "--not", "--remotes", &pulls])?;
    match count.trim().parse::<usize>() {
        Ok(0) => {}
        Ok(count) => {
            let commits = paths::count(count, "commit");
            return Err(keep(format!("{branch} has {commits} that no remote has")));
        }
        Err(_) => return Err(keep(format!("git counted {count:?} commits"))),
    }

    let agreed = fine.lines().collect::<Vec<_>>();
    if ignored.iter().any(|file| !agreed.contains(file)) {
        let all = ignored.join("\n");
        let action = Action {
            plugin: super::ID.to_string(),
            confirm: Some(format!("Delete {name} with these ignored files?\n{all}")),
            values: Values::from([
                (WORKTREE.to_string(), real.to_string_lossy().into_owned()),
                (IGNORED.to_string(), all),
            ]),
            ..Action::new("remove", "Delete the ignored files too", "\u{f1f8}")
        };
        let cause = format!(
            "Git ignores some files that are only here: {}",
            some(&ignored)
        );
        return Err(keep(cause).fix(action));
    }

    say(&format!("Removing {name}"));
    // Git looks for changes once more by itself.
    Git::at(&repo.common)
        .work(&["worktree", "remove", "--", &real.to_string_lossy()], say)
        .map_err(|failed| failed.so(format!("Cannot remove {name}")))?;
    let text = format!("Removed {name}. The branch {branch} is still there.");
    Ok(done(&repo, &repo.root, text))
}

/// Changed files that `git status` leaves out, because someone marked them
/// with `--skip-worktree` or `--assume-unchanged`.
fn hidden_changes(checkout: &Path, gitdir: &Path) -> Result<Vec<String>, Failed> {
    let list = Git::at(checkout).read(&["ls-files", "-v", "-z"])?;
    let marked = list
        .split('\0')
        .filter_map(|line| line.split_once(' '))
        // `S` is skipped, and a small letter is assumed to be unchanged.
        .filter(|(sign, _)| *sign == "S" || sign.chars().all(|ch| ch.is_ascii_lowercase()))
        .map(|(_, file)| file)
        // A sparse checkout marks what it does not put on the disk.
        .filter(|file| checkout.join(file).symlink_metadata().is_ok())
        .collect::<Vec<_>>();
    if marked.is_empty() {
        return Ok(Vec::new());
    }
    // Take the marks off in a copy of the index. Then git compares as always.
    let copy = Copy::of(&gitdir.join("index")).map_err(|error| Failed {
        cause: format!("Cannot copy the index: {error}"),
        cancelled: false,
    })?;
    let git = Git::at(checkout).with_index(&copy.0);
    for part in marked.chunks(500) {
        for mark in ["--no-skip-worktree", "--no-assume-unchanged"] {
            let mut args = vec!["update-index", mark, "--"];
            args.extend(part);
            git.read(&args)?;
        }
    }
    let changed = git.read(&["diff", "--name-only", "-z", "--no-ext-diff"])?;
    let names = changed.split('\0').filter(|name| !name.is_empty());
    Ok(names.map(str::to_string).collect())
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
        std::fs::copy(file, &copy.0)?;
        Ok(copy)
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        // It is only a copy, so a failure loses nothing.
        let _ = std::fs::remove_file(&self.0);
    }
}

fn some(files: &[&str]) -> String {
    let more = files.len().saturating_sub(4);
    let first = files[..files.len() - more].join(", ");
    match more {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

#[cfg(test)]
mod tests;
