//! GitHub counts the questions of REST and of GraphQL apart, and everything
//! that uses the login of the user shares both. REST is the first choice,
//! because an answer that did not change costs nothing there. Once it is used
//! up, these get the same thing from GraphQL, in the shape of REST.

use super::readme::{encode, unescape};
use serde_json::{json, Map, Value};

pub struct Twin {
    pub query: String,
    pub variables: Value,
    read: fn(&Value) -> Option<Value>,
}

impl Twin {
    /// For the path of a question to REST, when there is one.
    pub fn of(path: &str) -> Option<Self> {
        let mut parts = path.strip_prefix("repos/")?.splitn(3, '/');
        let (owner, name) = (parts.next()?, parts.next()?);
        let rest = parts.next().unwrap_or_default();
        let mut at = String::new();
        let (body, read): (String, fn(&Value) -> Option<Value>) = match rest {
            "" => (REPO.to_string(), repo),
            "readme" => (readmes(), readme),
            _ => {
                let commit = rest.strip_prefix("commits/")?;
                let (name, kind) = commit.split_once('/')?;
                at = unescape(name);
                let read = match kind.split('?').next()? {
                    "check-runs" => runs,
                    "status" => states,
                    _ => return None,
                };
                (CHECKS.to_string(), read)
            }
        };
        // A variable that nobody uses is a mistake for GitHub.
        let more = if at.is_empty() { "" } else { ",$at:String!" };
        let mut variables = json!({ "owner": owner, "name": name });
        if !at.is_empty() {
            variables["at"] = at.into();
        }
        Some(Self {
            query: format!(
                "query($owner:String!,$name:String!{more}){{repository(owner:$owner,name:$name){{{body}}}}}"
            ),
            variables,
            read,
        })
    }

    /// `None` when there is no such thing.
    pub fn read(&self, data: &Value) -> Option<Value> {
        let repo = &data["repository"];
        (!repo.is_null()).then(|| (self.read)(repo)).flatten()
    }
}

const REPO: &str = "description homepageUrl stargazerCount forkCount isPrivate isArchived \
    isTemplate pushedAt primaryLanguage{name} defaultBranchRef{name} licenseInfo{spdxId} \
    issues(states:OPEN){totalCount} pullRequests(states:OPEN){totalCount} \
    parent{nameWithOwner url} repositoryTopics(first:20){nodes{topic{name}}}";

fn repo(repo: &Value) -> Option<Value> {
    let count = |key: &str| repo[key]["totalCount"].as_u64().unwrap_or_default();
    let topics = repo["repositoryTopics"]["nodes"].as_array();
    let topics = topics
        .into_iter()
        .flatten()
        .map(|node| &node["topic"]["name"]);
    let parent = &repo["parent"];
    Some(json!({
        "description": repo["description"],
        "homepage": repo["homepageUrl"],
        "stargazers_count": repo["stargazerCount"],
        "forks_count": repo["forkCount"],
        // For REST, a pull request is an issue too.
        "open_issues_count": count("issues") + count("pullRequests"),
        "private": repo["isPrivate"],
        "archived": repo["isArchived"],
        "is_template": repo["isTemplate"],
        "pushed_at": repo["pushedAt"],
        "language": repo["primaryLanguage"]["name"],
        "default_branch": repo["defaultBranchRef"]["name"],
        "license": { "spdx_id": repo["licenseInfo"]["spdxId"] },
        "parent": { "full_name": parent["nameWithOwner"], "html_url": parent["url"] },
        "topics": topics.collect::<Vec<_>>(),
    }))
}

/// GraphQL has no "the README", so it is asked for the usual names, in the order
/// in which GitHub looks for them.
const READMES: [&str; 11] = [
    ".github/README.md",
    "README.md",
    "Readme.md",
    "readme.md",
    "README.MD",
    "README.markdown",
    "README.rst",
    "README.adoc",
    "README.txt",
    "README",
    "docs/README.md",
];

fn readmes() -> String {
    let files = READMES.iter().enumerate().map(|(at, name)| {
        format!(" f{at}:object(expression:\"HEAD:{name}\"){{...on Blob{{text isTruncated}}}}")
    });
    format!("url defaultBranchRef{{name}}{}", files.collect::<String>())
}

