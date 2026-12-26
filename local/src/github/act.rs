//! What can be done with a repo on GitHub, and how to make a new one.

use super::{
    api::{Api, Fault, Why},
    lists::{self, Options},
    repo::{self, Me, Spot},
};
use navgator_core::{
    item::{flag, kind, Icon, Item},
    plugin::{
        git, Action, Cancel, Effect, Field, FieldKind, Outcome, Outlook, Sink, Step, Suggestion,
        Values,
    },
    problem::Problem,
};
use serde_json::{json, Value};

const OPEN: &str = "open";
const CLONE: &str = "clone";
const STAR: &str = "star";
const UNSTAR: &str = "unstar";
const FROM_PULL: &str = "worktree-from-pull";
const FROM_ISSUE: &str = "worktree-from-issue";
const NEW_REPO: &str = "new-repo";
/// Longer branch names help nobody.
const LONGEST_BRANCH: usize = 48;

pub fn actions(item: &Item) -> Vec<Action> {
    let ranked = |id: &str, label: &str, icon: &str, rank| Action {
        rank,
        ..Action::new(id, label, icon)
    };
    let away = item.path.is_none();
    // Away, its page is the quickest way to see it. Here, the editors win.
    let open = ranked(
        OPEN,
        "Open on GitHub",
        "\u{f408}",
        if away { 60 } else { 5 },
    );
    match Spot::of(item) {
        None => Vec::new(),
        Some(Spot::Owner(_)) => vec![open],
        Some(Spot::Repo { .. }) => {
            let mut actions = vec![open];
            if away {
                actions.push(ranked(CLONE, "Clone", "\u{f409}", 50));
            } else {
                let number = |id: &str, label: &str| Field {
                    id: id.to_string(),
                    label: label.to_string(),
                    kind: FieldKind::Pick,
                    hint: "A number or words of the title".to_string(),
                    required: true,
                    ..Field::default()
                };
                actions.push(Action {
                    fields: vec![number("number", "Pull request")],
                    stay: true,
                    ..ranked(
                        FROM_PULL,
                        "New worktree from a pull request",
                        "\u{f407}",
                        -10,
                    )
                });
                actions.push(Action {
                    fields: vec![number("number", "Issue")],
                    stay: true,
                    ..ranked(FROM_ISSUE, "New worktree for an issue", "\u{f41b}", -11)
                });
            }
            if item.kind == kind::REPO {
                actions.push(Action {
                    stay: true,
                    ..match item.is(flag::STARRED) {
                        true => ranked(UNSTAR, "Remove the star", "\u{f41e}", -20),
                        false => ranked(STAR, "Star", "\u{f41e}", -20),
                    }
                });
            }
            actions
        }
    }
}

/// `me` is what we know of the user without asking.
pub fn creators(me: Option<&Me>, near: Option<&Item>) -> Vec<Action> {
    let choice = |value: &str, label: &str| Suggestion {
        value: value.to_string(),
        label: label.to_string(),
        ..Suggestion::default()
    };
    let field = |id: &str, label: &str, kind, value: &str| Field {
        id: id.to_string(),
        label: label.to_string(),
        kind,
        value: value.to_string(),
        ..Field::default()
    };
    let mut owners = Vec::new();
    if let Some(me) = me {
        owners.push(choice(&me.login, &me.login));
        let makes = me.organizations.iter().filter(|owner| owner.creates);
        owners.extend(makes.map(|owner| choice(&owner.login, &owner.login)));
    }
    let near = near.and_then(Spot::of).map(|spot| match spot {
        Spot::Owner(owner) | Spot::Repo { owner, .. } => owner,
    });
    let owner = owners
        .iter()
        .find(|owner| {
            near.as_ref()
                .is_some_and(|near| near.eq_ignore_ascii_case(&owner.value))
        })
        .or(owners.first())
        .map_or("", |owner| owner.value.as_str())
        .to_string();
    let mut fields = Vec::new();
    if owners.len() > 1 {
        fields.push(field("owner", "Owner", FieldKind::Choice(owners), &owner));
    }
    let mut name = field("name", "Name", FieldKind::Text, "");
    name.required = true;
    let mut template = field("template", "Template", FieldKind::Pick, "");
    template.hint = "owner/name, or empty".to_string();
    let seen = vec![choice("private", "Private"), choice("public", "Public")];
    fields.extend([
        name,
        field("about", "Description", FieldKind::Text, ""),
        field("seen", "Who can see it", FieldKind::Choice(seen), "private"),
        template,
        Field {
            only: Some(("template".to_string(), String::new())),
            ..field("readme", "Start with a README", FieldKind::Switch, "true")
        },
        field("clone", "Clone it here", FieldKind::Switch, "true"),
    ]);
    vec![Action {
        fields,
        ..Action::new(NEW_REPO, "New repo on GitHub", "\u{f408}")
    }]
}

