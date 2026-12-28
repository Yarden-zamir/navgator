//! GitHub counts the questions of REST and of GraphQL apart, and everything
//! that uses the login of the user shares both. REST is the first choice,
//! because an answer that did not change costs nothing there. Once it is used
//! up, these get the same thing from GraphQL. The questions name each part as
//! REST does; the functions do the rest.

use super::{
    readme::{encode, unescape},
    said::Said,
};
use serde_json::{json, Value};

pub struct Twin {
    pub query: String,
    pub variables: Value,
    /// Makes the answer of REST from a repo. `None` when there is no such thing.
    pub read: fn(Value) -> Option<Value>,
}

impl Twin {
    /// For the path of a question to REST, when there is one.
    pub fn of(path: &str) -> Option<Self> {
        let mut parts = path.strip_prefix("repos/")?.splitn(3, '/');
        let (owner, name) = (parts.next()?, parts.next()?);
        let rest = parts.next().unwrap_or_default();
        let mut variables = json!({ "owner": owner, "name": name });
        // A variable that nobody uses is a mistake for GitHub.
        let mut more = "";
        let (body, read): (String, fn(Value) -> Option<Value>) = match rest {
            "" => (REPO.to_string(), repo),
            "readme" => (readmes(), readme),
            _ => {
                let (commit, kind) = rest.strip_prefix("commits/")?.split_once('/')?;
                variables["at"] = unescape(commit).into();
                more = ",$at:String!";
                match kind.split('?').next()? {
                    "check-runs" => (CHECKS.to_string(), runs),
                    "status" => (CHECKS.to_string(), states),
                    _ => return None,
                }
            }
        };
        let query = format!(
            "query($owner:String!,$name:String!{more}){{repository(owner:$owner,name:$name){{{body}}}}}"
        );
        Some(Self { query, variables, read })
    }
}

const REPO: &str = "description homepage:homepageUrl stargazers_count:stargazerCount \
    forks_count:forkCount private:isPrivate archived:isArchived is_template:isTemplate \
    pushed_at:pushedAt language:primaryLanguage{name} default_branch:defaultBranchRef{name} \
    license:licenseInfo{spdx_id:spdxId} parent{full_name:nameWithOwner html_url:url} \
    issues(states:OPEN){totalCount} pulls:pullRequests(states:OPEN){totalCount} \
    topics:repositoryTopics(first:20){nodes{topic{name}}}";

fn repo(mut repo: Value) -> Option<Value> {
    // For REST, a pull request is an issue too.
    let count = |key: &str| repo[key]["totalCount"].count();
    repo["open_issues_count"] = (count("issues") + count("pulls")).into();
    for key in ["language", "default_branch"] {
        repo[key] = repo[key]["name"].take();
    }
    let topics = repo["topics"]["nodes"].list().iter().map(|node| node["topic"]["name"].clone());
    repo["topics"] = topics.collect();
    Some(repo)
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

fn readme(repo: Value) -> Option<Value> {
    let files = READMES.iter().enumerate().map(|(at, path)| (path, &repo[format!("f{at}")]));
    let (path, file) = files.into_iter().find(|(_, file)| !file.is_null())?;
    let (url, branch) = (repo["url"].as_str()?, repo["defaultBranchRef"]["name"].as_str()?);
    let page = format!("{url}/blob/{}/{}", encode(branch), encode(path));
    // As with REST, one that is too large has no text.
    let text = if file["isTruncated"] == true { &Value::Null } else { &file["text"] };
    Some(json!({ "path": path, "html_url": page, "text": text }))
}

const CHECKS: &str = "object(expression:$at){...on Commit{oid statusCheckRollup{\
    contexts(first:100){totalCount nodes{\
    ...on CheckRun{name status conclusion started_at:startedAt completed_at:completedAt \
    html_url:detailsUrl} \
    ...on StatusContext{context state description target_url:targetUrl}}}}}}";

/// The runs and the states of older services, which have a `context`.
fn checks(mut repo: Value) -> Option<(Vec<Value>, Vec<Value>, u64)> {
    let mut commit = repo["object"].take();
    commit["oid"].as_str()?;
    let mut all = commit["statusCheckRollup"]["contexts"].take();
    let total = all["totalCount"].count();
    let nodes = serde_json::from_value::<Vec<Value>>(all["nodes"].take()).unwrap_or_default();
    let has = |key| move |node: &Value| node[key].is_string();
    let (states, mut runs): (Vec<_>, Vec<_>) = nodes.into_iter().partition(has("context"));
    // GitHub hides some from the user.
    runs.retain(has("name"));
    Some((runs, states, total))
}

fn runs(repo: Value) -> Option<Value> {
    let (runs, states, total) = checks(repo)?;
    let total = total.saturating_sub(states.len() as u64);
    Some(json!({ "total_count": total, "check_runs": runs }))
}

fn states(repo: Value) -> Option<Value> {
    checks(repo).map(|(_, states, _)| json!({ "statuses": states }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_a_preview_asks_has_a_twin() {
        for (path, at) in [
            ("repos/acorn/tidepool", None),
            ("repos/acorn/tidepool/readme", None),
            ("repos/acorn/tidepool/commits/feat%2Fmoon/check-runs?per_page=100", Some("feat/moon")),
            ("repos/acorn/tidepool/commits/HEAD/status?per_page=100", Some("HEAD")),
        ] {
            let Twin { query, variables, .. } = Twin::of(path).expect(path);
            assert_eq!(query.matches('{').count(), query.matches('}').count(), "{query}");
            assert_eq!(variables["owner"], "acorn");
            assert_eq!(variables["at"].as_str(), at);
            assert_eq!(query.contains("$at"), at.is_some(), "{path}");
        }
        for path in ["user", "repos/a/b/pulls/7", "repos/a/b/contents/x.png"] {
            assert!(Twin::of(path).is_none(), "{path}");
        }
    }
}
