use super::super::{
    tape::{node, reply, Room},
    wire::Broken,
};
use super::*;
use base64::{prelude::BASE64_STANDARD, Engine};
use navgator_core::item::ItemId;

const REPO: &str = "repos/acorn/tidepool";
const README: &str = "repos/acorn/tidepool/readme";
const RUNS: &str = "repos/acorn/tidepool/commits/feat%2Fmoon/check-runs?per_page=100";
const STATES: &str = "repos/acorn/tidepool/commits/feat%2Fmoon/status?per_page=100";

fn item(kind: &str) -> Item {
    Item {
        url: Some("https://github.com/acorn/tidepool".to_string()),
        about: Some("From the list".to_string()),
        facts: [("branch".to_string(), "feat/moon".to_string())].into(),
        ..Item::new(ItemId::path("/code/tidepool"), kind, "tidepool")
    }
}

impl Room {
    /// Everything that a tab showed, when all went well.
    fn docs(&self, kind: &str, tab: &str) -> Vec<Doc> {
        let heard = self.look(&item(kind), tab);
        assert_eq!(heard.end(), &Ok(()));
        heard.items
    }

    fn last(&self, kind: &str, tab: &str) -> Doc {
        self.docs(kind, tab).pop().expect("a document")
    }

    fn has_readme(&self, text: &str) {
        let page = "https://github.com/acorn/tidepool/blob/main/README.md";
        let content = BASE64_STANDARD.encode(text);
        self.says(README, json!({"path": "README.md", "html_url": page, "content": content}));
    }
}

fn text(doc: &Doc) -> String {
    serde_json::to_string(doc).expect("our own types are JSON")
}

fn says(doc: &Doc, words: &[&str]) {
    let text = text(doc);
    for word in words {
        assert!(text.contains(word), "{word} is in {text}");
    }
}

/// The title of each block of rows and what its rows say.
fn rows(doc: &Doc) -> Vec<(&str, Vec<String>)> {
    let blocks = doc.blocks.iter().filter_map(|block| match block {
        Block::Rows { title, rows } => {
            let rows = rows.iter().map(|row| join([Some(&*row.text), row.about.as_deref()]));
            Some((title.as_deref().unwrap_or_default(), rows.collect()))
        }
        Block::Items { title, items } => {
            let rows = items.iter().map(|item| {
                let name = format!("{}{}", item.prefix.as_deref().unwrap_or_default(), item.name);
                let state = item.state.as_ref().map(|state| state.text.as_str());
                let tags = item.tags.join(", ");
                let tags = Some(tags.as_str()).filter(|tags| !tags.is_empty());
                join([Some(&*name), state, tags, item.fact("author")])
            });
            Some((title.as_deref().unwrap_or_default(), rows.collect()))
        }
        _ => None,
    });
    blocks.collect()
}

#[test]
fn the_page_shows_what_is_known_and_grows() {
    let room = Room::new();
    room.says(
        REPO,
        json!({"description": "Tide charts", "language": "Rust", "stargazers_count": 7,
            "default_branch": "main", "topics": ["sea"], "homepage": "tides.example.com",
            "license": {"spdx_id": "MIT"}, "private": false, "parent": {"full_name": "bo/tide"}}),
    );
    room.has_readme("# Tides\n![a](x.png)");
    let docs = room.docs("repo", PAGE);
    says(&docs[0], &["From the list"]);
    assert_eq!(docs.len(), 3, "each answer shows when it is here");
    says(
        &docs[2],
        &[
            "acorn/tidepool",
            "Tide charts",
            "MIT",
            "#sea",
            "tides.example.com",
            "bo/tide",
            "/raw/main/x.png",
        ],
    );
    // The next time it is all there at once, and young: no question.
    room.calls();
    assert_eq!(room.docs("repo", PAGE), docs[2..]);
    assert!(room.calls().is_empty());
    // Later it asks, and the same answer draws nothing new.
    room.wait(100);
    assert_eq!(room.docs("repo", PAGE), docs[2..]);
    assert_eq!(room.calls().len(), 2);
    // Without a connection the page stays, with the reason.
    room.wait(100);
    room.break_with(Broken::Network("offline".to_string()));
    let still = room.docs("repo", PAGE);
    assert_eq!(still[0], docs[2]);
    says(&still[1], &["No connection to GitHub: offline. This is from 1m ago.", "MIT"]);
}

