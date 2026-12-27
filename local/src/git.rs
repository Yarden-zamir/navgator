//! Git: what a repo has, and what can be done with it. A plain clone and a
//! bare repo with worktrees can do the same things.

pub mod dirty;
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

use crate::files::paths;
use navgator_core::{
    doc::Doc,
    item::{kind, Icon, Item},
    plugin::{
        Action, Field, FieldKind, Info, InputKind, Outcome, Outlook, Plugin, Sink, Step,
        Suggestion, Tab, Values,
    },
    problem::Problem,
};
pub(crate) use new::UNFINISHED;
use place::{NewLayout, Settings};
use read::{Checkout, Repo};
use run::Git as Run;
use serde_json::Value;
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, RwLock},
};

pub const ID: &str = "git";
const BRANCH: &str = "\u{e725}";
/// Suggestions in one answer; another letter finds the rest.
const MOST: usize = 50;

#[derive(Default)]
pub struct Git {
    settings: RwLock<Arc<Settings>>,
}

/// A repo with the checkout that an item stands for.
struct At {
    repo: Repo,
    checkout: Option<Checkout>,
}

impl At {
    fn of(item: Option<&Item>) -> Result<Self, Problem> {
        let no = |cause: String| Problem::new("There is no repo to work with").because(cause);
        let item = item.ok_or_else(|| no("Select a project first".to_string()))?;
        let path = item.path.as_ref().or_else(|| item.facts.get("repo"));
        let path = path.ok_or_else(|| no(format!("{} is not on this Mac", item.name)))?;
        let path = Path::new(path);
        let repo = match Repo::around(path) {
            Ok(Some(repo)) => repo,
            Ok(None) if !path.exists() => {
                return Err(no(format!("{} is gone", paths::show(path))));
            }
            Ok(None) => return Err(no(format!("{} has no git", paths::show(path)))),
            Err(error) => return Err(no(error.to_string())),
        };
        let real = paths::real(path);
        let checkouts = repo.checkouts().map_err(|error| no(error.to_string()))?;
        let exact = checkouts.iter().find(|one| one.path == real);
        // The best checkout stands for the repo as a whole, and for nothing
        // that was removed inside or beside it since the list was made.
        let whole = [&repo.root, &repo.common]
            .iter()
            .any(|folder| paths::real(folder) == real);
        if exact.is_none() && !whole && is_git(item) {
            let state = if path.exists() {
                "no repo and no worktree any more"
            } else {
                "gone"
            };
            return Err(no(format!("{} is {state}", paths::show(path))));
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

fn field(id: &str, label: &str, kind: FieldKind, hint: &str) -> Field {
    Field {
        id: id.to_string(),
        label: label.to_string(),
        kind,
        hint: hint.to_string(),
        ..Field::default()
    }
}

fn required(field: Field) -> Field {
    Field {
        required: true,
        ..field
    }
}

fn worktree_action(base: &str) -> Action {
    Action {
        rank: 40,
        fields: vec![
            Field {
                takes: vec![InputKind::Branch, InputKind::Pull],
                ..required(field(
                    "branch",
                    "Branch",
                    FieldKind::Pick,
                    "A new name, a branch that exists, or #12 for a pull request",
                ))
            },
            Field {
                value: base.to_string(),
                ..field(
                    "base",
                    "From",
                    FieldKind::Pick,
                    "What a new branch starts from",
                )
            },
            field(
                "folder",
                "Folder",
                FieldKind::Folder,
                "Leave it empty for the usual place",
            ),
        ],
        ..Action::new("worktree", "New worktree", BRANCH)
    }
}

fn inside_field() -> Field {
    field(
        "inside",
        "Inside",
        FieldKind::Folder,
        "Leave it empty for the usual place",
    )
}

impl Git {
    fn clone_action(&self, label: &str, url: String) -> Action {
        let address = Field {
            value: url,
            takes: vec![InputKind::Repo, InputKind::Url],
            ..field(
                "url",
                "Repo",
                FieldKind::Text,
                "owner/name on GitHub, or any address",
            )
        };
        Action {
            fields: vec![required(address), inside_field(), self.layout_field()],
            ..Action::new("clone", label, "\u{f019}")
        }
    }

    fn settings(&self) -> Arc<Settings> {
        Arc::clone(&self.settings.read().expect("the lock is fine"))
    }

    fn layout_field(&self) -> Field {
        let choice = |value: &str, label: &str, about: &str| Suggestion {
            value: value.to_string(),
            label: label.to_string(),
            about: about.to_string(),
            icon: None,
        };
        let choices = vec![
            choice("clone", "Plain", "The files are in the folder"),
            choice("bare", "Worktrees", "A folder for each branch"),
        ];
        let layout = match self.settings().layout {
            NewLayout::Clone => "clone",
            NewLayout::Bare => "bare",
        };
        Field {
            value: layout.to_string(),
            ..field("layout", "Layout", FieldKind::Choice(choices), "")
        }
    }

    fn act(
        &self,
        item: Option<&Item>,
        action: &str,
        values: &Values,
        sink: &Sink<Step>,
    ) -> Result<Outcome, Problem> {
        let settings = self.settings();
        let say = |text: &str| sink.put(Step::Say(text.to_string()));
        let text = |key: &str| values.get(key).map_or("", String::as_str);
        match action {
            "clone" => return new::clone(&settings, item, values, &sink.cancel, &say),
            "new" => return new::create(&settings, item, values, &say),
            _ => {}
        }
        let At { repo, checkout } = At::of(item)?;
        match action {
            "worktree" | "open" => worktree::add(&repo, &settings, values, &sink.cancel, &say),
            "switch" => {
                let checkout = checkout.ok_or_else(|| {
                    Problem::new("No branch to switch")
                        .because("This repo has no checkout yet. Make a worktree instead.")
                })?;
                worktree::switch(&repo, &checkout, text("branch"), &sink.cancel, &say)
            }
            "fetch" => {
                Run::at(&repo.common)
                    .until(&sink.cancel)
                    .work(&["fetch", "--all", "--progress"], &say)
                    .map_err(|failed| failed.so(format!("Cannot fetch {}", repo.name())))?;
                Ok(Outcome {
                    say: format!("{} is up to date with its remotes", repo.name()),
                    changed: vec![repo.root.to_string_lossy().into_owned()],
                    ..Outcome::default()
                })
            }
            "remove" => {
                let path = item
                    .and_then(|item| item.path.as_deref())
                    .unwrap_or_default();
                worktree::remove(Path::new(path), values, &sink.cancel, &say)
            }
            "prune" => worktree::prune(&repo),
            other => Err(Problem::new(format!("Git has no action {other:?}"))),
        }
    }

    fn show(&self, item: &Item, sink: &Sink<Doc>) -> Result<(), Problem> {
        let At { repo, checkout } = At::of(Some(item))?;
        if item.kind == kind::BRANCH {
            let remote = item.facts.get("remote").map(String::as_str);
            return show::branch(&repo, &item.name, remote, sink);
        }
        let whole = item.kind == kind::REPO;
        let began = paths::now();
        let path = checkout.as_ref().map(|one| one.path.to_string_lossy());
        // Of a bare repo it shows another checkout, whose time nobody gave.
        let same = path.filter(|path| item.path.as_deref() == Some(path));
        if let Some(path) = &same {
            dirty::flags().begin(path);
        }
        let dirty = show::checkout(&repo, checkout.as_ref(), whole, sink);
        if let Some(path) = &same {
            match dirty {
                Ok(Some(dirty)) => dirty::flags().learn(path, dirty, item.changed, began),
                _ => dirty::flags().still_old(path),
            }
        }
        dirty.map(|_| ())
    }
}

impl Plugin for Git {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Git".to_string(),
            about: "Changes, commits, branches and worktrees".to_string(),
            icon: Some(Icon::Glyph(BRANCH.to_string())),
            source: None,
            settings: Some(Settings::schema()),
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = Settings::read(settings)?;
        *self.settings.write().expect("the lock is fine") = Arc::new(settings);
        Ok(())
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        if !is_git(item) {
            return Vec::new();
        }
        vec![Tab {
            id: "git".to_string(),
            title: "Git".to_string(),
            icon: Some(Icon::Glyph(BRANCH.to_string())),
            // In a worktree the changes matter most, in a repo the README.
            rank: if item.kind == kind::REPO { 40 } else { 60 },
            ..Tab::default()
        }]
    }

    fn preview(&self, item: &Item, _tab: &str, sink: Sink<Doc>) {
        let result = self.show(item, &sink);
        sink.done(result);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.path.is_none() && item.kind != kind::BRANCH {
            // A repo that is somewhere else, whoever found it.
            let there = item
                .same_as
                .iter()
                .find_map(|name| name.strip_prefix("git:"));
            return there
                .filter(|_| item.kind == kind::REPO)
                .map(|there| {
                    let url = item.url.clone();
                    let url = url.unwrap_or_else(|| format!("https://{there}"));
                    Action {
                        rank: 50,
                        values: Values::from([("url".to_string(), url.clone())]),
                        ..self.clone_action("Clone", url)
                    }
                })
                .into_iter()
                .collect();
        }
        if !is_git(item) {
            return Vec::new();
        }
        if item.kind == kind::BRANCH {
            let name = match item.facts.get("remote") {
                Some(remote) => format!("{remote}/{}", item.name),
                None => item.name.clone(),
            };
            return vec![show::open_action(&name)];
        }
        let mut actions = vec![
            worktree_action(""),
            Action {
                rank: 20,
                stay: true,
                ..Action::new("fetch", "Fetch", "\u{f0ed}")
            },
        ];
        if item.facts.contains_key("branch") || item.kind == kind::WORKTREE {
            actions.push(Action {
                rank: 30,
                fields: vec![required(field(
                    "branch",
                    "Branch",
                    FieldKind::Pick,
                    "A branch, a new name, or #12 for a pull request",
                ))],
                stay: true,
                ..Action::new("switch", "Switch branch", "\u{f0ec}")
            });
        }
        if item.kind == kind::WORKTREE {
            actions.push(Action {
                rank: -10,
                confirm: Some(format!(
                    "Remove the worktree {}? The branch stays, and nothing goes that is only here.",
                    item.name
                )),
                values: Values::from_iter(
                    item.path
                        .clone()
                        .map(|path| (worktree::WORKTREE.to_string(), path)),
                ),
                stay: true,
                ..Action::new("remove", "Remove worktree", "\u{f1f8}")
            });
        }
        actions
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        let mut creators = Vec::new();
        if let Some(near) = near.filter(|item| is_git(item)) {
            let at = At::of(Some(near)).ok();
            let base = at.and_then(|at| worktree::default_base(&at.repo));
            creators.push(Action {
                rank: 60,
                ..worktree_action(&base.unwrap_or_default())
            });
        }
        creators.push(Action {
            rank: 50,
            fields: vec![
                Field {
                    takes: vec![InputKind::Name],
                    ..required(field("name", "Name", FieldKind::Text, ""))
                },
                inside_field(),
                self.layout_field(),
            ],
            ..Action::new("new", "New repo", "\u{f067}")
        });
        let away = near.filter(|item| item.path.is_none() && item.kind == kind::REPO);
        let url = away.and_then(|item| item.url.clone()).unwrap_or_default();
        creators.push(Action {
            // A repo that is not here yet asks for exactly this.
            rank: if away.is_some() { 70 } else { 45 },
            ..self.clone_action("Clone a repo", url)
        });
        creators
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        let result = self.act(item, action, values, &sink);
        sink.done(result.map(|outcome| sink.put(Step::Finished(outcome))));
    }

    fn suggest(
        &self,
        item: Option<&Item>,
        _action: &str,
        name: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        let text = values.get(name).map_or("", |value| value.trim());
        match name {
            "folder" | "inside" => sink.put(paths::suggest(text)),
            "branch" | "base" => match At::of(item) {
                Ok(at) => branches(&at.repo, text, name == "branch", &sink),
                Err(problem) => return sink.done(Err(problem)),
            },
            _ => {}
        }
        sink.done(Ok(()));
    }

    fn outlook(&self, item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        let settings = self.settings();
        let result = match action {
            "clone" | "new" => new::target(&settings, item, action, values),
            "worktree" | "open" => {
                let Ok(at) = At::of(item) else {
                    return Outlook::default();
                };
                worktree::Plan::new(&at.repo, &settings, values)
                    .map(|plan| plan.open.map_or(plan.path, |open| open.path))
            }
            "switch" => {
                let text = values.get("branch").map_or("", String::as_str);
                let wrong = At::of(item)
                    .ok()
                    .and_then(|at| want::Want::read(&at.repo, text).err());
                return Outlook {
                    wrong: wrong
                        .map(|wrong| ("branch".to_string(), wrong))
                        .into_iter()
                        .collect(),
                    ..Outlook::default()
                };
            }
            _ => return Outlook::default(),
        };
        match result {
            Ok(path) => Outlook {
                result: paths::show(&path),
                wrong: Vec::new(),
            },
            Err((field, wrong)) => Outlook {
                result: String::new(),
                wrong: vec![(field.to_string(), wrong)],
            },
        }
    }
}

/// Branches that contain the text: first those that this disk knows, then
/// also those that only the remote has.
fn branches(repo: &Repo, text: &str, new: bool, sink: &Sink<Vec<Suggestion>>) {
    let checkouts = repo.checkouts().unwrap_or_default();
    let open = |branch: &str| checkouts.iter().find(|one| one.branch() == Some(branch));
    let text = text.to_lowercase();
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    let mut add = |remote: Option<&str>, branch: &str| {
        if !branch.to_lowercase().contains(&text) && !text.ends_with(&branch.to_lowercase()) {
            return;
        }
        if !seen.insert(branch.to_string()) || found.len() == MOST {
            return;
        }
        let value = match remote {
            // As the start of a new branch, both have their own meaning.
            Some(remote) => format!("{remote}/{branch}"),
            None => branch.to_string(),
        };
        let about = match (open(branch), remote) {
            (Some(one), _) if new => format!("open in {}", paths::show(&one.path)),
            (_, Some(remote)) => format!("on {remote}"),
            _ => "here".to_string(),
        };
        found.push(Suggestion {
            label: branch.to_string(),
            value,
            about,
            icon: Some(Icon::Glyph(BRANCH.to_string())),
        });
    };
    for name in repo.refs("refs/heads/") {
        add(None, name.trim_start_matches("refs/heads/"));
    }
    for name in repo.refs("refs/remotes/") {
        if let Some((remote, branch)) = name.trim_start_matches("refs/remotes/").split_once('/') {
            add(Some(remote), branch);
        }
    }
    let Some(remote) = repo.remote_name() else {
        return sink.put(found);
    };
    // Only `found` leaves this function, so the closure must end first.
    let known = found.len();
    sink.put(found.clone());
    let more = Run::at(&repo.common)
        .until(&sink.cancel)
        .read(&["ls-remote", "--heads", remote])
        // Without a network the first answer stays.
        .unwrap_or_default();
    for line in more.lines() {
        let Some((_, branch)) = line.split_once("refs/heads/") else {
            continue;
        };
        if branch.to_lowercase().contains(&text) && !seen.contains(branch) && found.len() < MOST {
            found.push(Suggestion {
                label: branch.to_string(),
                value: format!("{remote}/{branch}"),
                about: format!("on {remote}, not fetched yet"),
                icon: Some(Icon::Glyph(BRANCH.to_string())),
            });
        }
    }
    if found.len() > known {
        sink.put(found);
    }
}

#[cfg(test)]
mod tests;
