//! What can be done with a repo on GitHub.

use super::{
    api::{Api, Fault, YOUNG},
    lists::{self, Options},
    new_repo, pulls,
    repo::{id, page, Spot},
    said::Said,
};
use navgator_core::{
    item::{Icon, Item, ItemId},
    plugin::{Action, Cancel, Effect, Field, FieldKind, Outcome, Sink, Step, Suggestion, Values},
    problem::Problem,
};
use navgator_product::{flag, git, kind};
use serde_json::Value;

const OPEN: &str = "open";
const STAR: &str = "star";
const UNSTAR: &str = "unstar";
pub const FROM_PULL: &str = "worktree-from-pull";
pub const FROM_ISSUE: &str = "worktree-from-issue";
pub const NUMBER: &str = "number";
/// Longer branch names help nobody.
const LONGEST_BRANCH: usize = 48;

pub fn actions(item: &Item) -> Vec<Action> {
    let away = item.path.is_none();
    // Away, its page is the quickest way to see it. Here, the editors win.
    let open = Action::new(OPEN, "Open on GitHub", "\u{f408}").rank(if away { 60 } else { 5 });
    match Spot::of(item) {
        None => return Vec::new(),
        Some(Spot::Owner(_)) => return vec![open],
        Some(Spot::Repo(_)) => {}
    }
    let mut actions = vec![open];
    if let Some(own) = pulls::actions(item) {
        actions.push(own);
        return actions;
    }
    // The clone is an action of git, whoever has the repo.
    if !away {
        let number = |label: &str| {
            let hint = "A number or words of the title";
            [Field::new(NUMBER, label, FieldKind::Pick).hint(hint).required()]
        };
        actions.extend([
            Action::new(FROM_PULL, "New worktree from a pull request", "\u{f407}")
                .rank(-10)
                .stay()
                .fields(number("Pull request")),
            Action::new(FROM_ISSUE, "New worktree for an issue", "\u{f41b}")
                .rank(-11)
                .stay()
                .fields(number("Issue")),
        ]);
    }
    if item.kind == kind::REPO {
        let (id, label) = match item.is(flag::STARRED) {
            true => (UNSTAR, "Remove the star"),
            false => (STAR, "Star"),
        };
        actions.push(Action::new(id, label, "\u{f41e}").rank(-20).stay());
    }
    actions
}

pub fn value<'a>(values: &'a Values, id: &str) -> &'a str {
    values.get(id).map_or("", |value| value.trim())
}

pub fn run(
    api: &Api,
    item: Option<&Item>,
    action: &str,
    values: &Values,
    sink: &Sink<Step>,
) -> Result<Outcome, Fault> {
    let terminal = |line: &str| {
        let mut words = line.split(' ').map(str::to_string);
        let effect =
            Effect::Terminal { program: words.next(), args: words.collect(), folder: None };
        Ok(Outcome::default().then(effect))
    };
    let browse = |url: String| Ok(Outcome::default().then(Effect::OpenUrl(url)));
    match action {
        // The ways out of a problem.
        "install" => return terminal("brew install gh"),
        "sign-in" => return terminal("gh auth login --hostname github.com"),
        "scopes" => {
            return terminal("gh auth refresh --hostname github.com --scopes repo,read:org")
        }
        "open-url" => return browse(value(values, "url").to_string()),
        new_repo::ID => return new_repo::make(api, values, sink),
        _ => {}
    }
    let item = item.ok_or_else(|| Problem::new("Select a repo first"))?;
    let full = match Spot::of(item).ok_or_else(|| Problem::new("This is not on GitHub"))? {
        Spot::Owner(owner) => return browse(page(&owner)),
        Spot::Repo(full) => full,
    };
    let star = |method, title: String, say: &str| {
        let path = format!("user/starred/{full}");
        api.about(&title, &sink.cancel).change(method, &path, None)?;
        Ok(Outcome::say(say).changed([id(&full).to_string()]))
    };
    match action {
        OPEN => browse(item.url.clone().unwrap_or_else(|| page(&full))),
        STAR => star("PUT", format!("{full} got no star"), "Starred"),
        UNSTAR => star("DELETE", format!("{full} keeps its star"), "Star removed"),
        FROM_PULL | FROM_ISSUE => {
            let what = Numbered::of(action);
            let node = what.find(api, &full, value(values, NUMBER), &sink.cancel)?;
            let branch = what.branch(&node);
            Ok(Outcome::default().then(match hand_over(git::WORKTREE, git::BRANCH, branch) {
                // The worktree is for the repo, whatever this began with.
                Effect::Action(action) => {
                    let on = ItemId::new(format!("git:github.com/{}", full.to_lowercase()));
                    Effect::Action(Box::new(Action { on: Some(on), ..*action }))
                }
                effect => effect,
            }))
        }
        other => Err(Problem::new(format!("GitHub knows no action {other:?}")).into()),
    }
}

