use super::super::{
    tape::{node, reply, variables, viewer, Room},
    wire::{Broken, Call, Reply},
};
use super::*;
use navgator_core::{
    memory::{hear, Heard},
    plugin::Plugin,
};

/// The place that a call asks for, its repos, and where the next page starts.
type Pages = &'static [(&'static str, &'static [&'static str], &'static str)];

/// Two pages of own repos; the rest is short.
const ALL: Pages = &[
    ("mine", &["ada/tidepool 2026-12-20"], "p2"),
    ("mine p2", &["ada/reef 2026-01-02"], ""),
    ("contributed", &["lantern/wick 2026-12-20"], ""),
    ("starred", &["lantern/wick 2026-12-20", "", "acorn/oak 2026-01-02"], ""),
    ("ferry", &["Ferry/gate 2026-12-20", "Ferry/rust 2026-01-02"], "more"),
    ("dull", &[], ""),
];

fn place(call: &Call) -> String {
    let query = call.body.as_ref().expect("a question")["query"].as_str().expect("a text");
    let names = [
        ("{viewer{login", "me"),
        ("search(type", "pulls"),
        ("starredRepositories", "starred"),
        ("repositoriesContributedTo", "contributed"),
        ("root:viewer", "mine"),
    ];
    let list = names.iter().find(|(part, _)| query.contains(part)).map(|(_, name)| *name);
    let variables = variables(call);
    let list = list.or(variables["owner"].as_str()).expect("a list");
    format!("{list} {}", variables["after"].as_str().unwrap_or_default()).trim_end().to_string()
}

