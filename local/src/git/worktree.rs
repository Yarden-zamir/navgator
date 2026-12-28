//! Makes, switches and removes checkouts. Nothing here loses work: git runs
//! without force, and a removal first proves that all of it is elsewhere.

use super::{
    fetch, kept, only_here,
    place::Settings,
    read::{look, Checkout, Found, Lost, Repo},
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
    fs,
    path::{Path, PathBuf},
    thread,
};

/// Pull requests stay apart from branches, so that no fetch cleans them up.
const PULLS: &str = "refs/navgator/pull";
/// The version that the branch here had last. A fetch does not move it, only a
/// branch that follows does.
const FOLLOWED: &str = "refs/navgator/followed";

/// What a form means before anything happens.
pub struct Plan {
    pub want: Want,
    pub base: String,
    pub path: PathBuf,
    /// The branch has a checkout, and git allows one.
    pub open: Option<Checkout>,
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

fn open(repo: &Repo, branch: &str) -> Result<Option<Checkout>, String> {
    let checkouts = repo.checkouts().map_err(|error| error.to_string())?;
    let is_on = |one: &Checkout| one.branch().is_some_and(|have| repo.is_same(have, branch));
    // Git gives a branch to nobody else in the middle of a rebase either.
    let waits = |one: &Checkout| one.waiting().iter().any(|have| repo.is_same(have, branch));
    let mut open = checkouts.into_iter();
    Ok(open.find(|one| is_on(one) || waits(one)))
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
    if let (Some(open), Want::Pull { remote, number }) = (&plan.open, &plan.want) {
        let path = &open.path;
        // It can have new commits since it was opened.
        let state = fetch_pull(repo, remote, *number, &git, say)
            .and_then(|pull| bring_forward(repo, &plan.want.branch(), &pull, Some(open), cancel));
        if matches!(state, Ok(Forward::Same | Forward::Behind)) {
            followed(repo, *number);
        }
        let what = match state {
            Ok(state) => state.say(),
            Err(problem) => problem.to_string(),
        };
        let text = format!("{} is already open. {what}", paths::show(path));
        return Ok(done(repo, path, text));
    }
    if let Some(Checkout { path, .. }) = &plan.open {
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
        let start = get(repo, &plan, &git, cancel, say);
        (want.join().expect("no question panics"), start)
    });
    if want != plan.want {
        say("The remote has a branch with this name");
        plan.want = want;
        start = get(repo, &plan, &git, cancel, say);
    }
    let Got { start, note } = start?;
    let branch = plan.want.branch();
    let folder = paths::show(&plan.path);
    say(&format!("Making {folder}"));
    // From here on it runs to its end: half a worktree helps nobody.
    if cancel.is_cancelled() {
        return Err(no("Stopped".to_string()));
    }
    let name = format!("refs/heads/{branch}");
    let had = repo.has_ref(&name);
    let made = make(repo, settings, &plan, start.as_deref(), say);
    // A hook can fail after git made the worktree, and a program can choose
    // another place. What is there now is what counts.
    let there = open(repo, &branch).map_err(no)?.map(|one| one.path);
    let (path, mut text) = match (there, made) {
        (Some(path), Ok(())) => {
            let text = format!("{branch} is in {}", paths::show(&path));
            (path, text)
        }
        (Some(path), Err(failed)) => {
            let text = format!("Made {}, but: {failed}", paths::show(&path));
            (path, text)
        }
        (None, Err(failed)) => {
            // Someone else can make the same branch in this moment.
            let theirs = had || failed.cause.contains("already exists");
            if let Some(start) = start.as_ref().filter(|_| !theirs) {
                forget_branch(repo, &branch, start);
            }
            return Err(explain(repo, failed, &plan));
        }
        (None, Ok(())) => {
            return Err(no(format!(
                "{} ended well but made no worktree for {branch}",
                settings.run.first().map_or("git", String::as_str)
            )))
        }
    };
    follow(repo, &plan.want, &branch, say);
    if let Want::Pull { number, .. } = &plan.want {
        let new = format!("{PULLS}/{number}");
        // A branch from before can have commits of the user.
        match compare(repo, &branch, &Pull { new, old: None })?.state {
            Forward::Differs => text = format!("{text}. {}", Forward::Differs.say()),
            Forward::Same | Forward::Behind => followed(repo, *number),
        }
    }
    Ok(done(repo, &path, with(text, note)))
}

