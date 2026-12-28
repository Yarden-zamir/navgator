use super::super::{
    api::Api,
    tape::{desk, hear, reply, Desk, Heard, Tape},
    wire::Broken,
};
use super::*;
use navgator_core::{item::ItemId, plugin::Cancel};
use std::sync::Arc;

const REPO: &str = "repos/acorn/tidepool";

fn item(kind: &str) -> Item {
    let mut item = Item::new(ItemId::path("/code/tidepool"), kind, "tidepool");
    item.url = Some("https://github.com/acorn/tidepool".to_string());
    item.about = Some("From the list".to_string());
    item.facts
        .insert("branch".to_string(), "feat/moon".to_string());
    item
}

struct Room {
    tape: Tape,
    api: Arc<Api>,
    desk: Arc<Desk>,
    pictures: tempfile::TempDir,
}

fn room() -> Room {
    let tape = Tape::default();
    let (api, desk) = desk(&tape);
    let pictures = tempfile::tempdir().expect("a folder");
    Room {
        tape,
        api,
        desk,
        pictures,
    }
}

impl Room {
    fn look(&self, item: &Item, tab: &str) -> Heard<Doc> {
        hear(&Cancel::default(), |sink| {
            let options = Options::default();
            let folder = self.pictures.path();
            sink.done(preview(&self.api, &options, folder, item, tab, &sink));
        })
    }
}

fn answer(body: Value) -> impl Fn(&super::super::wire::Call) -> super::super::wire::Reply {
    move |_| reply(200, &body.to_string())
}

/// All words of a document, to look for some.
fn words(doc: &Doc) -> String {
    serde_json::to_string(doc).expect("our own types are JSON")
}

fn readme(text: &str) -> Value {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut content = String::new();
    for three in text.as_bytes().chunks(3) {
        let bits = three
            .iter()
            .chain(&[0, 0])
            .take(3)
            .fold(0_u32, |bits, byte| bits << 8 | u32::from(*byte));
        for at in 0..=three.len() {
            content.push(LETTERS[(bits >> (18 - 6 * at) & 63) as usize] as char);
        }
    }
    json!({
        "path": "README.md",
        "html_url": "https://github.com/acorn/tidepool/blob/main/README.md",
        "content": content,
    })
}

#[test]
fn the_page_shows_what_is_known_and_grows() {
    let room = room();
    let repo = json!({"description": "Tide charts", "language": "Rust", "stargazers_count": 7,
        "default_branch": "main", "topics": ["sea"], "homepage": "tides.example.com",
        "license": {"spdx_id": "MIT"}, "private": false});
    room.tape.on(REPO, answer(repo));
    room.tape.on(
        &format!("{REPO}/readme"),
        answer(readme("# Tides\n![a](x.png)")),
    );
    let heard = room.look(&item("repo"), PAGE);
    assert_eq!(heard.end(), &Ok(()));
    assert!(
        words(&heard.items[0]).contains("From the list"),
        "before any answer"
    );
    assert_eq!(heard.items.len(), 3, "each answer shows when it is here");
    let last = words(&heard.items[2]);
    for word in [
        "acorn/tidepool",
        "Tide charts",
        "MIT",
        "#sea",
        "tides.example.com",
        "/raw/main/x.png",
    ] {
        assert!(last.contains(word), "{word} is in {last}");
    }
    // The next time it is all there at once, and young: no question.
    room.tape.forget_calls();
    let again = room.look(&item("repo"), PAGE);
    assert_eq!(again.items, [heard.items[2].clone()]);
    assert!(room.tape.calls().is_empty());
    // Later it asks, and the same answer draws nothing new.
    room.desk.wait(100);
    let later = room.look(&item("repo"), PAGE);
    assert_eq!((later.items.len(), room.tape.calls().len()), (1, 2));
    // Without a connection the page stays, with the reason.
    room.desk.wait(100);
    room.tape
        .break_with(Some(Broken::Network("offline".to_string())));
    let broken = room.look(&item("repo"), PAGE);
    assert_eq!(broken.items[0], again.items[0]);
    assert_eq!(broken.end(), &Ok(()), "what is known is no failure");
    let said = words(&broken.items[1]);
    assert!(said.contains("No connection to GitHub: offline. This is from 1m ago."));
    assert!(said.contains("MIT"), "{said}");
}