fn readme(repo: &Value) -> Option<Value> {
    let file = |at: usize| Some(&repo[format!("f{at}")]).filter(|file| !file.is_null());
    let (path, file) = READMES
        .iter()
        .enumerate()
        .find_map(|(at, path)| Some((*path, file(at)?)))?;
    let url = repo["url"].as_str()?;
    let branch = repo["defaultBranchRef"]["name"].as_str()?;
    let mut answer = Map::new();
    answer.insert("path".to_string(), path.into());
    let page = format!("{url}/blob/{}/{}", encode(branch), encode(path));
    answer.insert("html_url".to_string(), page.into());
    // As with REST, one that is too large has no text.
    if file["isTruncated"] != true {
        answer.insert("text".to_string(), file["text"].clone());
    }
    Some(answer.into())
}

const CHECKS: &str = "object(expression:$at){...on Commit{oid statusCheckRollup{\
    contexts(first:100){totalCount nodes{__typename \
    ...on CheckRun{name status conclusion startedAt completedAt detailsUrl} \
    ...on StatusContext{context state description targetUrl}}}}}}";

fn contexts<'a>(repo: &'a Value, kind: &'a str) -> Option<impl Iterator<Item = &'a Value>> {
    let commit = &repo["object"];
    commit["oid"].as_str()?;
    let nodes = commit["statusCheckRollup"]["contexts"]["nodes"].as_array();
    let nodes = nodes.into_iter().flatten();
    Some(nodes.filter(move |node| node["__typename"] == kind))
}

fn lower(value: &Value) -> Value {
    value
        .as_str()
        .map_or(Value::Null, |text| text.to_ascii_lowercase().into())
}

fn runs(repo: &Value) -> Option<Value> {
    let runs = contexts(repo, "CheckRun")?.map(|run| {
        json!({
            "name": run["name"],
            "status": lower(&run["status"]),
            "conclusion": lower(&run["conclusion"]),
            "started_at": run["startedAt"],
            "completed_at": run["completedAt"],
            "html_url": run["detailsUrl"],
        })
    });
    let runs = runs.collect::<Vec<_>>();
    let states = contexts(repo, "StatusContext")?.count() as u64;
    let all = &repo["object"]["statusCheckRollup"]["contexts"]["totalCount"];
    let total = all.as_u64().unwrap_or_default().saturating_sub(states);
    Some(json!({ "total_count": total, "check_runs": runs }))
}

fn states(repo: &Value) -> Option<Value> {
    let states = contexts(repo, "StatusContext")?.map(|one| {
        let state = match one["state"].as_str() {
            Some("EXPECTED") => "pending".into(),
            _ => lower(&one["state"]),
        };
        json!({
            "context": one["context"],
            "state": state,
            "description": one["description"],
            "target_url": one["targetUrl"],
        })
    });
    Some(json!({ "statuses": states.collect::<Vec<_>>() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_a_preview_asks_has_a_twin() {
        for path in [
            "repos/acorn/tidepool",
            "repos/acorn/tidepool/readme",
            "repos/acorn/tidepool/commits/feat%2Fmoon/check-runs?per_page=100",
            "repos/acorn/tidepool/commits/HEAD/status?per_page=100",
        ] {
            let twin = Twin::of(path).expect(path);
            let open = twin.query.matches('{').count();
            assert_eq!(open, twin.query.matches('}').count(), "{}", twin.query);
            assert_eq!(twin.variables["owner"], "acorn");
            assert_eq!(
                twin.query.contains("$at"),
                twin.variables["at"].is_string(),
                "{path}"
            );
            assert_eq!(twin.read(&json!({ "repository": null })), None);
        }
        let checks = Twin::of("repos/a/b/commits/feat%2Fmoon/status").expect("one");
        assert_eq!(checks.variables["at"], "feat/moon");
        for path in ["user", "repos/a/b/pulls/7", "repos/a/b/contents/x.png"] {
            assert!(Twin::of(path).is_none(), "{path}");
        }
    }
}