fn with(text: String, note: Option<String>) -> String {
    match note {
        Some(note) => format!("{text}. {note}"),
        None => text,
    }
}

/// What a fetch brought.
#[derive(Default)]
struct Got {
    /// Where a new local branch starts. `None` when the branch is here.
    start: Option<String>,
    /// What the user should know about a branch that is here.
    note: Option<String>,
}

impl Got {
    fn start(from: String) -> Self {
        Self {
            start: Some(from),
            note: None,
        }
    }
}

/// Get the commits.
fn get(
    repo: &Repo,
    plan: &Plan,
    git: &Git,
    cancel: &Cancel,
    say: &dyn Fn(&str),
) -> Result<Got, Problem> {
    match &plan.want {
        Want::Local(branch) => {
            let note = catch_up(repo, branch, git, cancel, say)?;
            Ok(Got { start: None, note })
        }
        Want::Remote { remote, branch } => {
            say(&format!("Fetching {branch}"));
            let to = format!("refs/remotes/{remote}/{branch}");
            let what = format!("+refs/heads/{branch}:{to}");
            match fetch::one(git, remote, &what, say) {
                Err(failed) if failed.cancelled || !repo.has_ref(&to) => {
                    Err(failed.so(format!("Cannot get {branch} from {remote}")))
                }
                Err(_) => {
                    say("The remote does not answer. Using the last known state.");
                    Ok(Got::start(to))
                }
                Ok(()) => Ok(Got::start(to)),
            }
        }
        Want::Pull { remote, number } => {
            let pull = fetch_pull(repo, remote, *number, git, say)?;
            let branch = plan.want.branch();
            if !repo.has_ref(&format!("refs/heads/{branch}")) {
                return Ok(Got::start(pull.new));
            }
            // It is here from before. Nobody has it open, so it can move.
            bring_forward(repo, &branch, &pull, None, cancel)?;
            Ok(Got::default())
        }
        Want::New(_) => {
            let there = plan.base.split_once('/').filter(|(remote, branch)| {
                repo.remote_names().any(|name| name == *remote)
                    && !repo.has_ref(&format!("refs/heads/{remote}/{branch}"))
            });
            let Some((remote, branch)) = there else {
                return Ok(Got::start(plan.base.clone()));
            };
            say(&format!("Fetching {branch}"));
            let to = format!("refs/remotes/{remote}/{branch}");
            let what = format!("+refs/heads/{branch}:{to}");
            if let Err(failed) = fetch::one(git, remote, &what, say) {
                if failed.cancelled || !repo.has_ref(&to) {
                    return Err(failed.so(format!("Cannot get {branch} from {remote}")));
                }
                say("The remote does not answer. Using the last known state.");
            }
            Ok(Got::start(to))
        }
    }
}