/// Git knows where a clone or a worktree goes, so it shows its own form.
pub fn hand_over(id: &str, field: &str, value: String) -> Effect {
    let action = Action { id: id.to_string(), ..Action::default() };
    Effect::Action(Box::new(action.of(git::PLUGIN).value(field, value)))
}

/// Pull requests and issues.
#[derive(Clone, Copy, PartialEq)]
enum Numbered {
    Pull,
    Issue,
}

impl Numbered {
    fn of(action: &str) -> Self {
        match action {
            FROM_PULL => Self::Pull,
            _ => Self::Issue,
        }
    }

    /// For a person, and in the paths of GitHub.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Pull => ("pull request", "pulls"),
            Self::Issue => ("issue", "issues"),
        }
    }

    fn list(self, full: &str) -> String {
        let (_, path) = self.names();
        format!("repos/{}/{path}?state=open&per_page=100", full.to_lowercase())
    }

    fn find(self, api: &Api, full: &str, text: &str, cancel: &Cancel) -> Result<Value, Fault> {
        let (word, path) = self.names();
        // `#12`, `12`, its address, or the text of a suggestion.
        let text = text.trim_start_matches('#');
        let end = text.rsplit('/').next().unwrap_or(text);
        let digits = end.split(|ch: char| !ch.is_ascii_digit()).next().unwrap_or_default();
        let number = digits.parse::<u64>().map_err(|_| {
            Problem::new(format!("There is no {word} {text:?}"))
                .because("Pick one of the list or type its number")
        })?;
        let known = api.kept::<Vec<Value>>(&self.list(full)).map(|kept| kept.body);
        let known = known.into_iter().flatten().find(|node| node["number"] == number);
        if let Some(node) = known {
            return Ok(node);
        }
        let title = format!("Cannot read {word} #{number}");
        api.about(&title, cancel).get(&format!("repos/{full}/{path}/{number}"))
    }

    /// The branch of the worktree, in the words of git.
    fn branch(self, node: &Value) -> String {
        let number = node["number"].count();
        if self == Self::Issue {
            return branch_name(number, node["title"].text().unwrap_or_default());
        }
        let head = &node["head"];
        let is_here = head["repo"]["full_name"] == node["base"]["repo"]["full_name"];
        match head["ref"].text() {
            // The branch itself, so a push goes to the pull request.
            Some(branch) if is_here => branch.to_string(),
            _ => format!("#{number}"),
        }
    }
}

/// `12-fix-the-tides`
fn branch_name(number: u64, title: &str) -> String {
    let mut name = number.to_string();
    let words = title.split(|ch: char| !ch.is_alphanumeric());
    for word in words.filter(|word| !word.is_empty()) {
        if name.len() + word.len() >= LONGEST_BRANCH {
            break;
        }
        name = format!("{name}-{}", word.to_lowercase());
    }
    name
}

pub fn suggest(
    api: &Api,
    options: &Options,
    item: Option<&Item>,
    action: &str,
    field: &str,
    values: &Values,
    sink: &Sink<Vec<Suggestion>>,
) -> Result<(), Fault> {
    let typed = value(values, field).trim_start_matches('#').to_lowercase();
    if (action, field) == (new_repo::ID, new_repo::TEMPLATE) {
        let templates = lists::known_repos(api, options).into_values().filter(|repo| repo.template);
        let fits = templates.filter(|repo| repo.full().to_lowercase().contains(&typed));
        let fits = fits.map(|repo| Suggestion {
            icon: repo.avatar.clone().map(Icon::Url),
            ..Suggestion::new(repo.full()).about(repo.about.unwrap_or_default())
        });
        sink.put(fits.collect());
        return Ok(());
    }
    let (Some(Spot::Repo(full)), NUMBER) = (item.and_then(Spot::of), field) else {
        return Ok(());
    };
    let what = Numbered::of(action);
    let show = |list: &Value| {
        // For GitHub, a pull request is an issue too.
        let is_pull = |node: &Value| !node["pull_request"].is_null();
        let nodes = list.list().iter().filter(|node| what == Numbered::Pull || !is_pull(node));
        let all = nodes.map(|node| {
            let title = node["title"].text().unwrap_or_default();
            Suggestion::new(node["number"].to_string())
                .label(format!("#{} {title}", node["number"]))
                .about(node["user"]["login"].text().unwrap_or_default())
        });
        sink.put(all.filter(|one| one.label.to_lowercase().contains(&typed)).collect());
    };
    let path = what.list(&full);
    let known = api.kept::<Value>(&path);
    if let Some(kept) = &known {
        show(&kept.body);
        if api.is_young(kept.at, YOUNG) {
            return Ok(());
        }
    }
    let title = format!("No list of the {}s of {full}", what.names().0);
    let list = api.about(&title, &sink.cancel).get(&path)?;
    if known.is_none_or(|kept| kept.body != list) {
        show(&list);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