pub fn run(
    api: &Api,
    item: Option<&Item>,
    action: &str,
    values: &Values,
    sink: &Sink<Step>,
) -> Result<(), Problem> {
    let value = |id: &str| values.get(id).map_or("", |value| value.trim());
    let then = |effect: Effect| {
        sink.put(Step::Finished(Outcome {
            then: Some(effect),
            ..Outcome::default()
        }));
        Ok(())
    };
    let terminal = |program: &str, args: &[&str]| Effect::Terminal {
        program: Some(program.to_string()),
        args: args.iter().map(|arg| arg.to_string()).collect(),
        folder: None,
    };
    match action {
        // The ways out of a problem.
        "install" => return then(terminal("brew", &["install", "gh"])),
        "sign-in" => {
            return then(terminal(
                "gh",
                &["auth", "login", "--hostname", "github.com"],
            ))
        }
        "scopes" => {
            let scopes = [
                "auth",
                "refresh",
                "--hostname",
                "github.com",
                "--scopes",
                "repo,read:org",
            ];
            return then(terminal("gh", &scopes));
        }
        "open-url" => return then(Effect::OpenUrl(value("url").to_string())),
        NEW_REPO => return new_repo(api, values, sink),
        _ => {}
    }
    let item = item.ok_or_else(|| Problem::new("Select a repo first"))?;
    let spot = Spot::of(item).ok_or_else(|| Problem::new("This is not on GitHub"))?;
    let (owner, name) = match spot {
        Spot::Owner(owner) => return then(Effect::OpenUrl(format!("https://github.com/{owner}"))),
        Spot::Repo { owner, name } => (owner, name),
    };
    let page = format!("https://github.com/{owner}/{name}");
    match action {
        OPEN => then(Effect::OpenUrl(item.url.clone().unwrap_or(page))),
        CLONE => then(hand_over(git::CLONE, [(git::ADDRESS, page)])),
        STAR | UNSTAR => {
            let (method, title, say) = match action == STAR {
                true => ("PUT", format!("{owner}/{name} got no star"), "Starred"),
                false => (
                    "DELETE",
                    format!("{owner}/{name} keeps its star"),
                    "Star removed",
                ),
            };
            let path = format!("user/starred/{owner}/{name}");
            if let Err(fault) = api.change(&title, method, &path, None, &sink.cancel) {
                return fault.end();
            }
            sink.put(Step::Finished(Outcome {
                say: say.to_string(),
                changed: vec![repo::id(&owner, &name).to_string()],
                ..Outcome::default()
            }));
            Ok(())
        }
        FROM_PULL | FROM_ISSUE => {
            let what = Numbered::of(action);
            let node = match what.find(api, &owner, &name, value("number"), &sink.cancel) {
                Ok(node) => node,
                Err(fault) => return fault.end(),
            };
            let (from, branch) = what.start(&node);
            let values = [(git::FROM, from), (git::BRANCH, branch)];
            then(hand_over(git::WORKTREE, values))
        }
        other => Err(Problem::new(format!("GitHub knows no action {other:?}"))),
    }
}

/// Git knows where a clone or a worktree goes, so it shows its own form.
fn hand_over<const N: usize>(id: &str, values: [(&str, String); N]) -> Effect {
    let values = values.into_iter().filter(|(_, value)| !value.is_empty());
    Effect::Action(Box::new(Action {
        id: id.to_string(),
        plugin: git::PLUGIN.to_string(),
        values: values
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
        ..Action::default()
    }))
}

// -------------------------------------------------- pull requests and issues

#[derive(Clone, Copy, PartialEq)]
enum Numbered {
    Pull,
    Issue,
}

impl Numbered {
    fn of(action: &str) -> Self {
        if action == FROM_PULL {
            Self::Pull
        } else {
            Self::Issue
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Pull => "pull request",
            Self::Issue => "issue",
        }
    }

