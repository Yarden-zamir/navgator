//! Git: what a repo has, and what can be done with it. A plain clone and a
//! bare repo with worktrees can do the same things.

pub mod dirty;
mod fetch;
#[cfg(test)]
pub(crate) mod fixture;
mod kept;
mod new;
mod only_here;
mod place;
pub mod read;
pub mod remote;
pub mod run;
mod show;
mod want;
mod worktree;

use crate::paths;
use dirty::Flags;
use navgator_core::{
    doc::Doc,
    item::{Icon, Item},
    plugin::{
        Action, Field, FieldKind, Info, Out, Outcome, Outlook, Plugin, Reading, Sink, Step,
        Suggestion, Tab, Values,
    },
    problem::Problem,
    sync::Shared,
};
use navgator_product::{kind, takes};
pub(crate) use new::UNFINISHED;
use place::{NewLayout, Settings};
use read::{Checkout, Repo};
use serde_json::Value;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

pub const ID: &str = "git";
const BRANCH: &str = "\u{e725}";
const CLONE: &str = "\u{f019}";
/// Suggestions in one answer; another letter finds the rest.
const MOST: usize = 50;

#[derive(Default)]
pub struct Git {
    settings: RwLock<Arc<Settings>>,
    flags: Arc<Flags>,
}

/// A repo with the checkout that an item stands for.
struct At {
    repo: Repo,
    checkout: Option<Checkout>,
}

impl At {
    fn of(item: Option<&Item>) -> Result<Self, Problem> {
        Self::find(item)
            .map_err(|cause| Problem::new("There is no repo to work with").because(cause))
    }

    fn find(item: Option<&Item>) -> Result<Self, String> {
        let item = item.ok_or("Select a project first")?;
        let path = item.path.as_deref().or_else(|| item.fact("repo"));
        let path = Path::new(path.ok_or_else(|| format!("{} is not on this Mac", item.name))?);
        let is = |state: &str| format!("{} {state}", paths::show(path));
        let repo = Repo::around(path).map_err(|error| error.to_string())?;
        let repo = repo.ok_or_else(|| is(if path.exists() { "has no git" } else { "is gone" }))?;
        let real = paths::real(path);
        let checkouts = repo.checkouts().map_err(|error| error.to_string())?;
        let exact = checkouts.iter().find(|one| one.path == real);
        // The best checkout stands for the repo as a whole, and for nothing
        // that was removed inside or beside it since the list was made.
        let whole = [&repo.root, &repo.common].iter().any(|folder| paths::real(folder) == real);
        if exact.is_none() && !whole && is_git(item) {
            let there = path.exists();
            return Err(is(if there { "is no repo and no worktree any more" } else { "is gone" }));
        }
        let checkout = exact.or_else(|| repo.best(&checkouts)).cloned();
        Ok(Self { repo, checkout })
    }
}

fn is_git(item: &Item) -> bool {
    match item.kind.as_str() {
        kind::REPO | kind::WORKTREE => item.path.is_some(),
        kind::BRANCH => item.facts.contains_key("repo"),
        _ => false,
    }
}

/// What the user wrote into a field.
fn text<'a>(values: &'a Values, key: &str) -> &'a str {
    values.get(key).map_or("", |value| value.trim())
}

fn folder_field(id: &str, label: &str) -> Field {
    Field::new(id, label, FieldKind::Folder).hint("Leave it empty for the usual place")
}

fn worktree_action(base: &str) -> Action {
    let hint = "A new name, a branch that exists, or #12 for a pull request";
    let branch = Field::new("branch", "Branch", FieldKind::Pick).hint(hint).required();
    let from = Field::new("base", "From", FieldKind::Pick).hint("What a new branch starts from");
    Action::new("worktree", "New worktree", BRANCH).rank(40).fields([
        branch.takes([takes::BRANCH, takes::PULL]),
        from.value(base),
        folder_field("folder", "Folder"),
    ])
}

/// What can be done with a branch that has no checkout.
fn branch_action(item: &Item) -> Action {
    match item.fact("remote") {
        Some(remote) => show::open_action(&format!("{remote}/{}", item.name)),
        None => show::open_action(&item.name),
    }
}

impl Git {
    pub fn new(flags: Arc<Flags>) -> Self {
        Self { flags, settings: RwLock::default() }
    }

    fn settings(&self) -> Arc<Settings> {
        Arc::clone(&self.settings.seen())
    }

    /// Clone it, or make it from nothing.
    fn new_repo(&self, action: Action, first: Field) -> Action {
        let choice = |(value, label, about): (&str, &str, &str)| {
            Suggestion::new(value).label(label).about(about)
        };
        let choices = [
            ("clone", "Plain", "The files are in the folder"),
            ("bare", "Worktrees", "A folder for each branch"),
        ];
        let usual = match self.settings().layout {
            NewLayout::Clone => "clone",
            NewLayout::Bare => "bare",
        };
        let layout = FieldKind::Choice(choices.map(choice).to_vec());
        let layout = Field::new("layout", "Layout", layout).value(usual);
        action.fields([first.required(), folder_field("inside", "Inside"), layout])
    }

