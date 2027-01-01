use super::super::{
    act::{FROM_ISSUE, FROM_PULL, NUMBER},
    new_repo,
    tape::{node, reply, variables, viewer, Room},
    wire::Broken,
};
use super::*;
use base64::{prelude::BASE64_STANDARD, Engine};
use navgator_core::{
    item::ItemId,
    memory::hear,
    plugin::{values, Action, Cancel, Effect, Outcome, Plugin, Scan, Values},
};

const REPO: &str = "repos/acorn/tidepool";
const README: &str = "repos/acorn/tidepool/readme";
const RUNS: &str = "repos/acorn/tidepool/commits/feat%2Fmoon/check-runs?per_page=100";
const STATES: &str = "repos/acorn/tidepool/commits/feat%2Fmoon/status?per_page=100";
const STARS: &str = "user/starred/acorn/tidepool";

fn item(kind: &str) -> Item {
    Item {
        url: Some("https://github.com/acorn/tidepool".to_string()),
        about: Some("From the list".to_string()),
        facts: values([("branch", "feat/moon")]),
        path: Some("/code/tidepool".to_string()),
        ..Item::new(ItemId::path("/code/tidepool"), kind, "tidepool")
    }
}

/// A page as a person reads it: a line for each block and row, and what is in
/// it with a dot between.
fn read(doc: &Doc) -> String {
    let mut lines = Vec::new();
    for block in &doc.blocks {
        let title = match block {
            Block::Rows { title, .. } | Block::Items { title, .. } => title.clone(),
            _ => None,
        };
        lines.extend(title.map(|title| format!("# {title}")));
        match block {
            Block::Rows { rows, .. } => lines.extend(rows.iter().map(|row| {
                let to = match &row.to {
                    Some(Link::Url(url)) => Some(url.as_str()),
                    _ => None,
                };
                join([Some(&*row.text), row.about.as_deref(), to])
            })),
            Block::Items { items, .. } => lines.extend(items.iter().map(|item| {
                let name = format!("{}{}", item.prefix.as_deref().unwrap_or_default(), item.name);
                let state = item.state.as_ref().map(|state| &*state.text);
                join([Some(&*name), state, Some(&item.tags.join(", ")), item.fact("author")])
            })),
            Block::Facts { facts } => {
                lines.push(facts.iter().map(|fact| &*fact.text).collect::<Vec<_>>().join(" · "));
            }
            Block::Title { text } | Block::Note { text } | Block::Markdown { text, .. } => {
                lines.push(text.clone());
            }
            other => panic!("no such block here: {other:?}"),
        }
    }
    lines.join("\n")
}

impl Room {
    /// Each state of a tab.
    fn tab(&self, kind: &str, tab: &str) -> Vec<String> {
        self.look(&item(kind), tab).expect("it ends well").iter().map(read).collect()
    }

    fn last(&self, kind: &str, tab: &str) -> String {
        self.tab(kind, tab).pop().expect("a page")
    }

    fn has_readme(&self, text: &str) {
        let page = "https://github.com/acorn/tidepool/blob/main/README.md";
        let content = BASE64_STANDARD.encode(text);
        self.says(README, json!({"path": "README.md", "html_url": page, "content": content}));
    }
}