    fn list(self, owner: &str, name: &str) -> String {
        let owner = owner.to_lowercase();
        let name = name.to_lowercase();
        match self {
            Self::Pull => format!("repos/{owner}/{name}/pulls?state=open&per_page=100"),
            Self::Issue => format!("repos/{owner}/{name}/issues?state=open&per_page=100"),
        }
    }

    fn find(
        self,
        api: &Api,
        owner: &str,
        name: &str,
        text: &str,
        cancel: &Cancel,
    ) -> Result<Value, Fault> {
        // `#12`, `12`, its address, or the text of a suggestion.
        let text = text.trim_start_matches('#');
        let end = text.rsplit('/').next().unwrap_or(text);
        let digits = end.split(|ch: char| !ch.is_ascii_digit()).next();
        let word = self.word();
        let Some(number) = digits.and_then(|digits| digits.parse::<u64>().ok()) else {
            return Err(Fault {
                why: Why::Other,
                problem: Problem::new(format!("There is no {word} {text:?}"))
                    .because("Pick one of the list or type its number"),
            });
        };
        let known = api.known(&self.list(owner, name));
        let known = known.and_then(|(list, _)| {
            let list = list.as_array()?;
            list.iter().find(|node| node["number"] == number).cloned()
        });
        if let Some(node) = known {
            return Ok(node);
        }
        let page = match self {
            Self::Pull => "pulls",
            Self::Issue => "issues",
        };
        let path = format!("repos/{owner}/{name}/{page}/{number}");
        api.ask(&format!("Cannot read {word} #{number}"), &path, cancel)
    }

    /// What the worktree starts from and the name of its branch.
    fn start(self, node: &Value) -> (String, String) {
        let number = node["number"].as_u64().unwrap_or_default();
        if self == Self::Issue {
            let title = node["title"].as_str().unwrap_or_default();
            return (String::new(), branch_name(number, title));
        }
        let head = &node["head"];
        let branch = head["ref"].as_str().unwrap_or_default().to_string();
        let home = &node["base"]["repo"]["full_name"];
        if head["repo"]["full_name"] == *home {
            // The branch itself, so a push goes to the pull request.
            return (branch.clone(), branch);
        }
        // A fork can call its branch `main`; ours must stay apart from it.
        (
            format!("pull/{number}/head"),
            format!("pr-{number}-{branch}"),
        )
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
        name.push('-');
        name.push_str(&word.to_lowercase());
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
) -> Result<(), Problem> {
    let typed = values.get(field).map_or("", |value| value.trim());
    let typed = typed.trim_start_matches('#').to_lowercase();
    if (action, field) == (NEW_REPO, "template") {
        let repos = lists::known_repos(api, options);
        let templates = repos.into_iter().filter(|repo| repo.template);
        let templates = templates.map(|repo| Suggestion {
            value: format!("{}/{}", repo.owner, repo.name),
            about: repo.about.unwrap_or_default(),
            icon: repo.avatar.map(Icon::Url),
            ..Suggestion::default()
        });
        let fits = templates.filter(|one| one.value.to_lowercase().contains(&typed));
        sink.put(fits.collect());
        return Ok(());
    }
    let spot = item.and_then(Spot::of);
    let (Some(Spot::Repo { owner, name }), "number") = (spot, field) else {
        return Ok(());
    };
    let what = Numbered::of(action);
    let path = what.list(&owner, &name);
    let show = |list: &Value| {
        let nodes = list.as_array().into_iter().flatten();
        // For GitHub, a pull request is an issue too.
        let nodes = nodes.filter(|node| what == Numbered::Pull || node["pull_request"].is_null());
        let all = nodes.map(|node| Suggestion {
            value: node["number"].to_string(),
            label: format!(
                "#{} {}",
                node["number"],
                node["title"].as_str().unwrap_or("")
            ),
            about: node["user"]["login"].as_str().unwrap_or("").to_string(),
            icon: None,
        });
        let fits = all.filter(|one| one.label.to_lowercase().contains(&typed));
        sink.put(fits.collect());
    };
    let known = api.known(&path);
    if let Some((list, young)) = &known {
        show(list);
        if *young {
            return Ok(());
        }
    }
    let title = format!("No list of the {}s of {owner}/{name}", what.word());
    match api.ask(&title, &path, &sink.cancel) {
        Ok(list) if known.is_none_or(|(have, _)| have != list) => show(&list),
        Ok(_) => {}
        Err(fault) => return fault.end(),
    }
    Ok(())
}

// ---------------------------------------------------------------- new repo

/// GitHub would change other letters to `-` without a word.
fn wrong_name(name: &str) -> Option<&'static str> {
    let fine = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.');
    if name.is_empty() {
        Some("It needs a name")
    } else if !name.chars().all(fine) {
        Some("Only letters, digits, - _ and . work")
    } else if name.len() > 100 {
        Some("At most 100 letters")
    } else if name == "." || name == ".." || name.ends_with(".git") {
        Some("GitHub does not allow this name")
    } else {
        None
    }
}