    fn clone_action(&self, label: &str, url: &str) -> Action {
        let hint = "owner/name on GitHub, or any address";
        let address = Field::new("url", "Repo", FieldKind::Text).hint(hint).value(url);
        let address = address.takes([takes::REPO, Reading::URL]);
        let clone = Action::new("clone", label, CLONE).gives("clones it first");
        self.new_repo(clone, address)
    }

    fn act(
        &self,
        item: Option<&Item>,
        action: &str,
        values: &Values,
        out: &Out<Step>,
    ) -> Result<Outcome, Problem> {
        let settings = self.settings();
        let (cancel, say) = (&out.cancel, &|text: &str| out.put(Step::Say(text.to_string())));
        match action {
            "clone" => return new::clone(&settings, item, values, cancel, say),
            "new" => return new::create(&settings, item, values, say),
            _ => {}
        }
        let At { repo, checkout } = At::of(item)?;
        let work = worktree::Work { repo: &repo, cancel, say };
        match action {
            "worktree" | "open" => work.add(&settings, values),
            "switch" => {
                let checkout = checkout.ok_or_else(|| {
                    Problem::new("No branch to switch")
                        .because("This repo has no checkout yet. Make a worktree instead.")
                })?;
                work.switch(&checkout, text(values, "branch"))
            }
            "fetch" => {
                fetch::all(&repo, cancel, say)?;
                let text = format!("{} is up to date with its remotes", repo.name());
                Ok(Outcome::say(text).changed([repo.root.to_string_lossy().into_owned()]))
            }
            "remove" => {
                let path = item.and_then(|item| item.path.as_deref()).unwrap_or_default();
                worktree::remove(Path::new(path), values, cancel, say)
            }
            "prune" => worktree::prune(&repo),
            other => Err(Problem::new(format!("Git has no action {other:?}"))),
        }
    }

    fn show(&self, item: &Item, out: &Out<Doc>) -> Result<(), Problem> {
        let At { repo, checkout } = At::of(Some(item))?;
        if item.kind == kind::BRANCH {
            show::branch(&repo, &item.name, item.fact("remote"), out);
            return Ok(());
        }
        let (flags, began) = (&self.flags, paths::now());
        let path = checkout.as_ref().map(|one| one.path.to_string_lossy());
        // Of a bare repo it shows another checkout, whose time nobody gave.
        let same = path.filter(|path| item.path.as_deref() == Some(path));
        if let Some(path) = &same {
            flags.begin(path);
        }
        let dirty = show::checkout(&repo, checkout.as_ref(), item.kind == kind::REPO, out);
        match (&same, &dirty) {
            (Some(path), Ok(Some(dirty))) => flags.learn(path, *dirty, item.changed, began),
            (Some(path), _) => flags.still_old(path),
            (None, _) => {}
        }
        dirty.map(drop)
    }
}