fn page(call: &Call, pages: Pages) -> Reply {
    let place = place(call);
    if place == "me" {
        return reply(200, &viewer().to_string());
    }
    if place == "pulls" {
        return reply(200, r#"{"data":{"search":{"nodes":[]}}}"#);
    }
    let Some((_, repos, next)) = pages.iter().find(|(name, ..)| *name == place) else {
        return reply(200, r#"{"errors":[{"message":"no"}]}"#);
    };
    let nodes = repos.iter().map(|repo| if repo.is_empty() { Value::Null } else { node(repo) });
    let info = json!({"hasNextPage": !next.is_empty(), "endCursor": next});
    let list = json!({"pageInfo": info, "nodes": nodes.collect::<Value>()});
    reply(200, &json!({"data": {"root": {"list": list}}}).to_string())
}

impl Room {
    /// GitHub has these from now on, and fails for everything else.
    fn has(&self, pages: Pages) {
        self.on("graphql", move |call| page(call, pages));
    }

    /// The lists that were asked for since the last time.
    fn asked(&self) -> Vec<String> {
        let mut places = self.calls().iter().map(place).collect::<Vec<_>>();
        // Those of the user come with every look.
        places.retain(|place| place != "pulls");
        places.retain(|place| place != "me");
        places.sort();
        places
    }
}

fn room(pages: Pages) -> Room {
    let room = Room::new();
    room.has(pages);
    room
}

/// What the host has after these batches.
fn state(heard: &Heard<Batch>) -> BTreeMap<&str, &Item> {
    let mut state = BTreeMap::new();
    for batch in &heard.items {
        match batch {
            Batch::Put(items) => state.extend(items.iter().map(|item| (item.id.as_str(), item))),
            Batch::Gone(ids) => state.retain(|id, _| !ids.iter().any(|gone| gone.as_str() == *id)),
            _ => {}
        }
    }
    state
}

/// The names of all repos, when the list came to its end.
fn repos(heard: &Heard<Batch>) -> Vec<&str> {
    assert_eq!(heard.end(), &Ok(()));
    assert_eq!(heard.items.last(), Some(&Batch::Complete));
    let repos = state(heard).into_keys().filter_map(|id| id.strip_prefix("github:"));
    repos.filter(|name| name.contains('/')).collect()
}

fn only(show: &str) -> Value {
    json!({"show": [show]})
}

#[test]
fn every_list_comes_page_by_page_and_then_all_is_complete() {
    let room = room(ALL);
    let heard = room.list(json!({}));
    let all = ["acorn/oak", "ada/reef", "ada/tidepool", "ferry/gate", "lantern/wick"];
    assert_eq!(
        repos(&heard),
        all,
        "an old repo of an organization stays out, an old star does not"
    );
    let puts = heard.items.iter().filter(|batch| matches!(batch, Batch::Put(_)));
    assert!(puts.count() >= 6, "each page comes on its own");
    let state = state(&heard);
    let wick = state["github:lantern/wick"];
    assert!(
        wick.is("starred")
            && wick.is("contributed")
            && !state["github:acorn/oak"].is("contributed")
    );
    assert_eq!(state["github:ferry"].about.as_deref(), Some("Ferry Lines"));
    assert_eq!(state["github:ferry"].kind, "group");
    // The organization had more pages, but only older ones.
    assert_eq!(room.asked(), ["contributed", "dull", "ferry", "mine", "mine p2", "starred"]);
}

#[test]
fn a_young_list_asks_nothing_and_an_old_one_forgets_what_is_gone() {
    let room = room(ALL);
    let first = room.list(only("mine"));
    room.calls();
    assert_eq!(repos(&room.list(only("mine"))), repos(&first));
    assert!(room.calls().is_empty());
    let fresh = Scan { options: only("mine"), fresh: true, ..Scan::default() };
    repos(&room.scan(&fresh));
    assert_eq!(room.asked(), ["mine", "mine p2"], "the user wants to look again");
    room.wait(901);
    room.has(&[("mine", &["ada/reef 2026-12-20"], "")]);
    assert_eq!(repos(&room.list(only("mine"))), ["ada/reef"]);
}

// spec: docs/specs/freshness.md#11
#[test]
fn a_failed_page_keeps_the_rest_and_the_next_look_goes_on_there() {
    const HALF_OF_MINE: Pages = &[ALL[0], ALL[2], ALL[3], ALL[4], ALL[5]];
    let room = room(HALF_OF_MINE);
    let heard = room.list(json!({}));
    let problem = heard.end().as_ref().expect_err("a page is missing");
    assert_eq!(problem.to_string(), "No new list of your repos: no");
    assert!(!heard.items.contains(&Batch::Complete));
    let have = state(&heard);
    assert!(have.contains_key("github:ada/tidepool"));
    assert!(have.contains_key("github:acorn/oak"), "the other lists came");

    room.has(ALL);
    room.calls();
    assert_eq!(repos(&room.list(json!({}))).len(), 5);
    assert_eq!(room.asked(), ["mine p2"]);

    // Too late to go on: places move while people push.
    room.has(HALF_OF_MINE);
    room.wait(901);
    room.list(only("mine")).end().as_ref().expect_err("no");
    room.wait(HALF + 1);
    room.has(ALL);
    room.calls();
    room.list(only("mine"));
    assert_eq!(room.asked(), ["mine", "mine p2"]);
}

#[test]
fn a_slow_page_is_asked_for_in_smaller_pieces() {
    // The most repos that GitHub can give at a time, and how many we ask for.
    let sizes = |most: u64| {
        let room = Room::new();
        room.on("graphql", move |call| match variables(call)["first"].as_u64() {
            Some(first) if first > most => reply(502, ""),
            _ => page(call, ALL),
        });
        let end = room.list(only("mine")).end().clone();
        let calls = room.calls();
        let sizes = calls.iter().filter_map(|call| variables(call)["first"].as_u64());
        (end, sizes.collect::<Vec<_>>())
    };
    assert_eq!(sizes(100), (Ok(()), vec![50, 100]), "only the first page is small");
    assert_eq!(sizes(20), (Ok(()), vec![50, 25, 12, 12]), "and it stays small");
    let (end, asked) = sizes(0);
    assert!(end.is_err_and(|problem| problem.again));
    assert_eq!(asked, [50, 25, 12], "it gives up");
}

#[test]
fn without_a_connection_there_is_one_problem_and_no_loss() {
    let room = room(ALL);
    let before = room.list(json!({}));
    room.wait(901);
    room.has(&[]);
    let heard = room.list(json!({}));
    let problem = heard.end().as_ref().expect_err("all lists fail");
    assert_eq!(problem.to_string(), "5 lists of GitHub did not come: no");
    assert_eq!(state(&heard), state(&before), "the last lists are still there");
    room.wait(901);
    room.break_with(Broken::Network("no such host".to_string()));
    let heard = room.list(json!({}));
    assert!(heard.end().as_ref().is_err_and(|problem| problem.again));
    assert!(!heard.items.contains(&Batch::Complete));
}

#[test]
fn a_cancel_is_no_problem_and_completes_nothing() {
    let room = Room::new();
    let cancel = Cancel::default();
    let stop = cancel.clone();
    room.on("graphql", move |call| {
        if place(call) == "mine" {
            stop.cancel();
        }
        page(call, ALL)
    });
    let scan = Scan { options: only("mine"), ..Scan::default() };
    let heard = hear(&cancel, |sink| room.github.scan(&scan, sink));
    assert_eq!(heard.end(), &Ok(()));
    assert!(!heard.items.contains(&Batch::Complete));
}

#[test]
fn owners_and_skips_change_the_lists() {
    let room = room(&[
        ("acorn", &["acorn/oak 2026-01-02"], "p2"),
        ("acorn p2", &["acorn/elm 2019-01-01"], ""),
    ]);
    let options = |owners: &[&str]| {
        let skip = ["ferry", "Dull"];
        json!({"show": ["organizations"], "owners": owners, "skip": skip, "active": "all"})
    };
    let heard = room.list(options(&["Acorn", "acorn"]));
    assert_eq!(repos(&heard), ["acorn/elm", "acorn/oak"]);
    assert_eq!(room.asked(), ["acorn", "acorn p2"], "two pages of one list");
    room.on("graphql", |_| reply(200, r#"{"data":{"root":null}}"#));
    let heard = room.list(options(&["nobody"]));
    let problem = heard.end().as_ref().expect_err("unknown").to_string();
    assert_eq!(problem, "No new list of the repos of nobody: GitHub does not know it");
}

#[test]
fn an_answer_without_its_main_part_says_why() {
    let list = json!({"root": {"list": {"nodes": null}}});
    for (answer, title) in [
        (json!({"viewer": {}}), "GitHub does not say who you are"),
        (list, "No new list of your repos"),
    ] {
        let room = room(ALL);
        let part = answer.as_object().and_then(|answer| answer.keys().next()).cloned();
        let errors = json!([{"type": "INSUFFICIENT_SCOPES", "message": "needs more"}]);
        let refusal = json!({"data": answer, "errors": errors}).to_string();
        room.on("graphql", move |call| match (place(call).as_str(), part.as_deref()) {
            ("me", Some("root")) => page(call, ALL),
            _ => reply(200, &refusal),
        });
        let heard = room.list(only("mine"));
        let problem = heard.end().as_ref().expect_err("too few rights");
        assert_eq!(problem.title, title);
        assert!(problem.fixes.iter().any(|fix| fix.id == "scopes"), "{problem:?}");
        assert_eq!(known_me(&room.github.api).is_some(), title.contains("list"));
    }
}

#[test]
fn a_star_shows_at_once_and_survives_the_next_look() {
    let room = room(ALL);
    let options = json!({"show": ["mine", "starred"]});
    room.list(options.clone());
    let look_again = |changed: &[&str]| {
        let changed = changed.iter().map(|id| id.to_string()).collect();
        room.scan(&Scan { options: options.clone(), changed, ..Scan::default() })
    };
    let star = |starred: bool| {
        let mut oak = node("acorn/oak 2026-01-02");
        oak["viewerHasStarred"] = starred.into();
        room.says("graphql", json!({"data": {"repository": oak}}));
        look_again(&["/code/acorn", "github:acorn/oak"])
    };
    let is_listed = || repos(&room.list(options.clone())).contains(&"acorn/oak");
    let gone = Batch::Gone(vec![ItemId::new("github:acorn/oak")]);
    assert_eq!(star(false).items, [gone], "only the star kept it in the list");
    assert!(!is_listed());
    assert!(state(&star(true))["github:acorn/oak"].is("starred"));
    assert!(is_listed());
    room.calls();
    assert!(look_again(&["/code/ada/tidepool"]).items.is_empty());
    assert!(room.calls().is_empty(), "a path of another plugin");
}

#[test]
fn a_wrong_setting_is_named() {
    let read =
        |options| Options::read(&Scan { source: "work".to_string(), options, ..Scan::default() });
    assert_eq!(read(json!({})), Ok(Options::default()));
    assert_eq!(read(Value::Null), Ok(Options::default()));
    for (options, word) in [
        (json!({"active": "soon"}), "soon"),
        (json!({"every": "all"}), "every"),
        (json!({"show": ["stared"]}), "stared"),
        (json!({"shows": []}), "shows"),
    ] {
        let text = read(options).expect_err("wrong").to_string();
        assert!(text.contains("\"work\"") && text.contains(word), "{text}");
    }
}

// spec: docs/specs/freshness.md#9
#[test]
fn a_known_list_only_brings_its_news_until_the_next_day() {
    let ferry = json!({"show": ["organizations"], "skip": ["dull"]});
    let room = room(&[
        ("ferry", &["Ferry/gate 2026-12-20"], "p2"),
        ("ferry p2", &["Ferry/pier 2026-12-01"], ""),
        ("starred", &["lantern/wick 2026-12-20", "acorn/oak 2026-01-02"], ""),
    ]);
    room.list(ferry.clone());
    room.list(only("starred"));

    // One push since then, and a star for a repo that is older than the others.
    // The first page reaches what is known already.
    room.wait(901);
    room.calls();
    room.has(&[
        ("ferry", &["Ferry/buoy 2026-12-27", "Ferry/gate 2026-12-20"], "p2"),
        ("starred", &["bo/elm 2020-01-01", "lantern/wick 2026-12-20"], "p2"),
    ]);
    assert_eq!(repos(&room.list(ferry.clone())), ["ferry/buoy", "ferry/gate", "ferry/pier"]);
    assert_eq!(repos(&room.list(only("starred"))), ["acorn/oak", "bo/elm", "lantern/wick"]);
    assert_eq!(room.asked(), ["ferry", "starred"]);

    // The next day, what is gone is gone.
    room.wait(FULL);
    room.has(&[("ferry", &["Ferry/gate 2026-12-20"], "")]);
    assert_eq!(repos(&room.list(ferry)), ["ferry/gate"]);
}