// spec: docs/specs/freshness.md#10
// spec: docs/specs/previews.md#10
#[test]
fn the_page_and_the_checks_have_a_second_way() {
    let room = Room::new();
    for path in [REPO, README, RUNS, STATES] {
        room.used_up(path);
    }
    room.on("graphql", |call| {
        let query = call.body.as_ref().expect("a question")["query"].to_string();
        let part = if query.contains("statusCheckRollup") {
            let nodes = json!([
                {"name": "test", "status": "COMPLETED", "conclusion": "FAILURE"},
                {"context": "deploy", "state": "SUCCESS"},
                {"context": "review", "state": "EXPECTED"},
                null,
            ]);
            let all = json!({"totalCount": 4, "nodes": nodes});
            json!({"object": {"oid": "1", "statusCheckRollup": {"contexts": all}}})
        } else if query.contains("isTruncated") {
            json!({"url": "https://github.com/acorn/tidepool", "defaultBranchRef": {"name": "main"},
                "f0": null, "f1": {"text": "# Tides\n![a](x.png)", "isTruncated": false}})
        } else {
            json!({"description": "Tide charts", "language": {"name": "Rust"},
                "issues": {"totalCount": 2}, "pulls": {"totalCount": 1},
                "topics": {"nodes": [{"topic": {"name": "sea"}}]}})
        };
        reply(200, &json!({"data": {"repository": part}}).to_string())
    });
    let page = room.last("repo", PAGE);
    says(&page, &["Tide charts", "\"Rust\"", "#sea", "\"3\"", "# Tides", "/raw/main/x.png"]);
    assert!(!text(&page).contains("no more requests"));
    let checks = ["test", "review", "deploy"].map(str::to_string).to_vec();
    let more = vec!["1 more on GitHub".to_string()];
    assert_eq!(rows(&room.last("worktree", CHECKS)), [("", checks), ("", more)]);
}

// spec: docs/specs/previews.md#10
#[test]
fn with_both_ways_closed_the_page_says_so_quietly() {
    let room = Room::new();
    for path in [REPO, README, "graphql"] {
        room.used_up(path);
    }
    let page = room.last("repo", PAGE);
    says(&page, &["From the list", "GitHub takes no more requests for 38 minutes\""]);
    // A list that nobody has seen yet cannot show anything else.
    assert!(room.look(&item("repo"), PULLS).end().is_err());
}

#[test]
fn a_readme_can_be_missing_or_have_private_pictures() {
    let room = Room::new();
    room.says(REPO, json!({"private": true}));
    says(&room.last("repo", PAGE), &["No README"]);
    room.has_readme("![a](docs/tide.png) ![b](gone.png)");
    room.on("repos/acorn/tidepool/contents/docs/tide.png", |call| {
        assert_eq!(call.accept, Some("application/vnd.github.raw"));
        reply(200, "picture")
    });
    let page = text(&room.last("repo", PAGE));
    let (_, file) = page.split_once("file://").expect("a picture on this disk");
    let (file, _) = file.split_once(')').expect("the end of the link");
    assert_eq!(std::fs::read_to_string(file).expect("the file"), "picture");
    assert!(page.contains("/raw/main/gone.png"), "a missing one stays as it is");
    room.calls();
    room.wait(100);
    room.docs("repo", PAGE);
    let asked = room.calls().into_iter().filter(|call| call.path.contains("/contents/"));
    let asked = asked.map(|call| call.path).collect::<Vec<_>>();
    assert_eq!(asked, ["repos/acorn/tidepool/contents/gone.png"], "the other one is young");
}

fn pull(number: u64, more: Value) -> Value {
    let mut pull = json!({"number": number, "title": "Moon", "state": "OPEN",
        "updatedAt": "2026-12-26T13:46:40Z", "author": {"login": "bo"}});
    let more = more.as_object().expect("an object").clone();
    pull.as_object_mut().expect("an object").extend(more);
    pull
}

#[test]
fn the_pull_request_of_the_branch_comes_first() {
    let room = Room::new();
    let fails = json!({"nodes": [{"commit": {"statusCheckRollup": {"state": "FAILURE"}}}]});
    let mine = pull(4, json!({"commits": fails, "reviewDecision": "APPROVED"}));
    let here = [
        pull(9, json!({"isCrossRepository": true})),
        pull(8, json!({"state": "CLOSED"})),
        mine.clone(),
    ];
    let yours = pull(6, json!({"viewerDidAuthor": true, "isDraft": true}));
    let open = json!({"totalCount": 45, "nodes": [pull(5, json!({})), mine, yours]});
    room.says("graphql", json!({"data": {"repository": {"here": {"nodes": here}, "open": open}}}));
    let doc = room.last("worktree", PULLS);
    let expected = [
        ("This branch", "#4 Moon · checks fail · bo"),
        ("Yours", "#6 Moon · draft · bo"),
        ("Open", "#5 Moon · bo"),
        ("", "42 more on GitHub"),
    ];
    assert_eq!(rows(&doc), expected.map(|(title, row)| (title, vec![row.to_string()])));
    // A repo stands for no branch.
    room.docs("repo", PULLS);
    let asked = room.calls().into_iter().map(|call| {
        let variables = call.body.expect("a question")["variables"].take();
        (variables["branch"].clone(), variables["one"].clone())
    });
    let expected = [(json!("feat/moon"), json!(true)), (json!(""), json!(false))];
    assert_eq!(asked.collect::<Vec<_>>(), expected);
}