/// REST says that it takes no more, and for how long.
fn used_up(room: &Room, paths: &[String]) {
    let until = (room.api.now() + 2_280).to_string();
    for path in paths {
        let until = until.clone();
        room.tape.on(path, move |_| {
            let mut reply = reply(
                403,
                r#"{"message":"API rate limit exceeded for user ID 1."}"#,
            );
            reply.heads = vec![
                ("x-ratelimit-remaining".to_string(), "0".to_string()),
                ("x-ratelimit-reset".to_string(), until.clone()),
            ];
            reply
        });
    }
}

#[test]
fn the_page_and_the_checks_have_a_second_way() {
    let room = room();
    let commit = format!("{REPO}/commits/feat%2Fmoon");
    used_up(
        &room,
        &[
            REPO.to_string(),
            format!("{REPO}/readme"),
            format!("{commit}/check-runs?per_page=100"),
            format!("{commit}/status?per_page=100"),
        ],
    );
    room.tape.on("graphql", |call| {
        let query = call.body.as_ref().expect("a question")["query"].to_string();
        let part = if query.contains("statusCheckRollup") {
            json!({"object": {"oid": "1", "statusCheckRollup": {"contexts": {"totalCount": 2, "nodes": [
                {"__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE"},
                {"__typename": "StatusContext", "context": "deploy", "state": "SUCCESS"},
            ]}}}})
        } else if query.contains("isTruncated") {
            json!({"url": "https://github.com/acorn/tidepool", "defaultBranchRef": {"name": "main"},
                "f0": null, "f1": {"text": "# Tides\n![a](x.png)", "isTruncated": false}})
        } else {
            json!({"description": "Tide charts", "stargazerCount": 7, "licenseInfo": {"spdxId": "MIT"},
                "issues": {"totalCount": 2}, "pullRequests": {"totalCount": 1}, "isPrivate": false,
                "repositoryTopics": {"nodes": [{"topic": {"name": "sea"}}]}})
        };
        reply(200, &json!({"data": {"repository": part}}).to_string())
    });
    let heard = room.look(&item("repo"), PAGE);
    assert_eq!(heard.end(), &Ok(()));
    let last = words(heard.items.last().expect("a page"));
    for word in [
        "Tide charts",
        "MIT",
        "#sea",
        "\"3\"",
        "# Tides",
        "/raw/main/x.png",
    ] {
        assert!(last.contains(word), "{word} is in {last}");
    }
    assert!(!last.contains("no more requests"), "{last}");
    let heard = room.look(&item("worktree"), CHECKS);
    assert_eq!(heard.end(), &Ok(()));
    let rows = rows(&heard.items[0]);
    let names = rows[0].1.iter().map(|row| row.text.as_str());
    assert_eq!(names.collect::<Vec<_>>(), ["test", "deploy"]);
}

#[test]
fn with_both_ways_closed_the_page_says_so_quietly() {
    let room = room();
    let paths = [REPO, &format!("{REPO}/readme"), "graphql"].map(str::to_string);
    used_up(&room, &paths);
    let heard = room.look(&item("repo"), PAGE);
    assert_eq!(heard.end(), &Ok(()));
    let last = words(heard.items.last().expect("a page"));
    assert!(last.contains("From the list"), "{last}");
    assert!(
        last.contains("GitHub takes no more requests for 38 minutes\""),
        "{last}"
    );
    // A list that nobody has seen yet cannot show anything else.
    assert!(room.look(&item("repo"), PULLS).end().is_err());
}

#[test]
fn a_repo_without_a_readme_says_so() {
    let room = room();
    room.tape.on(REPO, answer(json!({"private": false})));
    let heard = room.look(&item("repo"), PAGE);
    assert_eq!(heard.end(), &Ok(()));
    let last = heard.items.last().expect("a page");
    assert!(words(last).contains("No README"));
}