/// Bring a branch that nobody has open to where its remote has it now, when it
/// has nothing of its own. The result says what is worth to know.
fn catch_up(
    repo: &Repo,
    branch: &str,
    git: &Git,
    cancel: &Cancel,
    say: &dyn Fn(&str),
) -> Result<Option<String>, Problem> {
    // A branch that follows one with another name was only made from it.
    let Some((remote, _)) = repo.upstream(branch).filter(|(remote, there)| {
        *there == branch && repo.remote_names().any(|name| name == *remote)
    }) else {
        return Ok(None);
    };
    say(&format!("Fetching {branch}"));
    let name = format!("{remote}/{branch}");
    let to = format!("refs/remotes/{name}");
    let what = format!("+refs/heads/{branch}:{to}");
    let mut notes = Vec::new();
    match fetch::one(git, remote, &what, say) {
        Err(failed) if failed.cancelled => {
            return Err(failed.so(format!("Cannot get {branch} from {remote}")));
        }
        Err(failed) if failed.cause.contains("couldn't find remote ref") => {
            return Ok(Some(format!("{remote} has no {branch} any more")));
        }
        Err(_) => notes.push("The remote does not answer, so it can be old".to_string()),
        Ok(()) => {}
    }
    if repo.has_ref(&to) {
        // Without an old version: when the remote started over, the commits
        // from before can be nowhere but here.
        let new = Pull {
            new: to.clone(),
            old: None,
        };
        match bring_forward(repo, branch, &new, None, cancel) {
            Ok(Forward::Same) => {}
            Ok(Forward::Behind) => notes.push(format!("It follows {name} to its last version")),
            Ok(Forward::Differs) => {
                let range = format!("refs/heads/{branch}..{to}");
                let count = git.read(&["rev-list", "--count", &range]);
                let count = count.ok().and_then(|count| count.trim().parse().ok());
                let far = count.map_or("behind".to_string(), |count| {
                    format!("{} behind", paths::count(count, "commit"))
                });
                notes.push(format!(
                    "It is {far} {name} and stays there, because it has commits of its own"
                ));
            }
            Err(problem) => notes.push(problem.to_string()),
        }
    }
    Ok(Some(notes.join(". ")).filter(|notes| !notes.is_empty()))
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
    let known = |name: &str| git.read(&["rev-parse", "--verify", "--quiet", name]);
    let old = known(&format!("{FOLLOWED}/{number}")).or_else(|_| known(&to));
    let from = match repo.remote() {
        Some(remote) => remote.pull_ref(number),
        None => format!("refs/pull/{number}/head"),
    };
    let what = format!("+{from}:{to}");
    fetch::one(git, remote, &what, say)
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

/// The branch has nothing of an older version any more, or has this one.
fn followed(repo: &Repo, number: u64) {
    let (name, new) = (format!("{FOLLOWED}/{number}"), format!("{PULLS}/{number}"));
    // Without it, a later version that starts over counts as different, and
    // nothing is lost.
    let _ = Git::at(&repo.common).read(&["update-ref", &name, &new]);
}

/// How two commits stand to each other. The names can lead somewhere else a
/// moment later, and only what was compared may be replaced.
struct Compared {
    state: Forward,
    /// The commit of the branch here.
    here: String,
    /// The commit of the new version.
    new: String,
}

fn compare(repo: &Repo, branch: &str, pull: &Pull) -> Result<Compared, Problem> {
    let cannot =
        |failed: Failed| failed.so(format!("Cannot compare {branch} with its new version"));
    let id = |name: &str| {
        let name = format!("{name}^{{commit}}");
        let id = Git::at(&repo.common).read(&["rev-parse", "--verify", &name]);
        id.map(|id| id.trim().to_string()).map_err(cannot)
    };
    let here = id(&format!("refs/heads/{branch}"))?;
    let new = id(&pull.new)?;
    let count = |args: &[&str]| {
        let mut all = vec!["rev-list", "--count"];
        all.extend(args);
        let count = Git::at(&repo.common).read(&all);
        let count = count.map(|count| count.trim() != "0");
        count.map_err(cannot)
    };
    if !count(&[&new, "--not", &here])? {
        // It has all of it, and maybe more that the user added.
        let state = Forward::Same;
        return Ok(Compared { state, here, new });
    }
    // A pull request can start over with other commits. Those of its last
    // version are not the work of the user.
    let mut own = vec![here.as_str(), "--not", &new];
    own.extend(pull.old.as_deref());
    let state = if count(&own)? {
        Forward::Differs
    } else {
        Forward::Behind
    };
    Ok(Compared { state, here, new })
}

/// Move the branch to the new version when that loses nothing. `open` is its
/// checkout.
fn bring_forward(
    repo: &Repo,
    branch: &str,
    pull: &Pull,
    open: Option<&Checkout>,
    cancel: &Cancel,
) -> Result<Forward, Problem> {
    let compared = compare(repo, branch, pull)?;
    if compared.state == Forward::Behind {
        replace(repo, branch, &compared, open, cancel)?;
    }
    Ok(compared.state)
}

/// Move the branch from the commit that was compared to the new one.
fn replace(
    repo: &Repo,
    branch: &str,
    compared: &Compared,
    open: Option<&Checkout>,
    cancel: &Cancel,
) -> Result<(), Problem> {
    let new = compared.new.as_str();
    let title = format!("{branch} is still the old version");
    let Some(checkout) = open else {
        let git = Git::at(&repo.common);
        let name = format!("refs/heads/{branch}");
        let holder = repo.holder(branch);
        let holder = holder.map_err(|error| Problem::new(title.clone()).because(error))?;
        if let Some(folder) = holder {
            let cause = format!("The worktree {} has it", paths::show(&folder));
            return Err(Problem::new(title).because(cause));
        }
        // With the old commit in the command, nothing gets lost in between.
        let moved = git.read(&["update-ref", &name, new, &compared.here]);
        return moved.map(|_| ()).map_err(|failed| failed.so(title));
    };
    if checkout.branch().is_none_or(|on| !repo.is_same(on, branch)) {
        return Err(Problem::new(title).because("A rebase or a bisect goes on there"));
    }
    let git = Git::at(&checkout.path);
    let changes = git.read(&["status", "--porcelain", "-z"]);
    let changes = changes.map_err(|failed| failed.so(title.clone()))?;
    if !changes.is_empty() {
        return Err(Problem::new(title).because("Its files have changes"));
    }
    keep_files(checkout, new, cancel, &title)?;
    if cancel.is_cancelled() {
        return Err(Problem::new(title).because("Stopped"));
    }
    // `-B` has no such guard, so look right before it.
    let head = git.read(&["rev-parse", "--verify", "HEAD"]);
    let head = head.map_err(|failed| failed.so(title.clone()))?;
    if head.trim() != compared.here {
        return Err(Problem::new(title).because("Someone committed there just now"));
    }
    let args = [
        "checkout",
        "--quiet",
        "--no-overwrite-ignore",
        "--no-track",
        "-B",
        branch,
        new,
    ];
    git.work(&args, &|_| {})
        .map(|_| ())
        .map_err(|failed| failed.so(title))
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

fn explain(repo: &Repo, failed: Failed, plan: &Plan) -> Problem {
    let registered = failed.cause.contains("missing but already registered");
    let problem = failed.so(format!("Cannot make a worktree for {}", plan.want.branch()));
    // Forgetting the others would not make room for this one.
    let lost = repo.linked().map(|(_, lost)| lost).unwrap_or_default();
    let here = |one: &Lost| paths::real(&one.folder) == paths::real(&plan.path);
    if registered && lost.iter().any(here) {
        problem.fix(prune_action(lost.len()))
    } else {
        problem
    }
}

pub fn prune_action(lost: usize) -> Action {
    let lost = paths::count(lost, "worktree");
    Action {
        plugin: super::ID.to_string(),
        stay: true,
        confirm: Some(format!(
            "Forget {lost} without a folder? Commits stay, but what was only staged goes, and \
             a folder that you moved is no worktree any more."
        )),
        ..Action::new("prune", "Forget worktrees without a folder", "\u{f12d}")
    }
}

pub fn prune(repo: &Repo) -> Result<Outcome, Problem> {
    let title = "Cannot clean up the worktrees";
    let (_, lost) = repo
        .linked()
        .map_err(|error| Problem::new("Cannot read the worktrees").because(error))?;
    let count = lost.len();
    let gitdirs = lost.into_iter().map(|one| one.gitdir).collect::<Vec<_>>();
    let kept = kept::keep(repo, &gitdirs).map_err(|failed| failed.so(title))?;
    // `git worktree prune` does the same, but also for a disk that is away.
    for gitdir in &gitdirs {
        fs::remove_dir_all(gitdir).map_err(|error| Problem::new(title).because(error))?;
    }
    let mut text = format!("Forgot {}.", paths::count(count, "worktree"));
    if let Some(kept) = kept {
        text = format!("{text} {kept}");
    }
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
    if let Some(Checkout { path, .. }) = open(repo, &branch).map_err(no)? {
        let text = format!("{branch} is already open in {}", paths::show(&path));
        return Ok(done(repo, &path, text));
    }
    let plan = Plan {
        base: "HEAD".to_string(),
        want: want.ask_the_remote(repo, &git),
        path: checkout.path.clone(),
        open: None,
    };
    let Got { start, note } = get(repo, &plan, &git, cancel, say)?;
    say(&format!("Switching to {branch}"));
    let title = format!("Cannot switch to {branch}");
    let to = start.clone();
    let to = to.unwrap_or_else(|| format!("refs/heads/{branch}"));
    keep_files(checkout, &to, cancel, &title)?;
    if cancel.is_cancelled() {
        return Err(no("Stopped".to_string()));
    }
    let mut args = vec!["switch", "--no-overwrite-ignore"];
    match start.as_deref() {
        Some(start) => args.extend(["--no-track", "-c", &branch, start]),
        None => args.push(&branch),
    }
    let name = super::read::name(&checkout.path);
    let mut text = format!("{name} is on {branch}");
    if let Err(failed) = Git::at(&checkout.path).work(&args, say) {
        // A hook can fail after git switched. Where it is now counts.
        let there = open(repo, &branch).map_err(no)?;
        if there.is_none_or(|one| one.path != checkout.path) {
            return Err(failed.so(title));
        }
        text = format!("{text}, but: {failed}");
    }
    follow(repo, &plan.want, &branch, say);
    Ok(done(repo, &checkout.path, with(text, note)))
}

/// In the values of a removal: the worktree that the user said yes to.
pub const WORKTREE: &str = "worktree";
/// The ignored files in it, one in each line, that the user agreed to delete.
const IGNORED: &str = "ignored";

/// Remove a worktree when nothing in it would be lost.
pub fn remove(
    path: &Path,
    values: &Values,
    cancel: &Cancel,
    say: &dyn Fn(&str),
) -> Result<Outcome, Problem> {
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
    let unsure = format!("{name} stays, because git cannot say if it is safe");
    say("Looking for files that are only here");
    let only = only_here::all(&repo, &real, &checkout.gitdir, cancel)
        .map_err(|failed| failed.so(unsure.clone()))?;
    if !only.inside.is_empty() {
        let inside = only.inside.iter().map(|path| paths::show(path));
        let inside = inside.collect::<Vec<_>>();
        return Err(keep(format!(
            "Other worktrees or repos are inside: {}",
            some(&inside)
        )));
    }
    for (files, what) in [
        (&only.changed, "It has changes that no commit has"),
        (&only.new, "It has new files that no commit has"),
        (
            &only.hidden,
            "Git was told not to look at some files, and they have changes",
        ),
    ] {
        if !files.is_empty() {
            return Err(keep(format!("{what}: {}", some(files))));
        }
    }
    // A name can have a line break, and the yes has one name in each line.
    let one_line = |name: &String| name.replace('\\', "\\\\").replace('\n', "\\n");
    let ignored = only.ignored.iter().map(one_line).collect::<Vec<_>>();

    say("Looking for commits that are only here");
    let Some(branch) = checkout.branch() else {
        return Err(keep(
            "It has no branch, so nothing would lead to its commits".to_string(),
        ));
    };
    let pulls = format!("--glob={PULLS}/*");
    let old_pulls = format!("--glob={FOLLOWED}/*");
    let count = Git::at(&real)
        .until(cancel)
        .read(&[
            "rev-list",
            "--count",
            "HEAD",
            "--not",
            "--remotes",
            &pulls,
            &old_pulls,
        ])
        .map_err(|failed| failed.so(unsure))?;
    match count.trim().parse::<usize>() {
        Ok(0) => {}
        Ok(count) => {
            let commits = paths::count(count, "commit");
            return Err(keep(format!("{branch} has {commits} that no remote has")));
        }
        Err(_) => return Err(keep(format!("git counted {count:?} commits"))),
    }

    let agreed = fine.lines().collect::<Vec<_>>();
    if ignored.iter().any(|file| !agreed.contains(&file.as_str())) {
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
    // The next step cannot be undone, and it runs to its end.
    if cancel.is_cancelled() {
        return Err(keep("Stopped".to_string()));
    }
    let title = format!("{name} stays, because its commits cannot be kept");
    let kept = kept::keep(&repo, std::slice::from_ref(&checkout.gitdir))
        .map_err(|failed| failed.so(title))?;
    // Git looks for changes once more by itself.
    Git::at(&repo.common)
        .work(&["worktree", "remove", "--", &real.to_string_lossy()], say)
        .map_err(|failed| failed.so(format!("Cannot remove {name}")))?;
    let mut text = format!("Removed {name}. The branch {branch} is still there.");
    if let Some(kept) = kept {
        text = format!("{text} {kept}");
    }
    Ok(done(&repo, &repo.root, text))
}

/// Go to another commit only when no file is in the way that is only here.
fn keep_files(checkout: &Checkout, to: &str, cancel: &Cancel, title: &str) -> Result<(), Problem> {
    let lost = only_here::overwritten(&checkout.path, &checkout.gitdir, to, cancel)
        .map_err(|failed| failed.so(title))?;
    if lost.is_empty() {
        return Ok(());
    }
    let cause = format!(
        "It would overwrite files that are only here: {}",
        some(&lost)
    );
    Err(Problem::new(title).because(cause))
}

fn some(files: &[String]) -> String {
    let more = files.len().saturating_sub(4);
    let first = files[..files.len() - more].join(", ");
    match more {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

#[cfg(test)]
mod tests;
