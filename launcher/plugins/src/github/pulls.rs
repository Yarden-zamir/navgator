//! Pull requests and issues as items. They say by name what they hang on, so
//! nothing here knows how a clone or a worktree looks.

use super::{
    act::{FROM_ISSUE, FROM_PULL, NUMBER},
    api::{Api, Fault, Kept},
    said::Said,
};
use navgator_core::{
    doc::Tone,
    item::{Icon, Item, ItemId, State},
    plugin::{Action, Cancel, Kind},
};
use navgator_product::{flag, kind};
use serde_json::{json, Value};

pub const PULL: &str = "pull";
pub const ISSUE: &str = "issue";

/// What a question asks about each pull request.
pub const FIELDS: &str = "fragment P on PullRequest{\
    number title url state isDraft isCrossRepository viewerDidAuthor headRefName createdAt \
    updatedAt reviewDecision author{login avatarUrl(size:64)} repository{nameWithOwner} \
    commits(last:1){nodes{commit{statusCheckRollup{state}}}}}";

/// The checks change while the user waits for them.
const YOUNG: i64 = 120;
const MINE: &str = "my open pulls";

pub fn kinds() -> Vec<Kind> {
    vec![
        Kind::new(kind::REPO, "Repo", ""),
        Kind::new(PULL, "Pull request", "\u{f407}").titles(),
        Kind::new(ISSUE, "Issue", "\u{f41b}"),
    ]
}

fn state(tone: Tone, text: &str) -> Option<State> {
    Some(State { tone, text: text.to_string() })
}

fn numbered(node: &Value, full: &str, kind: &str) -> Option<Item> {
    let full = node["repository"]["nameWithOwner"].text().unwrap_or(full);
    if full.is_empty() {
        return None;
    }
    let small = full.to_lowercase();
    let number = node["number"].count();
    let id = ItemId::new(format!("{kind}:github.com/{small}#{number}"));
    let mut item = Item::new(id, kind, node["title"].text().unwrap_or("Without a title"));
    item.prefix = Some(format!("#{number} "));
    item.url = node["url"].text().map(str::to_string);
    item.changed = node["updatedAt"].time();
    item.created = node["createdAt"].time();
    item.icon = node["author"]["avatarUrl"].text().map(|url| Icon::Url(url.to_string()));
    item.facts.insert("number".to_string(), number.to_string());
    item.facts.insert("repo".to_string(), full.to_string());
    if let Some(author) = node["author"]["login"].text() {
        item.facts.insert("author".to_string(), author.to_string());
        item.about = Some(format!("by {author} in {full}"));
    }
    item.on = vec![format!("git:github.com/{small}").into()];
    Some(item)
}

/// `full` is the repo, when the answer does not say it.
pub fn pull(node: &Value, full: &str) -> Option<Item> {
    let mut item = numbered(node, full, PULL)?;
    let repo = item.fact("repo").unwrap_or_default().to_lowercase();
    // The branch of a stranger can have the name of one here.
    let branch = node["headRefName"].text().filter(|_| node["isCrossRepository"] != true);
    let number = node["number"].count();
    let place = branch.map_or_else(|| format!("pr-{number}"), str::to_string);
    item.on.insert(0, format!("branch:github.com/{repo}#{place}").into());
    if let Some(branch) = branch {
        item.facts.insert("branch".to_string(), branch.to_string());
    }
    item.part = true;
    let commit = &node["commits"]["nodes"][0]["commit"];
    let checks = match commit["statusCheckRollup"]["state"].as_str() {
        Some("FAILURE" | "ERROR") => "fail",
        Some("PENDING" | "EXPECTED") => "run",
        Some("SUCCESS") => "pass",
        _ => "",
    };
    let review = match node["reviewDecision"].as_str() {
        Some("APPROVED") => "approved",
        Some("CHANGES_REQUESTED") => "changes",
        _ => "",
    };
    for (key, value) in [("checks", checks), ("review", review)] {
        if !value.is_empty() {
            item.facts.insert(key.to_string(), value.to_string());
        }
    }
    let draft = node["isDraft"] == true;
    let flags = [(draft, "draft"), (node["viewerDidAuthor"] == true, flag::MINE)];
    item.flags = flags.iter().filter(|(yes, _)| *yes).map(|(_, flag)| flag.to_string()).collect();
    item.state = match (node["state"].as_str(), checks, review) {
        (Some("MERGED"), ..) => state(Tone::Purple, "merged"),
        (Some("CLOSED"), ..) => state(Tone::Quiet, "closed"),
        (_, "fail", _) => state(Tone::Bad, "checks fail"),
        (_, _, "changes") => state(Tone::Bad, "changes requested"),
        (_, "run", _) => state(Tone::Wait, "checks run"),
        (_, _, "approved") => state(Tone::Good, "approved"),
        _ if draft => state(Tone::Quiet, "draft"),
        (_, "pass", _) => state(Tone::Good, "checks pass"),
        _ => None,
    };
    Some(item)
}