fn owner_of(me: Option<&Me>, values: &Values) -> Option<String> {
    let chosen = values.get("owner").filter(|owner| !owner.is_empty());
    chosen.cloned().or_else(|| Some(me?.login.clone()))
}

pub fn outlook(
    me: Option<&Me>,
    listed: impl Fn(&str, &str) -> bool,
    action: &str,
    values: &Values,
) -> Outlook {
    if action != NEW_REPO {
        return Outlook::default();
    }
    let name = values.get("name").map_or("", |name| name.trim());
    let owner = owner_of(me, values);
    let mut wrong = Vec::new();
    if let Some(reason) = wrong_name(name) {
        wrong.push(("name".to_string(), reason.to_string()));
    } else if owner.as_ref().is_some_and(|owner| listed(owner, name)) {
        wrong.push(("name".to_string(), "This repo exists already".to_string()));
    }
    let template = values.get("template").map_or("", |text| text.trim());
    if !template.is_empty() && split(template).is_none() {
        wrong.push(("template".to_string(), "Write it as owner/name".to_string()));
    }
    let owner = owner.unwrap_or_else(|| "you".to_string());
    Outlook {
        result: format!("github.com/{owner}/{name}"),
        wrong,
    }
}

fn split(full: &str) -> Option<(&str, &str)> {
    let (owner, name) = full.split_once('/')?;
    let fine = wrong_name(owner).is_none() && wrong_name(name).is_none();
    fine.then_some((owner, name))
}

fn new_repo(api: &Api, values: &Values, sink: &Sink<Step>) -> Result<(), Problem> {
    let value = |id: &str| values.get(id).map_or("", |value| value.trim());
    let name = value("name");
    let title = format!("No new repo {name}");
    if let Some(reason) = wrong_name(name) {
        return Err(Problem::new(title).because(reason));
    }
    let me = match lists::me(api, 86_400, &sink.cancel) {
        Ok(me) => me,
        Err(fault) => return fault.end(),
    };
    let owner = owner_of(Some(&me), values).unwrap_or_default();
    let private = value("seen") != "public";
    let mut body = json!({ "name": name, "description": value("about"), "private": private });
    let path = match value("template") {
        "" => {
            // Without a first commit there is no branch to make a worktree of.
            body["auto_init"] = json!(value("readme") != "false");
            match me.is(&owner) {
                true => "user/repos".to_string(),
                false => format!("orgs/{owner}/repos"),
            }
        }
        template => {
            let (from, template) = split(template)
                .ok_or_else(|| Problem::new(&title).because("Write the template as owner/name"))?;
            body["owner"] = json!(owner);
            format!("repos/{from}/{template}/generate")
        }
    };
    sink.put(Step::Say(format!("Making {owner}/{name} on GitHub")));
    let made = match api.change(&title, "POST", &path, Some(body), &sink.cancel) {
        Ok(made) => made,
        Err(fault) => return fault.end(),
    };
    // What GitHub made counts, not what we asked for.
    let owner = made["owner"]["login"].as_str().unwrap_or(&owner);
    let name = made["name"].as_str().unwrap_or(name);
    let id = repo::id(owner, name);
    let page = format!("https://github.com/{owner}/{name}");
    sink.put(Step::Finished(Outcome {
        say: format!("{owner}/{name} is on GitHub"),
        changed: vec![id.to_string()],
        select: Some(id),
        then: (value("clone") != "false").then(|| hand_over(git::CLONE, [(git::ADDRESS, page)])),
    }));
    Ok(())
}

#[cfg(test)]
mod tests;