#[test]
fn pictures_of_a_private_repo_come_from_the_disk() {
    let room = room();
    room.tape.on(REPO, answer(json!({"private": true})));
    let text = "![a](docs/tide.png) ![b](gone.png)";
    room.tape
        .on(&format!("{REPO}/readme"), answer(readme(text)));
    room.tape
        .on("repos/acorn/tidepool/contents/docs/tide.png", |call| {
            assert_eq!(call.accept, Some("application/vnd.github.raw"));
            reply(200, "picture")
        });
    let heard = room.look(&item("repo"), PAGE);
    assert_eq!(heard.end(), &Ok(()));
    let last = words(heard.items.last().expect("a page"));
    let start = last.find("file://").expect("a picture on this disk") + 7;
    let end = start + last[start..].find(')').expect("the end of the link");
    assert_eq!(
        fs::read_to_string(&last[start..end]).expect("the file"),
        "picture"
    );
    assert!(
        last.contains("/raw/main/gone.png"),
        "a missing one stays as it is"
    );
}

fn pull(number: u64, more: Value) -> Value {
    let mut pull = json!({
        "number": number, "title": "Moon", "url": format!("https://example.com/{number}"),
        "state": "OPEN", "isDraft": false, "viewerDidAuthor": false,
        "updatedAt": "2026-12-26T13:46:40Z", "author": {"login": "bo"},
        "commits": {"nodes": [{"commit": {"statusCheckRollup": null}}]}
    });
    let more = more.as_object().expect("an object").clone();
    pull.as_object_mut().expect("an object").extend(more);
    pull
}

fn rows(doc: &Doc) -> Vec<(Option<&str>, Vec<&Row>)> {
    let blocks = doc.blocks.iter().filter_map(|block| match block {
        Block::Rows { title, rows } => Some((title.as_deref(), rows.iter().collect())),
        _ => None,
    });
    blocks.collect()
}

#[test]
fn the_pull_request_of_the_branch_comes_first() {
    let room = room();
    let fails = json!({"nodes": [{"commit": {"statusCheckRollup": {"state": "FAILURE"}}}]});
    let mine = pull(4, json!({"commits": fails, "reviewDecision": "APPROVED"}));
    let body = json!({"data": {"repository": {
        "here": {"nodes": [
            pull(9, json!({"isCrossRepository": true})),
            pull(8, json!({"state": "CLOSED"})),
            mine.clone(),
        ]},
        "open": {"totalCount": 45, "nodes": [
            pull(5, json!({})), mine, pull(6, json!({"viewerDidAuthor": true, "isDraft": true}))
        ]}
    }}});
    room.tape.on("graphql", answer(body));
    let heard = room.look(&item("worktree"), PULLS);
    assert_eq!(heard.end(), &Ok(()));
    let rows = rows(&heard.items[0]);
    let titles = rows.iter().map(|(title, rows)| (*title, rows.len()));
    let expected = [
        (Some("This branch"), 1),
        (Some("Yours"), 1),
        (Some("Open"), 1),
        (None, 1),
    ];
    assert_eq!(titles.collect::<Vec<_>>(), expected);
    let first = rows[0].1[0];
    assert_eq!((first.text.as_str(), first.tone), ("#4 Moon", Tone::Bad));
    assert_eq!(
        first.about.as_deref(),
        Some("checks fail · approved · bo · 2h")
    );
    assert_eq!(rows[1].1[0].about.as_deref(), Some("draft · bo · 2h"));
    assert_eq!(rows[3].1[0].text, "42 more on GitHub");
    let asked = room.tape.calls()[0].body.clone().expect("a question");
    assert_eq!(asked["variables"]["branch"], "feat/moon");
    // A repo stands for no branch.
    room.look(&item("repo"), PULLS);
    let asked = room.tape.calls()[1].body.clone().expect("a question");
    assert_eq!(asked["variables"]["one"], false);
}

