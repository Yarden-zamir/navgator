//! Makes, switches and removes checkouts. Nothing here loses work: git runs
//! without force, and a removal first proves that all of it is elsewhere.

use super::{
    fetch, kept, only_here,
    place::Settings,
    read::{branch_ref, look, remote_ref, Checkout, Found, Repo},
    run::{self, go_on, Failed, Git},
    text,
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
    want: Want,
    base: String,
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
        let want = Want::read(repo, text(values, "branch")).map_err(|wrong| ("branch", wrong))?;
        let branch = want.branch();
        let open = open(repo, &branch).map_err(|failed| ("branch", failed.cause))?;
        let path = match text(values, "folder") {
            "" => settings.worktree(repo, &branch),
            text => paths::full(text).ok_or(("folder", "Start with / or ~/".to_string()))?,
        };
        if open.is_none() && path.symlink_metadata().is_ok() {
            return Err(("folder", format!("{} is already there", paths::show(&path))));
        }
        let base = match text(values, "base") {
            "" => default_base(repo).unwrap_or_else(|| "HEAD".to_string()),
            base => base.to_string(),
        };
        Ok(Self { want, base, path, open })
    }
}

fn open(repo: &Repo, branch: &str) -> Result<Option<Checkout>, Failed> {
    let mut checkouts = repo.checkouts()?.into_iter();
    Ok(checkouts.find(|one| repo.holds(&one.gitdir, &one.head, branch)))
}

/// What a new branch starts from: the default branch as the remote has it.
pub fn default_base(repo: &Repo) -> Option<String> {
    let branch = repo.default_branch()?;
    let there = repo.remote_name().filter(|remote| repo.has_ref(&remote_ref(remote, &branch)));
    match there {
        Some(remote) => Some(format!("{remote}/{branch}")),
        None => repo.has_branch(&branch).then_some(branch),
    }
}

pub fn done(repo: &Repo, path: &Path, say: String) -> Outcome {
    let id = ItemId::path(&path.to_string_lossy());
    Outcome::say(say).select(id).changed([repo.root.to_string_lossy().into_owned()])
}

/// `more` is for what is not always so.
fn with(text: String, between: &str, more: Option<String>) -> String {
    match more {
        Some(more) => format!("{text}{between}{more}"),
        None => text,
    }
}

/// One action on a repo while it runs.
pub struct Work<'a> {
    pub repo: &'a Repo,
    pub cancel: &'a Cancel,
    /// Hears what happens.
    pub say: &'a dyn Fn(&str),
}

/// What a fetch brought.
#[derive(Default)]
struct Got {
    /// Where a new local branch starts. `None` when the branch is here.
    start: Option<String>,
    /// What the user should know about a branch that is here.
    notes: Option<String>,
}

/// The last version of a pull request, and the one that was here before.
struct Pull {
    new: String,
    old: Option<String>,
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
    fn say(self) -> &'static str {
        match self {
            Self::Same => "It has the last version of the pull request",
            Self::Behind => "It follows the pull request to its last version",
            Self::Differs => {
                "It differs from the pull request, which has another version now. \
                 Your commits stay as they are"
            }
        }
    }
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