pub fn issue(node: &Value, full: &str) -> Option<Item> {
    let mut item = numbered(node, full, ISSUE)?;
    item.aside = true;
    // It is about the repo, and does not live in its folder.
    item.on.insert(0, "".into());
    let labels = node["labels"]["nodes"].list().iter();
    item.tags = labels.filter_map(|label| Some(label["name"].text()?.to_string())).collect();
    Some(item)
}

/// The way to a folder for one of these.
pub fn actions(item: &Item) -> Option<Action> {
    let (id, icon, hint) = match item.kind.as_str() {
        PULL => (FROM_PULL, "\u{f407}", "makes a worktree first"),
        ISSUE => (FROM_ISSUE, "\u{f41b}", "makes a worktree first"),
        _ => return None,
    };
    let number = item.fact("number")?;
    Some(
        Action::new(id, "New worktree for it", icon)
            .rank(30)
            .stay()
            .gives(hint)
            .value(NUMBER, number),
    )
}

/// The open pull requests of the user, wherever they are.
pub fn mine(api: &Api, cancel: &Cancel) -> Result<Vec<Item>, Fault> {
    let read = |body: &Value| {
        body["nodes"].list().iter().filter_map(|node| pull(node, "")).collect::<Vec<_>>()
    };
    if let Some(body) = api.young::<Value>(MINE, YOUNG) {
        return Ok(read(&body));
    }
    let query = format!(
        "query($find:String!){{search(type:ISSUE,first:100,query:$find){{nodes{{...P}}}}}} {FIELDS}"
    );
    let find = json!({ "find": "is:open is:pr author:@me archived:false sort:updated-desc" });
    let title = "No news about your pull requests";
    let body = api.about(title, cancel).graph(&query, find, "/search")?;
    api.keep(MINE, &Kept::new(api.now(), body.clone()));
    Ok(read(&body))
}

/// What was known last, for the time until GitHub answers.
pub fn known(api: &Api) -> Vec<Item> {
    let kept = api.kept::<Value>(MINE);
    let nodes = kept.iter().flat_map(|kept| kept.body["nodes"].list());
    nodes.filter_map(|node| pull(node, "")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(state: &str, checks: &str, review: &str, stranger: bool) -> Value {
        json!({
            "number": 12, "title": "Show the moon", "url": "https://github.com/Acorn/Tide/pull/12",
            "state": state, "isDraft": false, "isCrossRepository": stranger,
            "viewerDidAuthor": true, "headRefName": "feat/moon", "reviewDecision": review,
            "author": { "login": "ada" }, "repository": { "nameWithOwner": "Acorn/Tide" },
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "state": checks } } }] },
        })
    }

    // spec: docs/specs/items.md#8
    #[test]
    fn a_pull_request_knows_its_branch_and_how_it_goes() {
        let item = pull(&node("OPEN", "FAILURE", "APPROVED", false), "").expect("an item");
        assert_eq!(item.id.as_str(), "pull:github.com/acorn/tide#12");
        assert_eq!(
            item.on,
            ["branch:github.com/acorn/tide#feat/moon", "git:github.com/acorn/tide"]
        );
        assert!(item.part && item.is(flag::MINE) && item.fact("checks") == Some("fail"));
        let text =
            |node: &Value| pull(node, "").and_then(|item| item.state).map(|state| state.text);
        for (state, checks, review, says) in [
            ("OPEN", "FAILURE", "APPROVED", "checks fail"),
            ("OPEN", "SUCCESS", "CHANGES_REQUESTED", "changes requested"),
            ("OPEN", "SUCCESS", "APPROVED", "approved"),
            ("MERGED", "FAILURE", "", "merged"),
        ] {
            assert_eq!(text(&node(state, checks, review, false)).as_deref(), Some(says));
        }
        let stranger = pull(&node("OPEN", "", "", true), "").expect("an item");
        assert_eq!(stranger.on[0], "branch:github.com/acorn/tide#pr-12", "not our feat/moon");
        assert_eq!(actions(&stranger).expect("a way").values[NUMBER], "12");
    }
}