#[test]
fn issues_show_or_say_why_not() {
    let room = room();
    let issue = json!({"number": 9, "title": "Wet", "url": "https://example.com/9",
        "updatedAt": "2026-12-26T13:46:40Z", "author": null, "comments": {"totalCount": 1},
        "labels": {"nodes": [{"name": "bug"}]}, "assignees": {"nodes": []}});
    let with = |repo: Value| answer(json!({"data": {"repository": repo}}));
    let list = json!({"hasIssuesEnabled": true, "issues": {"totalCount": 1, "nodes": [issue]}});
    room.tape.on("graphql", with(list));
    let heard = room.look(&item("repo"), ISSUES);
    let rows = rows(&heard.items[0]);
    assert_eq!(rows[0].1[0].about.as_deref(), Some("bug · 1 comment · 2h"));
    room.desk.wait(100);
    room.tape
        .on("graphql", with(json!({"hasIssuesEnabled": false})));
    let heard = room.look(&item("repo"), ISSUES);
    assert!(words(&heard.items[1]).contains("no issues page"));
}

#[test]
fn failed_checks_come_first() {
    let room = room();
    let commit = format!("{REPO}/commits/feat%2Fmoon");
    let run = |name: &str, status: &str, conclusion: Value| {
        json!({"name": name, "status": status, "conclusion": conclusion,
            "started_at": "2026-12-26T13:00:00Z", "completed_at": "2026-12-26T13:02:05Z"})
    };
    let runs = json!({"total_count": 104, "check_runs": [
        run("fmt", "completed", json!("success")),
        run("docs", "completed", json!("skipped")),
        run("lint", "in_progress", Value::Null),
        run("test", "completed", json!("failure")),
    ]});
    let states =
        json!({"statuses": [{"state": "success", "context": "deploy", "description": "ok"}]});
    room.tape
        .on(&format!("{commit}/check-runs?per_page=100"), answer(runs));
    room.tape
        .on(&format!("{commit}/status?per_page=100"), answer(states));
    let heard = room.look(&item("worktree"), CHECKS);
    assert_eq!(heard.end(), &Ok(()));
    let rows = rows(&heard.items[0]);
    assert_eq!(rows[1].1[0].text, "100 more on GitHub");
    let names = rows[0]
        .1
        .iter()
        .map(|row| row.text.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["test", "lint", "fmt", "deploy", "docs"]);
    assert_eq!(rows[0].1[0].about.as_deref(), Some("2m 5s"));
    let all = words(&heard.items[0]);
    for word in ["1 failed", "1 running", "2 passed", "1 skipped"] {
        assert!(all.contains(word), "{word}");
    }
    room.tape.forget_calls();
    assert_eq!(room.look(&item("worktree"), CHECKS).items, heard.items);
    assert!(room.tape.calls().is_empty(), "young");
}

#[test]
fn a_branch_that_was_never_pushed_has_no_checks() {
    let room = room();
    let heard = room.look(&item("worktree"), CHECKS);
    assert_eq!(heard.end(), &Ok(()));
    assert!(words(&heard.items[0]).contains("feat/moon is not on GitHub"));
}

#[test]
fn an_owner_shows_its_latest_repos() {
    let room = room();
    let repo = super::super::repo::tests::node("acorn", "tidepool", "2026-12-26T13:46:40Z");
    room.tape.on(
        "graphql",
        answer(json!({"data": {"repositoryOwner": {
            "login": "acorn", "name": "Acorn", "description": "Trees",
            "repositories": {"totalCount": 80, "nodes": [repo]}
        }}})),
    );
    let mut group = Item::new(ItemId::new("github:acorn"), "group", "acorn");
    group.url = Some("https://github.com/acorn".to_string());
    assert_eq!(tabs(&group).len(), 1);
    let heard = room.look(&group, PAGE);
    assert_eq!(heard.end(), &Ok(()));
    let all = words(&heard.items[0]);
    assert!(all.contains("Trees") && all.contains("80 repos"), "{all}");
    let url = Link::Url("https://github.com/acorn/tidepool".to_string());
    assert_eq!(
        rows(&heard.items[0])[0].1[0].to,
        Some(url),
        "it is not in the list"
    );
}

#[test]
fn only_things_on_github_have_these_tabs() {
    assert_eq!(tabs(&item("worktree")).len(), 4);
    assert!(tabs(&Item::new(ItemId::path("/x"), "repo", "x")).is_empty());
}