const TIDES: &str = "acorn/tidepool
Tide charts
Rust · 7 · 2 · 3 · main · 1h · MIT · archived · #sea
tides.example.com · https://tides.example.com
Fork of bo/tide · https://github.com/bo/tide
# Tides
![a](https://github.com/acorn/tidepool/raw/main/x.png)";

// spec: docs/specs/freshness.md#9,10
// spec: docs/specs/previews.md#10
#[test]
fn the_page_grows_stays_young_and_has_a_second_way() {
    let room = Room::new();
    let rest = r#"{"description": "Tide charts", "language": "Rust", "stargazers_count": 7,
        "forks_count": 2, "open_issues_count": 3, "pushed_at": "2026-12-26T14:45:00Z", "archived": true,
        "default_branch": "main", "topics": ["sea"], "homepage": "tides.example.com",
        "license": {"spdx_id": "MIT"}, "private": false,
        "parent": {"full_name": "bo/tide", "html_url": "https://github.com/bo/tide"}}"#;
    room.on(REPO, move |call| {
        Ok(match call.etag.as_deref() {
            None => reply(200, rest).with("etag", "7"),
            Some("7") => reply(304, ""),
            other => panic!("no such version: {other:?}"),
        })
    });
    room.has_readme("# Tides\n![a](x.png)");
    let first = room.tab("repo", PAGE);
    assert!(first[0].contains("From the list"), "what is known comes first");
    assert_eq!((first.len(), &*first[2]), (3, TIDES));
    // Young: no question. Later it asks, and the same answer draws nothing new.
    for (later, asked) in [(0, 0), (59, 0), (1, 2)] {
        room.wait(later);
        room.calls();
        assert_eq!(room.tab("repo", PAGE).len(), 1);
        assert_eq!(room.calls().len(), asked, "after {later} more seconds");
    }
    // Without a connection the page stays, with the reason.
    room.wait(100);
    room.on("", |_| Err(Broken::Network("offline".to_string())));
    let still = room.tab("repo", PAGE);
    let why = "No connection to GitHub: offline. This is from 1m ago.";
    assert_eq!(still, [TIDES.to_string(), TIDES.replacen('\n', &format!("\n{why}\n"), 1)]);

    // The same page from GraphQL, once REST is used up.
    let room = Room::new();
    room.used_up(&[REPO, README, RUNS, STATES]);
    let repo = r#"{"description": "Tide charts", "language": {"name": "Rust"},
        "stargazers_count": 7, "forks_count": 2, "issues": {"totalCount": 2},
        "pulls": {"totalCount": 1}, "pushed_at": "2026-12-26T14:45:00Z", "archived": true,
        "default_branch": {"name": "main"}, "license": {"spdx_id": "MIT"},
        "homepage": "tides.example.com", "topics": {"nodes": [{"topic": {"name": "sea"}}]},
        "parent": {"full_name": "bo/tide", "html_url": "https://github.com/bo/tide"}}"#;
    room.on("graphql", move |call| {
        let query = call.body.as_ref().expect("a question")["query"].to_string();
        let part = if query.contains("statusCheckRollup") {
            assert_eq!(variables(call)["at"], "feat/moon");
            let nodes = json!([
                {"name": "test", "status": "COMPLETED", "conclusion": "FAILURE"},
                {"context": "deploy", "state": "SUCCESS"},
                {"context": "review", "state": "EXPECTED"},
                null,
            ]);
            let all = json!({"totalCount": 4, "nodes": nodes});
            json!({"object": {"oid": "1", "statusCheckRollup": {"contexts": all}}}).to_string()
        } else if query.contains("isTruncated") {
            json!({"url": "https://github.com/acorn/tidepool", "defaultBranchRef": {"name": "main"},
                "f0": null, "f1": {"text": "# Tides\n![a](x.png)", "isTruncated": false}})
            .to_string()
        } else {
            repo.to_string()
        };
        Ok(reply(200, &format!(r#"{{"data": {{"repository": {part}}}}}"#)))
    });
    assert_eq!(room.last("repo", PAGE), TIDES);
    let checks = "feat/moon · 1 failed · 1 running · 1 passed\ntest\nreview\ndeploy
1 more on GitHub · https://github.com/acorn/tidepool/actions";
    assert_eq!(room.last("worktree", CHECKS), checks);

    // With both ways closed, it says so quietly. A list that nobody has seen yet
    // cannot show anything else, and a pull request has no second way.
    let room = Room::new();
    room.used_up(&[REPO, README, "graphql", "repos/acorn/tidepool/pulls/7"]);
    let page = "acorn/tidepool\nGitHub takes no more requests for 38 minutes\nFrom the list\n";
    assert_eq!(room.last("repo", PAGE), page);
    room.look(&item("repo"), PULLS).expect_err("nothing to show");
    let seven = values([(NUMBER, "7")]);
    room.act(Some(&item("repo")), FROM_PULL, &seven).expect_err("nobody knows it");
}

// spec: docs/specs/strangers.md#4
#[test]
fn a_readme_can_be_missing_or_have_private_pictures() {
    let room = Room::new();
    room.says(REPO, json!({"private": true}));
    assert!(room.last("repo", PAGE).ends_with("No README"));
    room.says(README, json!({"path": "README.md", "html_url": "x"}));
    assert!(room.last("repo", PAGE).ends_with("The README is too large to show here"));
    room.wait(100);
    room.has_readme("![a](docs/tide.png) ![b](gone.png)");
    let picture = "repos/acorn/tidepool/contents/docs/tide.png";
    room.on(picture, |call| {
        assert_eq!(call.accept, Some("application/vnd.github.raw"));
        Ok(reply(200, "picture"))
    });
    let page = room.last("repo", PAGE);
    let (_, file) = page.split_once("file://").expect("a picture on this disk");
    let file = file.split_once(')').expect("the end of the link").0;
    assert_eq!(std::fs::read_to_string(file).expect("the file"), "picture");
    assert!(page.contains("/raw/main/gone.png"), "a missing one stays as it is");
    room.calls();
    room.wait(100);
    assert_eq!(room.tab("repo", PAGE).len(), 1, "nothing new");
    let asked = room.calls().into_iter().map(|call| call.path);
    let asked = asked.filter(|path| path.contains("/contents/")).collect::<Vec<_>>();
    assert_eq!(asked, ["repos/acorn/tidepool/contents/gone.png"], "the other one is young");
}

// spec: docs/specs/items.md#8
#[test]
fn each_tab_shows_what_matters_first() {
    let pull = |number: u64, more: Value| {
        let mut pull = json!({"number": number, "title": "Moon", "state": "OPEN",
            "headRefName": "feat/moon", "author": {"login": "bo"}});
        let more = more.as_object().expect("an object").clone();
        pull.as_object_mut().expect("an object").extend(more);
        pull
    };
    let checks =
        |state: &str| json!({"nodes": [{"commit": {"statusCheckRollup": {"state": state}}}]});
    let mine = pull(4, json!({"commits": checks("FAILURE"), "reviewDecision": "APPROVED"}));
    let here = [
        pull(9, json!({"isCrossRepository": true})),
        pull(8, json!({"state": "CLOSED"})),
        mine.clone(),
    ];
    let open = [
        pull(5, json!({})),
        mine.clone(),
        pull(6, json!({"viewerDidAuthor": true, "isDraft": true})),
        pull(7, json!({"commits": checks("SUCCESS"), "reviewDecision": "CHANGES_REQUESTED"})),
        pull(10, json!({"commits": checks("SUCCESS"), "reviewDecision": "APPROVED"})),
        pull(11, json!({"commits": checks("PENDING")})),
        pull(12, json!({"commits": checks("SUCCESS")})),
        pull(13, json!({"commits": checks("FAILURE"), "state": "MERGED"})),
    ];
    let pulls = json!({"here": {"nodes": here}, "open": {"totalCount": 50, "nodes": open}});
    let issue = json!({"number": 9, "title": "Wet", "labels": {"nodes": [{"name": "bug"}]}});
    let issues = json!({"hasIssuesEnabled": true, "issues": {"totalCount": 1, "nodes": [issue]}});
    let run = |name: &str, status: &str, conclusion: &str| {
        json!({"name": name, "status": status, "conclusion": conclusion, "html_url": "u",
            "started_at": "2026-12-26T13:00:00Z", "completed_at": "2026-12-26T13:02:05Z"})
    };
    let runs = json!({"total_count": 104, "check_runs": [
        run("fmt", "completed", "success"), run("docs", "completed", "skipped"),
        run("lint", "in_progress", ""), run("test", "completed", "failure")]});
    let deploy =
        json!({"statuses": [{"state": "success", "context": "deploy", "description": "ok"}]});
    let hub = "https://github.com/acorn/tidepool";
    let room = Room::new();
    for (kind, tab, answer, page) in [
        (
            "worktree",
            PULLS,
            pulls.clone(),
            format!(
                "# This branch\n#4 Moon · checks fail · bo
# Yours\n#6 Moon · draft · bo\n# Open\n#5 Moon · bo\n#7 Moon · changes requested · bo
#10 Moon · approved · bo\n#11 Moon · checks run · bo\n#12 Moon · checks pass · bo
#13 Moon · merged · bo\n42 more on GitHub · {hub}/pulls"
            ),
        ),
        (
            "worktree",
            PULLS,
            json!({"open": {"totalCount": 0}}),
            "No pull request for feat/moon\nNo open pull requests".to_string(),
        ),
        ("repo", PULLS, json!({"open": {"totalCount": 0}}), "No open pull requests".to_string()),
        ("repo", ISSUES, issues, "# Open\n#9 Wet · bug".to_string()),
        (
            "repo",
            ISSUES,
            json!({"hasIssuesEnabled": false}),
            "This repo has no issues page".to_string(),
        ),
        ("repo", ISSUES, json!({"issues": {"totalCount": 0}}), "No open issues".to_string()),
        (
            "repo",
            ISSUES,
            Value::Null,
            "No issues of acorn/tidepool: GitHub does not know it".to_string(),
        ),
        ("worktree", CHECKS, json!(1), "The branch feat/moon is not on GitHub".to_string()),
        ("worktree", CHECKS, json!(2), "No checks ran on feat/moon".to_string()),
        (
            "worktree",
            CHECKS,
            json!(3),
            format!(
                "feat/moon · 1 failed · 1 running · 2 passed · 1 skipped
test · 2m 5s · u\nlint · 2m 5s · u\nfmt · 2m 5s · u\ndeploy · ok\ndocs · 2m 5s · u
100 more on GitHub · {hub}/actions"
            ),
        ),
    ] {
        room.wait(100);
        match answer.as_u64() {
            // Half an answer keeps its good half.
            None if answer.is_object() => {
                let errors = json!([{"type": "NOT_FOUND", "message": "no c"}]);
                room.says("graphql", json!({"data": {"repository": answer}, "errors": errors}));
            }
            None => room.says("graphql", json!({"data": {"repository": answer}})),
            Some(1) => {}
            Some(2) => [RUNS, STATES].into_iter().for_each(|path| room.says(path, json!({}))),
            Some(_) => {
                room.says(RUNS, runs.clone());
                room.says(STATES, deploy.clone());
            }
        }
        room.calls();
        let shown = room.look(&item(kind), tab);
        let shown = shown
            .map_or_else(|problem| problem.to_string(), |docs| read(docs.last().expect("a page")));
        assert_eq!(shown, page);
        // A repo stands for no branch.
        let calls = room.calls();
        let one = (json!("feat/moon"), json!(true));
        let one = if kind == "repo" { (json!(""), json!(false)) } else { one };
        let asked = calls.iter().filter(|_| tab == PULLS).map(variables);
        assert!(asked
            .into_iter()
            .all(|asked| (asked["branch"].clone(), asked["one"].clone()) == one));
    }

    // A pull request knows its branch. The branch of a stranger can have the
    // name of one here.
    for (stranger, place, tabs) in
        [(false, "feat/moon", vec![PAGE, CHECKS]), (true, "pr-4", vec![PAGE])]
    {
        let mut node = mine.clone();
        node["isCrossRepository"] = stranger.into();
        node["url"] = json!("https://github.com/Acorn/Tide/pull/4");
        let pull = pulls::pull(&node, "Acorn/Tide").expect("an item");
        assert_eq!(pull.id.as_str(), "pull:github.com/acorn/tide#4");
        let on =
            [format!("branch:github.com/acorn/tide#{place}"), "git:github.com/acorn/tide".into()];
        assert_eq!(pull.on, on.each_ref().map(|name| &**name));
        assert!(pull.part && pull.fact("checks") == Some("fail"));
        let github = &room.github;
        assert_eq!(github.tabs(&pull).iter().map(|tab| &*tab.id).collect::<Vec<_>>(), tabs);
        assert_eq!(github.actions(&pull)[1].values[NUMBER], "4");
    }
    let time = "2026-12-26T13:46:40Z";
    room.says(
        "repos/acorn/tide/issues/4",
        json!({"title": "Moon", "body": "Why", "created_at": time}),
    );
    room.says(
        "repos/acorn/tide/issues/4/comments?per_page=50",
        json!([{"user": {"login": "bo"}, "created_at": time, "body": "Yes"}]),
    );
    let pull = pulls::pull(&mine, "acorn/tide")
        .map(|pull| Item { url: Some("https://github.com/acorn/tide/pull/4".into()), ..pull });
    let docs = Room::look(&room, &pull.expect("an item"), PAGE).expect("a page");
    assert_eq!(read(docs.last().expect("a page")), "Moon\n2h\nWhy\n# bo · 2h\nYes");

    let repos = json!({"totalCount": 80, "nodes": [node("acorn/tidepool 2026-12-26")]});
    let owner = json!({"login": "acorn", "description": "Trees", "repositories": repos});
    room.says("graphql", json!({"data": {"repositoryOwner": owner}}));
    let group = Item { url: Some("https://github.com/acorn".into()), ..item("group") };
    // It is not in the list, so it opens on GitHub.
    let page = format!("acorn\nTrees\n80 repos\n# Latest\ntidepool · Tide charts · 16h · {hub}");
    assert_eq!(read(&room.look(&group, PAGE).expect("a page")[0]), page);
}

/// What an item offers: its tabs and its actions.
#[test]
fn an_item_offers_what_fits_its_place() {
    let kinds = Room::new().github.info().kinds;
    assert!([pulls::PULL, pulls::ISSUE].iter().all(|id| kinds.iter().any(|kind| kind.id == *id)));
    let away = |item: Item| Item { path: None, ..item };
    let at = |kind: &str, url: &str, same: &str| Item {
        url: Some(url.to_string()),
        same_as: vec![same.into()],
        ..item(kind)
    };
    let (hub, git) = ("https://github.com/acorn/tidepool", "git:github.com/acorn/tidepool");
    let mut starred = item("repo");
    starred.flags.insert("starred".to_string());
    for (item, offers) in [
        (starred, "page pulls issues checks open worktree-from-pull worktree-from-issue unstar"),
        (away(at("repo", "", git)), "page pulls issues checks open star"),
        (
            at("worktree", &format!("{hub}/tree/feat/x"), ""),
            "page pulls issues checks open worktree-from-pull worktree-from-issue",
        ),
        (at("group", "https://github.com/acorn", ""), "page open"),
        (at("folder", "https://github.com/acorn", ""), ""),
        (at("repo", "https://gitlab.com/a/b", ""), ""),
    ] {
        let github = Room::new().github;
        let (tabs, actions) = (github.tabs(&item), github.actions(&item));
        let ids = tabs.iter().map(|tab| &tab.id).chain(actions.iter().map(|one| &one.id));
        assert_eq!(ids.cloned().collect::<Vec<_>>().join(" "), offers, "{:?}", item.url);
    }
}

/// What follows, such as `git:worktree branch=feat/moon`.
fn then(outcome: &Outcome) -> String {
    match &outcome.then {
        None => String::new(),
        Some(Effect::OpenUrl(url)) => url.clone(),
        Some(Effect::Terminal { program, args, .. }) => {
            format!("{} {}", program.as_deref().unwrap_or_default(), args.join(" "))
        }
        Some(Effect::Action(action)) => {
            let Action { plugin, id, values, on, .. } = &**action;
            let on = on.as_ref().map_or(String::new(), |on| format!(" on {}", &**on));
            let values = values.iter().map(|(key, value)| format!(" {key}={value}"));
            format!("{plugin}:{id}{}{on}", values.collect::<String>())
        }
        other => panic!("no such end here: {other:?}"),
    }
}

// spec: docs/specs/checkouts.md#7
// spec: docs/specs/actions.md#12
#[test]
fn an_action_changes_github_goes_on_with_git_or_says_the_way_out() {
    let room = Room::new();
    for (number, home) in [(4, "acorn/tidepool"), (5, "bo/tidepool")] {
        let head = json!({"ref": "feat/moon", "repo": {"full_name": home}});
        let base = json!({"repo": {"full_name": "acorn/tidepool"}});
        room.says(
            &format!("{REPO}/pulls/{number}"),
            json!({"number": number, "head": head, "base": base}),
        );
    }
    let title = "Fix: the `tides` & Moon, when nobody at all looks at the harbour";
    room.says(&format!("{REPO}/issues/12"), json!({"number": 12, "title": title}));
    room.says("graphql", json!({ "data": viewer() }));
    for (path, owner) in [
        ("user/repos", "ada"),
        ("orgs/ferry/repos", "ferry"),
        ("repos/acorn/seed/generate", "ferry"),
    ] {
        room.says(path, json!({"name": "reef", "owner": {"login": owner}}));
    }
    room.on(STARS, |_| Ok(reply(204, "")));
    let repo = item("repo");
    let moon = "git:worktree branch=feat/moon on git:github.com/acorn/tidepool";
    let clone = "git:clone url=https://github.com/ada/reef";
    for (id, with, asked, ends) in [
        ("star", vec![], "PUT user/starred/acorn/tidepool", ""),
        ("unstar", vec![], "DELETE user/starred/acorn/tidepool", ""),
        ("open", vec![], "", "https://github.com/acorn/tidepool"),
        ("install", vec![], "", "brew install gh"),
        ("sign-in", vec![], "", "gh auth login --hostname github.com"),
        ("scopes", vec![], "", "gh auth refresh --hostname github.com --scopes repo,read:org"),
        ("open-url", vec![("url", "https://example.com")], "", "https://example.com"),
        (FROM_PULL, vec![(NUMBER, "4")], "GET repos/acorn/tidepool/pulls/4", moon),
        (FROM_PULL, vec![(NUMBER, "#4 Moon 7")], "GET repos/acorn/tidepool/pulls/4", moon),
        (FROM_PULL, vec![(NUMBER, "https://github.com/acorn/tidepool/pull/4")], "GET repos/acorn/tidepool/pulls/4", moon),
        (FROM_PULL, vec![(NUMBER, "5")], "GET repos/acorn/tidepool/pulls/5", "git:worktree branch=#5 on git:github.com/acorn/tidepool"),
        (FROM_ISSUE, vec![(NUMBER, "12")], "GET repos/acorn/tidepool/issues/12",
            "git:worktree branch=12-fix-the-tides-moon-when-nobody-at-all-looks on git:github.com/acorn/tidepool"),
        (new_repo::ID, vec![("name", "reef")],
            r#"POST user/repos {"auto_init":true,"description":"","name":"reef","private":true}"#, clone),
        (new_repo::ID, vec![("name", "reef"), ("owner", "ferry"), ("seen", "public"), ("clone", "false"), ("readme", "false")],
            r#"POST orgs/ferry/repos {"auto_init":false,"description":"","name":"reef","private":false}"#, ""),
        (new_repo::ID, vec![("name", "reef"), ("owner", "ferry"), ("template", "acorn/seed"), ("clone", "false")],
            r#"POST repos/acorn/seed/generate {"description":"","name":"reef","owner":"ferry","private":true}"#, ""),
    ] {
        let with = with.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
        room.calls();
        let outcome = room.act(Some(&repo), id, &with).expect(id);
        let calls = room.calls().into_iter().filter(|call| call.path != "graphql");
        let calls = calls.map(|call| (format!("{} {}", call.method, call.path), call.body));
        // The order of the keys depends on what else is in the build.
        let (call, body) = asked.split_once(" {").map_or((asked, None), |(call, body)| {
            (call, Some(serde_json::from_str::<Value>(&format!("{{{body}")).expect("JSON")))
        });
        let wanted = (!call.is_empty()).then(|| (call.to_string(), body));
        assert!(calls.eq(wanted), "{id} {with:?}");
        assert_eq!(then(&outcome), ends, "{id} {with:?}");
        let changed = match asked.split(' ').next() {
            Some("PUT" | "DELETE") => vec!["github:acorn/tidepool"],
            Some("POST") if asked.contains("user/") => vec!["github:ada/reef"],
            Some("POST") => vec!["github:ferry/reef"],
            _ => vec![],
        };
        assert_eq!(outcome.changed, changed);
        let new = changed.first().filter(|_| id == new_repo::ID).map(ItemId::new);
        assert_eq!(outcome.select, new);
    }

    let sso = reply(403, r#"{"message":"No"}"#)
        .with("x-github-sso", "required; url=https://github.com/orgs/ferry/sso?x=1");
    let taken = r#"{"message":"No repo.","errors":[{"message":"name already exists"}]}"#;
    for (answer, reason, way) in [
        (Ok(reply(401, "{}")), "The GitHub CLI is signed out", "sign-in"),
        (Ok(sso), "The organization asks for its single sign-on", "open-url"),
        (Ok(reply(404, "{}")), "It is not there, or this account may not see it", ""),
        (Ok(reply(502, "<html>")), "GitHub has trouble (502)", "open-url"),
        (Ok(reply(422, taken)), "No repo.: name already exists", ""),
        (Ok(reply(200, "{")), "The answer of GitHub makes no sense", ""),
        (Err(Broken::NoProgram("gh".into())), "The GitHub CLI is not installed (gh)", "install"),
        (Err(Broken::SignedOut), "The GitHub CLI is signed out", "sign-in"),
        (Err(Broken::TooSlow), "GitHub did not answer in time", ""),
    ] {
        room.on(STARS, move |_| answer.clone());
        let problem = room.act(Some(&repo), "star", &Values::new()).expect_err(reason);
        let text = problem.to_string();
        assert!(text.starts_with(&format!("acorn/tidepool got no star: {reason}")), "{text}");
        let fix = problem.fixes.first();
        assert!(fix.is_none_or(|fix| fix.plugin == "github"));
        assert_eq!(fix.map_or("", |fix| &*fix.id), way, "{reason}");
    }
    for (id, with, wrong) in [
        (FROM_PULL, values([(NUMBER, "moon")]), "There is no pull request \"moon\""),
        (FROM_PULL, values([(NUMBER, "99")]), "Cannot read pull request #99"),
        (new_repo::ID, values([("name", "a b")]), "No new repo a b"),
    ] {
        assert_eq!(room.act(Some(&repo), id, &with).expect_err(wrong).title, wrong);
    }
}

#[test]
fn the_forms_know_what_is_there_and_what_is_wrong() {
    let room = Room::new();
    let form = |near: Option<&Item>| {
        let field = room.github.creators(near).remove(0).fields.remove(0);
        format!("{}={}", field.id, field.value)
    };
    assert_eq!(form(None), "name=", "nobody to choose from");
    let mut seed = node("ada/reef 2026-12-20");
    seed["isTemplate"] = true.into();
    let mut answer = viewer();
    answer["root"] = json!({"list": {"nodes": [seed]}});
    room.says("graphql", json!({ "data": answer }));
    room.scan(&Scan { options: json!({"show": ["mine"]}), ..Scan::default() });
    let near = Item { url: Some("https://github.com/ferry/gate".into()), ..item("repo") };
    assert_eq!((form(None), form(Some(&near))), ("owner=Ada".into(), "owner=Ferry".into()));
    for (name, template, wrong) in [
        ("tide", "", None),
        ("", "", Some("It needs a name")),
        ("a b", "", Some("Only letters, digits, - _ and . work")),
        ("a.git", "", Some("GitHub does not allow this name")),
        ("reef", "", Some("This repo exists already")),
        ("tide", "seed", Some("Write it as owner/name")),
    ] {
        let with = values([("name", name), ("template", template)]);
        let outlook = room.github.outlook(None, new_repo::ID, &with);
        assert_eq!(outlook.result, format!("github.com/Ada/{name}"));
        assert_eq!(outlook.wrong.first().map(|(_, why)| why.as_str()), wrong);
    }

    room.says(
        "repos/acorn/tidepool/issues?state=open&per_page=100",
        json!([
            {"number": 1, "title": "Wet feet", "user": {"login": "bo"}},
            // For GitHub, a pull request is an issue too.
            {"number": 2, "title": "Wet code", "pull_request": {}},
            {"number": 3, "title": "Dry"},
        ]),
    );
    room.calls();
    for (action, field, typed, found) in [
        (FROM_ISSUE, NUMBER, "", "1 3"),
        (FROM_ISSUE, NUMBER, "wet", "1"),
        (FROM_ISSUE, NUMBER, "#3", "3"),
        (new_repo::ID, new_repo::TEMPLATE, "REE", "ada/reef"),
        (new_repo::ID, new_repo::TEMPLATE, "x", ""),
    ] {
        let with = values([(field, typed)]);
        let heard = hear(&Cancel::default(), |sink| {
            room.github.suggest(Some(&item("repo")), action, field, &with, sink);
        });
        let found_now = heard.last().expect("suggestions").into_iter().map(|one| one.value);
        assert_eq!(found_now.collect::<Vec<_>>().join(" "), found, "{typed}");
    }
    assert_eq!(room.calls().len(), 1, "one question for the whole word");
}