impl Plugin for Git {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Git".to_string(),
            about: "Changes, commits, branches and worktrees (the git of your PATH)".to_string(),
            icon: Icon::glyph(BRANCH),
            settings: Some(Settings::schema()),
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        *self.settings.changed() = Arc::new(Settings::read(settings)?);
        Ok(())
    }

    fn reads(&self, text: &str) -> Option<Reading> {
        Some(navgator_product::reads(text))
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        // In a worktree the changes matter most, in a repo the README.
        let rank = if item.kind == kind::REPO { 40 } else { 60 };
        let tab = is_git(item).then(|| Tab::new("git", "Git", BRANCH).rank(rank));
        tab.into_iter().collect()
    }

    fn preview(&self, item: &Item, _tab: &str, sink: Sink<Doc>) {
        sink.end_with(|out| self.show(item, out));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.path.is_none() && item.kind == kind::REPO {
            // A repo that is somewhere else, whoever found it.
            let there = item.same_as.iter().find_map(|name| name.strip_prefix("git:"));
            let clone = there.map(|there| {
                let url = item.url.clone().unwrap_or_else(|| format!("https://{there}"));
                self.clone_action("Clone", &url).rank(50).value("url", url)
            });
            return clone.into_iter().collect();
        }
        if !is_git(item) {
            return Vec::new();
        }
        if item.kind == kind::BRANCH {
            return vec![branch_action(item)];
        }
        let mut actions =
            vec![worktree_action(""), Action::new("fetch", "Fetch", "\u{f0ed}").rank(20).stay()];
        let is_worktree = item.kind == kind::WORKTREE;
        if item.facts.contains_key("branch") || is_worktree {
            let hint = "A branch, a new name, or #12 for a pull request";
            let branch = Field::new("branch", "Branch", FieldKind::Pick).hint(hint).required();
            let switch = Action::new("switch", "Switch branch", "\u{f0ec}");
            actions.push(switch.rank(30).fields([branch]).stay());
        }
        if let Some(path) = item.path.as_ref().filter(|_| is_worktree) {
            let question = format!(
                "Remove the worktree {}? The branch stays, and nothing goes that is only here.",
                item.name
            );
            let remove = Action::new("remove", "Remove worktree", "\u{f1f8}").rank(-10).stay();
            actions.push(remove.confirm(question).value(worktree::WORKTREE, path));
        }
        actions
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        let mut creators = Vec::new();
        if near.is_some_and(is_git) {
            let base = At::of(near).ok().and_then(|at| worktree::default_base(&at.repo));
            creators.push(worktree_action(&base.unwrap_or_default()).rank(60));
        }
        let name = Field::new("name", "Name", FieldKind::Text).takes([Reading::NAME]);
        creators.push(self.new_repo(Action::new("new", "New repo", "\u{f067}"), name).rank(50));
        let away = near.filter(|item| item.path.is_none() && item.kind == kind::REPO);
        let url = away.and_then(|item| item.url.as_deref()).unwrap_or_default();
        // A repo that is not here yet asks for exactly this.
        let rank = if away.is_some() { 70 } else { 45 };
        creators.push(self.clone_action("Clone a repo", url).rank(rank));
        creators
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        let result = self.act(item, action, values, &sink);
        sink.finish(result);
    }

    fn suggest(
        &self,
        item: Option<&Item>,
        _action: &str,
        name: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        let text = text(values, name);
        sink.end_with(|out| match name {
            "folder" | "inside" => {
                out.put(paths::suggest(text));
                Ok(())
            }
            "branch" | "base" => {
                At::of(item).map(|at| branches(&at.repo, text, name == "branch", out))
            }
            _ => Ok(()),
        });
    }

    fn outlook(&self, item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        let settings = self.settings();
        let result = match action {
            "clone" | "new" => new::target(&settings, item, action, values),
            "worktree" | "open" | "switch" => match At::of(item) {
                // The action itself says why there is no repo.
                Err(_) => return Outlook::default(),
                Ok(At { repo, .. }) if action == "switch" => {
                    let want = want::Want::read(&repo, text(values, "branch"));
                    want.map(|_| PathBuf::new()).map_err(|wrong| ("branch", wrong))
                }
                Ok(At { repo, .. }) => worktree::Plan::new(&repo, &settings, values)
                    .map(|plan| plan.open.map_or(plan.path, |open| open.path)),
            },
            _ => return Outlook::default(),
        };
        match result {
            Ok(path) => Outlook { result: paths::show(&path), ..Outlook::default() },
            Err((field, wrong)) => {
                Outlook { wrong: vec![(field.to_string(), wrong)], ..Outlook::default() }
            }
        }
    }
}

/// Branches that contain the text: first those that this disk knows, then
/// also those that only the remote has.
fn branches(repo: &Repo, text: &str, new: bool, out: &Out<Vec<Suggestion>>) {
    let checkouts = repo.checkouts().unwrap_or_default();
    let open = |branch: &str| checkouts.iter().find(|one| one.branch() == Some(branch));
    let text = text.to_lowercase();
    let suggest = |value: &str, branch: &str, about: String| {
        Suggestion::new(value).label(branch).about(about).icon(BRANCH)
    };
    let mut seen = HashSet::new();
    let mut known = repo.branches();
    known.retain(|(_, branch)| {
        let name = branch.to_lowercase();
        (name.contains(&text) || text.ends_with(&name)) && seen.insert(branch.clone())
    });
    let known = known.iter().take(MOST).map(|(remote, branch)| {
        let open = open(branch).filter(|_| new);
        let open = open.map(|one| format!("open in {}", paths::show(&one.path)));
        match remote {
            // As the start of a new branch, both have their own meaning.
            Some(remote) => suggest(
                &format!("{remote}/{branch}"),
                branch,
                open.unwrap_or_else(|| format!("on {remote}")),
            ),
            None => suggest(branch, branch, open.unwrap_or_else(|| "here".to_string())),
        }
    });
    let mut found = known.collect::<Vec<_>>();
    out.put(found.clone());
    let Some(remote) = repo.remote_name() else {
        return;
    };
    let git = run::Git::at(&repo.common).until(&out.cancel);
    // Without a network the first answer stays.
    let more = git.read(&["ls-remote", "--heads", remote]).unwrap_or_default();
    let more = more.lines().filter_map(|line| Some(line.split_once("refs/heads/")?.1));
    let more = more.filter(|name| name.to_lowercase().contains(&text) && !seen.contains(*name));
    let known = found.len();
    found.extend(more.take(MOST - known).map(|branch| {
        let about = format!("on {remote}, not fetched yet");
        suggest(&format!("{remote}/{branch}"), branch, about)
    }));
    if found.len() > known {
        out.put(found);
    }
}

#[cfg(test)]
mod tests;