#[test]
fn issues_show_or_say_why_not() {
    let room = Room::new();
    let has = |repo: Value| room.says("graphql", json!({"data": {"repository": repo}}));
    let issue = json!({"number": 9, "title": "Wet", "updatedAt": "2026-12-26T13:46:40Z",
        "comments": {"totalCount": 1}, "labels": {"nodes": [{"name": "bug"}]}});
    has(json!({"hasIssuesEnabled": true, "issues": {"totalCount": 1, "nodes": [issue]}}));
    let open = vec!["#9 Wet · bug".to_string()];
    assert_eq!(rows(&room.last("repo", ISSUES)), [("Open", open)]);
    let gone = Room::new();
    gone.says("graphql", json!({"data": {"repository": null}}));
    let problem = gone.look(&item("repo"), ISSUES).end().clone().expect_err("it is gone");
    assert_eq!(problem.cause.as_deref(), Some("GitHub does not know it"));
    for (repo, why) in [
        (json!({"hasIssuesEnabled": false}), "This repo has no issues page"),
        (json!({"issues": {"totalCount": 0}}), "No open issues"),
    ] {
        room.wait(100);
        has(repo);
        assert_eq!(room.last("repo", ISSUES), Doc::of([Block::note(why)]));
    }
}

#[test]
fn failed_checks_come_first() {
    let room = Room::new();
    let gone = room.last("worktree", CHECKS);
    assert_eq!(gone, Doc::of([Block::note("The branch feat/moon is not on GitHub")]));
    let run = |name: &str, status: &str, conclusion: &str| {
        json!({"name": name, "status": status, "conclusion": conclusion,
            "started_at": "2026-12-26T13:00:00Z", "completed_at": "2026-12-26T13:02:05Z"})
    };
    let runs = [
        run("fmt", "completed", "success"),
        run("docs", "completed", "skipped"),
        run("lint", "in_progress", ""),
        run("test", "completed", "failure"),
    ];
    room.says(RUNS, json!({"total_count": 104, "check_runs": runs}));
    let deploy = json!({"state": "success", "context": "deploy", "description": "ok"});
    room.says(STATES, json!({"statuses": [deploy]}));
    let doc = room.last("worktree", CHECKS);
    let names = ["test · 2m 5s", "lint · 2m 5s", "fmt · 2m 5s", "deploy · ok", "docs · 2m 5s"];
    let more = vec!["100 more on GitHub".to_string()];
    assert_eq!(rows(&doc), [("", names.map(str::to_string).to_vec()), ("", more)]);
    says(&doc, &["1 failed", "1 running", "2 passed", "1 skipped"]);
    room.calls();
    assert_eq!(room.docs("worktree", CHECKS), [doc]);
    assert!(room.calls().is_empty(), "young");
}

#[test]
fn an_owner_shows_its_latest_repos() {
    let room = Room::new();
    let repos = json!({"totalCount": 80, "nodes": [node("acorn/tidepool 2026-12-26")]});
    let owner = json!({"login": "acorn", "description": "Trees", "repositories": repos});
    room.says("graphql", json!({"data": {"repositoryOwner": owner}}));
    let mut group = Item::new(ItemId::new("github:acorn"), "group", "acorn");
    group.url = Some("https://github.com/acorn".to_string());
    let page = room.look(&group, PAGE).last().expect("a page");
    // It is not in the list, so it opens on GitHub.
    says(&page, &["Trees", "80 repos", "https://github.com/acorn/tidepool"]);
}

#[test]
fn only_things_on_github_have_these_tabs() {
    let ids = |item: &Item| tabs(item).into_iter().map(|tab| tab.id).collect::<Vec<_>>();
    assert_eq!(ids(&item("worktree")), [PAGE, PULLS, ISSUES, CHECKS]);
    let mut other = item("group");
    other.url = Some("https://github.com/acorn".to_string());
    assert_eq!(ids(&other), [PAGE]);
    other.url = None;
    assert!(ids(&other).is_empty());
}
