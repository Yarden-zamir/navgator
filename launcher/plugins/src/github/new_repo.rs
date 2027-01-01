//! A new repo on GitHub.

use super::{
    act::hand_over,
    api::{Api, Fault},
    lists,
    repo::{id, page, Me, Spot},
    said::Said,
};
use navgator_core::{
    item::Item,
    plugin::{
        typed, Action, Effect, Field, FieldKind, Out, Outcome, Outlook, Reading, Step, Suggestion,
        Values,
    },
    problem::Problem,
};
use navgator_product::git;
use serde_json::json;

pub const ID: &str = "new-repo";
pub const TEMPLATE: &str = "template";
const DAY: i64 = 86_400;

/// `me` is what we know of the user without asking.
pub fn form(me: Option<&Me>, near: Option<&Item>) -> Action {
    let choice = |value: &str, label: &str| Suggestion::new(value).label(label);
    let near = near.and_then(Spot::of);
    let mut owners = Vec::new();
    if let Some(me) = me {
        let makes = me.organizations.iter().filter(|owner| owner.creates);
        owners.push(me.login.as_str());
        owners.extend(makes.map(|owner| owner.login.as_str()));
    }
    let is_near =
        |owner: &&&str| near.as_ref().is_some_and(|near| near.owner().eq_ignore_ascii_case(owner));
    let owner = owners.iter().find(is_near).or(owners.first()).copied().unwrap_or_default();
    let mut fields = Vec::new();
    if owners.len() > 1 {
        let all = owners.iter().map(|owner| choice(owner, owner)).collect();
        fields.push(Field::new("owner", "Owner", FieldKind::Choice(all)).value(owner));
    }
    let seen = vec![choice("private", "Private"), choice("public", "Public")];
    fields.extend([
        Field::new("name", "Name", FieldKind::Text).required().takes([Reading::NAME]),
        Field::new("about", "Description", FieldKind::Text),
        Field::new("seen", "Who can see it", FieldKind::Choice(seen)).value("private"),
        Field::new(TEMPLATE, "Template", FieldKind::Pick).hint("owner/name, or empty"),
        Field::new("readme", "Start with a README", FieldKind::Switch)
            .value("true")
            .only(TEMPLATE, ""),
        Field::new("clone", "Clone it here", FieldKind::Switch).value("true"),
    ]);
    Action::new(ID, "New repo on GitHub", "\u{f408}").fields(fields)
}

/// GitHub would change other letters to `-` without a word.
fn wrong_name(name: &str) -> Option<&'static str> {
    let fine = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.');
    match name {
        "" => Some("It needs a name"),
        _ if !name.chars().all(fine) => Some("Only letters, digits, - _ and . work"),
        _ if name.len() > 100 => Some("At most 100 letters"),
        "." | ".." => Some("GitHub does not allow this name"),
        _ if name.ends_with(".git") => Some("GitHub does not allow this name"),
        _ => None,
    }
}

/// `owner/name`
fn is_full(text: &str) -> bool {
    text.split_once('/').is_some_and(|(owner, name)| [owner, name].map(wrong_name) == [None; 2])
}

fn owner<'a>(me: Option<&'a Me>, values: &'a Values) -> Option<&'a str> {
    let chosen = values.get("owner").filter(|owner| !owner.is_empty());
    chosen.or(me.map(|me| &me.login)).map(String::as_str)
}

pub fn outlook(me: Option<&Me>, is_listed: impl Fn(&str) -> bool, values: &Values) -> Outlook {
    let (name, template) = (typed(values, "name"), typed(values, TEMPLATE));
    let owner = owner(me, values);
    let exists = || owner.is_some_and(|owner| is_listed(&format!("{owner}/{name}")));
    let name_is = wrong_name(name).or_else(|| exists().then_some("This repo exists already"));
    let template_is =
        (!template.is_empty() && !is_full(template)).then_some("Write it as owner/name");
    let wrong = [("name", name_is), (TEMPLATE, template_is)].into_iter();
    Outlook {
        result: format!("github.com/{}/{name}", owner.unwrap_or("you")),
        wrong: wrong.filter_map(|(id, why)| Some((id.to_string(), why?.to_string()))).collect(),
    }
}

pub fn make(api: &Api, values: &Values, out: &Out<Step>) -> Result<Outcome, Fault> {
    let value = |id: &str| typed(values, id);
    let name = value("name");
    let title = format!("No new repo {name}");
    if let Some(reason) = wrong_name(name) {
        return Err(Problem::new(title).because(reason).into());
    }
    let me = lists::me(api, DAY, &out.cancel)?;
    let owner = owner(Some(&me), values).unwrap_or_default();
    let mut body = json!({
        "name": name,
        "description": value("about"),
        "private": value("seen") != "public",
    });
    let path = match value(TEMPLATE) {
        "" => {
            // Without a first commit there is no branch to make a worktree of.
            body["auto_init"] = (value("readme") != "false").into();
            match me.is(owner) {
                true => "user/repos".to_string(),
                false => format!("orgs/{owner}/repos"),
            }
        }
        template if is_full(template) => {
            body["owner"] = owner.into();
            format!("repos/{template}/generate")
        }
        _ => return Err(Problem::new(title).because("Write the template as owner/name").into()),
    };
    out.put(Step::Say(format!("Making {owner}/{name} on GitHub")));
    let made = api.about(&title, &out.cancel).change("POST", &path, Some(body))?;
    // What GitHub made counts, not what we asked for.
    let owner = made["owner"]["login"].text().unwrap_or(owner);
    let full = format!("{owner}/{}", made["name"].text().unwrap_or(name));
    let outcome = Outcome::say(format!("{full} is on GitHub"))
        .changed([id(&full).to_string()])
        .select(id(&full));
    Ok(match value("clone") {
        "false" => outcome,
        _ => {
            let clone = hand_over(git::CLONE, git::ADDRESS, page(&full));
            outcome.then(Effect::Action(Box::new(clone)))
        }
    })
}