impl Work<'_> {
    /// Git in the shared folder. It ends when the user presses Stop.
    fn git(&self) -> Git<'_> {
        self.last_step().until(self.cancel)
    }

    /// Git for a step that runs to its end: half of it helps nobody.
    fn last_step(&self) -> Git<'_> {
        Git::at(&self.repo.common)
    }

    /// Make a worktree, or find the one that has the branch.
    pub fn add(&self, settings: &Settings, values: &Values) -> Result<Outcome, Problem> {
        let repo = self.repo;
        let no = |failed: Failed| failed.so("No worktree");
        let mut plan = Plan::new(repo, settings, values).map_err(|(_, wrong)| no(wrong.into()))?;
        let branch = plan.want.branch();
        if let Some(open) = &plan.open {
            let path = paths::show(&open.path);
            let text = match &plan.want {
                // It can have new commits since it was opened.
                Want::Pull { remote, number } => {
                    let news = self.renew(remote, *number, &branch, open);
                    let news = news.unwrap_or_else(|problem| problem.to_string());
                    format!("{path} is already open. {news}")
                }
                _ => format!("{branch} is already open in {path}"),
            };
            return Ok(done(repo, &open.path, text));
        }
        if matches!(plan.want, Want::New(_)) && repo.refs("refs/").is_empty() {
            return Err(no("The repo has no commit yet to start from".into()));
        }
        // Both ask the remote, so they go together.
        let git = self.git();
        let (want, mut got) = thread::scope(|scope| {
            let want = scope.spawn(|| plan.want.clone().ask_the_remote(repo, &git));
            let got = self.get(&plan.want, &plan.base);
            (want.join().expect("no question panics"), got)
        });
        if want != plan.want {
            (self.say)("The remote has a branch with this name");
            plan.want = want;
            got = self.get(&plan.want, &plan.base);
        }
        let Got { start, notes } = got?;
        (self.say)(&format!("Making {}", paths::show(&plan.path)));
        go_on(self.cancel).map_err(no)?;
        let had = repo.has_branch(&branch);
        let made = self.make(settings, &plan, start.as_deref());
        // A hook can fail after git made the worktree, and a program can choose
        // another place. What is there now is what counts.
        let there = open(repo, &branch).map_err(no)?.map(|one| one.path);
        let (path, mut text) = match (there, made) {
            (Some(path), Ok(())) => {
                let text = format!("{branch} is in {}", paths::show(&path));
                (path, text)
            }
            (Some(path), Err(failed)) => {
                let text = format!("Made {}, but: {}", paths::show(&path), failed.cause);
                (path, text)
            }
            (None, Err(failed)) => {
                // Someone else can make the same branch in this moment.
                let theirs = had || failed.cause.contains("already exists");
                if let Some(start) = start.filter(|_| !theirs) {
                    self.forget_branch(&branch, &start);
                }
                return Err(explain(repo, failed, &plan));
            }
            (None, Ok(())) => {
                let program = settings.run.first().map_or("git", String::as_str);
                let cause = format!("{program} ended well but made no worktree for {branch}");
                return Err(no(cause.into()));
            }
        };
        self.follow(&plan.want, &branch);
        if let Want::Pull { number, .. } = plan.want {
            let new = format!("{PULLS}/{number}");
            // A branch from before can have commits of the user.
            match self.compare(&branch, &Pull { new, old: None })?.state {
                Forward::Differs => text = format!("{text}. {}", Forward::Differs.say()),
                Forward::Same | Forward::Behind => self.followed(number),
            }
        }
        Ok(done(repo, &path, with(text, ". ", notes)))
    }

    /// Put another branch into a checkout that is there.
    pub fn switch(&self, checkout: &Checkout, text: &str) -> Result<Outcome, Problem> {
        let repo = self.repo;
        let no = |failed: Failed| failed.so("The branch stays");
        let want = Want::read(repo, text).map_err(|wrong| no(wrong.into()))?;
        let branch = want.branch();
        if let Some(Checkout { path, .. }) = open(repo, &branch).map_err(no)? {
            let text = format!("{branch} is already open in {}", paths::show(&path));
            return Ok(done(repo, &path, text));
        }
        let want = want.ask_the_remote(repo, &self.git());
        let Got { start, notes } = self.get(&want, "HEAD")?;
        (self.say)(&format!("Switching to {branch}"));
        let title = format!("Cannot switch to {branch}");
        let to = start.clone().unwrap_or_else(|| branch_ref(&branch));
        self.keep_files(checkout, &to).map_err(|failed| failed.so(&title))?;
        go_on(self.cancel).map_err(no)?;
        let mut args = vec!["switch", "--no-overwrite-ignore"];
        match start.as_deref() {
            Some(start) => args.extend(["--no-track", "-c", &branch, start]),
            None => args.push(&branch),
        }
        let mut text = format!("{} is on {branch}", super::read::name(&checkout.path));
        if let Err(failed) = Git::at(&checkout.path).work(&args, self.say) {
            // A hook can fail after git switched. Where it is now counts.
            let there = open(repo, &branch).map_err(no)?;
            if there.is_none_or(|one| one.path != checkout.path) {
                return Err(failed.so(title));
            }
            text = format!("{text}, but: {}", failed.cause);
        }
        self.follow(&want, &branch);
        Ok(done(repo, &checkout.path, with(text, ". ", notes)))
    }

    /// Get the commits. A new branch starts at `base`.
    fn get(&self, want: &Want, base: &str) -> Result<Got, Problem> {
        let repo = self.repo;
        let start = match want {
            Want::Local(branch) => {
                return Ok(Got { start: None, notes: self.catch_up(branch)? });
            }
            Want::Remote { remote, branch } => self.latest(remote, branch)?,
            Want::Pull { remote, number } => {
                let pull = self.fetch_pull(remote, *number)?;
                let branch = want.branch();
                if repo.has_branch(&branch) {
                    // It is here from before. Nobody has it open, so it can move.
                    self.bring_forward(&branch, &pull, None)?;
                    return Ok(Got::default());
                }
                pull.new
            }
            Want::New(_) => match base.split_once('/') {
                Some((remote, branch))
                    if repo.remote_names().any(|name| name == remote) && !repo.has_branch(base) =>
                {
                    self.latest(remote, branch)?
                }
                _ => base.to_string(),
            },
        };
        Ok(Got { start: Some(start), notes: None })
    }

    /// Fetch one branch. The result is its name here.
    fn fetch_branch(&self, remote: &str, branch: &str) -> (String, Result<(), Failed>) {
        (self.say)(&format!("Fetching {branch}"));
        let to = remote_ref(remote, branch);
        let what = format!("+refs/heads/{branch}:{to}");
        let fetched = fetch::one(&self.git(), remote, &what, self.say);
        (to, fetched)
    }

    /// A branch of a remote as it is now, or as it was when nobody answers.
    fn latest(&self, remote: &str, branch: &str) -> Result<String, Problem> {
        let (to, fetched) = self.fetch_branch(remote, branch);
        if let Err(failed) = fetched {
            if failed.cancelled || !self.repo.has_ref(&to) {
                return Err(failed.so(format!("Cannot get {branch} from {remote}")));
            }
            (self.say)("The remote does not answer. Using the last known state.");
        }
        Ok(to)
    }

    /// Bring a branch that nobody has open to where its remote has it now, when
    /// it has nothing of its own. The result says what is worth to know.
    fn catch_up(&self, branch: &str) -> Result<Option<String>, Problem> {
        let repo = self.repo;
        // A branch that follows one with another name was only made from it.
        let Some((remote, _)) = repo.upstream(branch).filter(|(remote, there)| {
            *there == branch && repo.remote_names().any(|name| name == *remote)
        }) else {
            return Ok(None);
        };
        let name = format!("{remote}/{branch}");
        let (to, fetched) = self.fetch_branch(remote, branch);
        let mut notes = Vec::new();
        match fetched {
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
            match self.bring_forward(branch, &Pull { new: to.clone(), old: None }, None) {
                Ok(Forward::Same) => {}
                Ok(Forward::Behind) => {
                    notes.push(format!("It follows {name} to its last version"));
                }
                Ok(Forward::Differs) => {
                    let count = self.git().count(&[&format!("{}..{to}", branch_ref(branch))]);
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

    /// Bring a pull request that is open to its last version, and say how it
    /// went.
    fn renew(
        &self,
        remote: &str,
        number: u64,
        branch: &str,
        open: &Checkout,
    ) -> Result<String, Problem> {
        let pull = self.fetch_pull(remote, number)?;
        let state = self.bring_forward(branch, &pull, Some(open))?;
        if state != Forward::Differs {
            self.followed(number);
        }
        Ok(state.say().to_string())
    }

    fn fetch_pull(&self, remote: &str, number: u64) -> Result<Pull, Problem> {
        (self.say)(&format!("Fetching pull request {number}"));
        let git = self.git();
        let new = format!("{PULLS}/{number}");
        let known = |name: &str| git.line(&["rev-parse", "--verify", "--quiet", name]);
        let old = known(&format!("{FOLLOWED}/{number}")).or_else(|_| known(&new)).ok();
        let what = format!("+{}:{new}", self.repo.pull_ref(number));
        fetch::one(&git, remote, &what, self.say)
            .map_err(|failed| failed.so(format!("Cannot get pull request {number}")))?;
        Ok(Pull { new, old })
    }

    /// The branch has nothing of an older version any more, or has this one.
    fn followed(&self, number: u64) {
        let (name, new) = (format!("{FOLLOWED}/{number}"), format!("{PULLS}/{number}"));
        // Without it, a later version that starts over counts as different, and
        // nothing is lost.
        let _ = self.last_step().set(&["update-ref", &name, &new]);
    }

    fn compare(&self, branch: &str, pull: &Pull) -> Result<Compared, Problem> {
        let compare = || {
            let git = self.last_step();
            let (here, new) = (git.commit(&branch_ref(branch))?, git.commit(&pull.new)?);
            // A pull request can start over with other commits. Those of its
            // last version are not the work of the user.
            let mut own = vec![here.as_str(), "--not", &new];
            own.extend(pull.old.as_deref());
            let state = if git.count(&[&new, "--not", &here])? == 0 {
                // It has all of it, and maybe more that the user added.
                Forward::Same
            } else if git.count(&own)? == 0 {
                Forward::Behind
            } else {
                Forward::Differs
            };
            Ok(Compared { state, here, new })
        };
        compare().map_err(|failed: Failed| {
            failed.so(format!("Cannot compare {branch} with its new version"))
        })
    }

    /// Move the branch to the new version when that loses nothing. `open` is
    /// its checkout.
    fn bring_forward(
        &self,
        branch: &str,
        pull: &Pull,
        open: Option<&Checkout>,
    ) -> Result<Forward, Problem> {
        let compared = self.compare(branch, pull)?;
        if compared.state == Forward::Behind {
            self.replace(branch, &compared, open)
                .map_err(|failed| failed.so(format!("{branch} is still the old version")))?;
        }
        Ok(compared.state)
    }

    /// Move the branch from the commit that was compared to the new one.
    fn replace(
        &self,
        branch: &str,
        compared: &Compared,
        open: Option<&Checkout>,
    ) -> Result<(), Failed> {
        let Compared { here, new, .. } = compared;
        let Some(checkout) = open else {
            if let Some(folder) = self.repo.holder(branch)? {
                return Err(format!("The worktree {} has it", paths::show(&folder)).into());
            }
            // With the old commit in the command, nothing gets lost in between.
            return self.last_step().set(&["update-ref", &branch_ref(branch), new, here]);
        };
        if checkout.branch().is_none_or(|on| !self.repo.is_same(on, branch)) {
            return Err("A rebase or a bisect goes on there".into());
        }
        let git = Git::at(&checkout.path);
        if !git.read(&["status", "--porcelain", "-z"])?.is_empty() {
            return Err("Its files have changes".into());
        }
        self.keep_files(checkout, new)?;
        go_on(self.cancel)?;
        // `-B` has no such guard, so look right before it.
        if git.commit("HEAD")? != *here {
            return Err("Someone committed there just now".into());
        }
        let safe = ["checkout", "--quiet", "--no-overwrite-ignore", "--no-track"];
        git.work(&[&safe[..], &["-B", branch, new]].concat(), &|_| {})
    }

    fn make(&self, settings: &Settings, plan: &Plan, start: Option<&str>) -> Result<(), Failed> {
        let (repo, git) = (self.repo, self.last_step());
        let branch = plan.want.branch();
        let path = plan.path.to_string_lossy();
        let Some((program, args)) = settings.run.split_first() else {
            let to = match start {
                // Following the base would make a push go to the base.
                Some(start) => vec!["--no-track", "-b", &branch, "--", &path, start],
                None => vec!["--", &path, &branch],
            };
            return git.work(&[&["worktree", "add"], &to[..]].concat(), self.say);
        };
        // The program knows branches and not where they come from.
        let base = match (&plan.want, start) {
            (Want::New(_), _) => &plan.base,
            (_, start) => {
                if let Some(start) = start {
                    git.set(&["branch", "--no-track", &branch, start])?;
                }
                &branch
            }
        };
        let fill = |text: &String| {
            text.replace("{branch}", &branch)
                .replace("{base}", base)
                .replace("{folder}", &path)
                .replace("{repo}", &repo.root.to_string_lossy())
        };
        let args = args.iter().map(fill).collect::<Vec<_>>();
        let program = paths::full(program).unwrap_or_else(|| PathBuf::from(program));
        let checkouts = repo.checkouts().unwrap_or_default();
        let folder = repo.best(&checkouts).map_or(&repo.common, |one| &one.path);
        run::program(&program, &args, folder, self.say)
    }

    /// Tell git where the branch comes from, so that pull and push work.
    fn follow(&self, want: &Want, branch: &str) {
        let (remote, merge) = match want {
            Want::Remote { remote, branch } => (remote, branch_ref(branch)),
            Want::Pull { remote, number } => (remote, self.repo.pull_ref(*number)),
            Want::Local(_) | Want::New(_) => return,
        };
        if self.repo.upstream(branch).is_some() {
            return;
        }
        for (key, value) in [("remote", remote), ("merge", &merge)] {
            let key = format!("branch.{branch}.{key}");
            if let Err(failed) = self.last_step().set(&["config", &key, value]) {
                (self.say)(&format!("Git does not follow the remote branch: {}", failed.cause));
            }
        }
    }

    /// Take back the branch of a worktree that did not come to be. With the
    /// commit in the command, git keeps a branch that has anything of its own.
    fn forget_branch(&self, branch: &str, start: &str) {
        let git = self.last_step();
        if let Ok(commit) = git.commit(start) {
            // There may be no such branch, and the first error is the one to show.
            let _ = git.set(&["update-ref", "-d", &branch_ref(branch), &commit]);
        }
    }

    /// Go to another commit only when no file is in the way that is only here.
    fn keep_files(&self, checkout: &Checkout, to: &str) -> Result<(), Failed> {
        let lost = only_here::overwritten(checkout, to, self.cancel)?;
        if lost.is_empty() {
            return Ok(());
        }
        Err(format!("It would overwrite files that are only here: {}", some(&lost)).into())
    }
}

fn explain(repo: &Repo, failed: Failed, plan: &Plan) -> Problem {
    let registered = failed.cause.contains("missing but already registered");
    let problem = failed.so(format!("Cannot make a worktree for {}", plan.want.branch()));
    // Forgetting the others would not make room for this one.
    let lost = repo.linked().map(|(_, lost)| lost).unwrap_or_default();
    let path = paths::real(&plan.path);
    if registered && lost.iter().any(|one| paths::real(&one.folder) == path) {
        problem.fix(prune_action(lost.len()))
    } else {
        problem
    }
}

pub fn prune_action(lost: usize) -> Action {
    let lost = paths::count(lost, "worktree");
    let question = format!(
        "Forget {lost} without a folder? Commits stay, but what was only staged goes, and \
         a folder that you moved is no worktree any more."
    );
    let action = Action::new("prune", "Forget worktrees without a folder", "\u{f12d}");
    action.of(super::ID).stay().confirm(question)
}

pub fn prune(repo: &Repo) -> Result<Outcome, Problem> {
    let lost = repo.linked();
    let (_, lost) =
        lost.map_err(|error| Problem::new("Cannot read the worktrees").because(error))?;
    let gitdirs = lost.into_iter().map(|one| one.gitdir).collect::<Vec<_>>();
    let forget = || {
        let kept = kept::keep(repo, &gitdirs)?;
        // `git worktree prune` does the same, but also for a disk that is away.
        gitdirs.iter().try_for_each(fs::remove_dir_all)?;
        Ok(kept)
    };
    let kept = forget().map_err(|failed: Failed| failed.so("Cannot clean up the worktrees"))?;
    let text = format!("Forgot {}.", paths::count(gitdirs.len(), "worktree"));
    Ok(done(repo, &repo.root, with(text, " ", kept)))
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
    let keep = |cause: Failed| cause.so(format!("{name} stays"));
    let stays = |cause: String| Err(keep(cause.into()));
    // The names of ignored files are the same everywhere, so a yes for one
    // worktree must never count for another.
    let real = paths::real(path);
    let meant = values.get(WORKTREE).map(|meant| paths::real(Path::new(meant)));
    let agreed = values.get(IGNORED).map_or("", String::as_str);
    if meant.as_ref().map_or(!agreed.is_empty(), |meant| *meant != real) {
        return stays("You said yes to another worktree".to_string());
    }
    let repo = match look(path).map_err(|error| keep(error.into()))? {
        Found::Worktree(repo) => repo,
        Found::Repo(_) => return stays("It is the repo itself, not a worktree of it".to_string()),
        Found::Nothing => return stays("It is not a git worktree".to_string()),
    };
    let (linked, _) = repo.linked().map_err(|error| keep(error.into()))?;
    let Some(checkout) = linked.into_iter().find(|one| one.path == real) else {
        return stays("Its repo does not know it".to_string());
    };
    let here = std::env::current_dir().map(|here| paths::real(&here));
    if here.is_ok_and(|here| here.starts_with(&real)) {
        return stays("navgator runs in it".to_string());
    }
    if let Some(reason) = &checkout.locked {
        let reason = Some(reason.trim()).filter(|reason| !reason.is_empty());
        return stays(format!("Someone locked it: {}", reason.unwrap_or("without a reason")));
    }

    let unsure =
        |failed: Failed| failed.so(format!("{name} stays, because git cannot say if it is safe"));
    say("Looking for files that are only here");
    let only = only_here::all(&repo, &checkout, cancel).map_err(unsure)?;
    let inside = only.inside.iter().map(|path| paths::show(path)).collect::<Vec<_>>();
    for (files, what) in [
        (&inside, "Other worktrees or repos are inside"),
        (&only.changed, "It has changes that no commit has"),
        (&only.new, "It has new files that no commit has"),
        (&only.hidden, "Git was told not to look at some files, and they have changes"),
    ] {
        if !files.is_empty() {
            return stays(format!("{what}: {}", some(files)));
        }
    }

    say("Looking for commits that are only here");
    let Some(branch) = checkout.branch() else {
        return stays("It has no branch, so nothing would lead to its commits".to_string());
    };
    let [pulls, old_pulls] = [PULLS, FOLLOWED].map(|refs| format!("--glob={refs}/*"));
    let known = ["HEAD", "--not", "--remotes", &pulls, &old_pulls];
    let count = Git::at(&real).until(cancel).count(&known).map_err(unsure)?;
    if count > 0 {
        let commits = paths::count(count, "commit");
        return stays(format!("{branch} has {commits} that no remote has"));
    }

    // A name can have a line break, and the yes has one name in each line.
    let one_line = |name: &String| name.replace('\\', "\\\\").replace('\n', "\\n");
    let ignored = only.ignored.iter().map(one_line).collect::<Vec<_>>();
    if ignored.iter().any(|file| !agreed.lines().any(|name| name == file)) {
        let all = ignored.join("\n");
        let action = Action::new("remove", "Delete the ignored files too", "\u{f1f8}")
            .of(super::ID)
            .confirm(format!("Delete {name} with these ignored files?\n{all}"))
            .value(WORKTREE, real.to_string_lossy())
            .value(IGNORED, all);
        let cause = format!("Git ignores some files that are only here: {}", some(&ignored));
        return Err(keep(cause.into()).fix(action));
    }

    say(&format!("Removing {name}"));
    // The next step cannot be undone, and it runs to its end.
    go_on(cancel).map_err(keep)?;
    let kept = kept::keep(&repo, std::slice::from_ref(&checkout.gitdir))
        .map_err(|failed| failed.so(format!("{name} stays, because its commits cannot be kept")))?;
    // Git looks for changes once more by itself.
    Git::at(&repo.common)
        .work(&["worktree", "remove", "--", &real.to_string_lossy()], say)
        .map_err(|failed| failed.so(format!("Cannot remove {name}")))?;
    let text = format!("Removed {name}. The branch {branch} is still there.");
    Ok(done(&repo, &repo.root, with(text, " ", kept)))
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
