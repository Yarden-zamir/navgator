use super::super::{
    repo::tests::node,
    tape::{desk, hear, reply, Heard, Tape},
    wire::{Broken, Call, Reply},
};
use super::*;

const NEW: &str = "2026-12-20T00:00:00Z";
const OLD: &str = "2026-01-02T00:00:00Z";

fn ask(call: &Call) -> (String, Value) {
    let body = call.body.as_ref().expect("a question");
    let query = body["query"].as_str().expect("a text").to_string();
    (query, body["variables"].clone())
}

/// Which list a call asks for, and after which place.
fn list_of(call: &Call) -> (&'static str, String, u64) {
    let (query, variables) = ask(call);
    let list = if query.starts_with("{viewer") {
        "me"
    } else if query.contains("starredRepositories") {
        "starred"
    } else if query.contains("repositoriesContributedTo") {
        "contributed"
    } else if query.contains("repositoryOwner") {
        "owner"
    } else if query.contains("repository(owner") {
        "one"
    } else {
        "mine"
    };
    let after = variables["after"].as_str().unwrap_or_default().to_string();
    (list, after, variables["first"].as_u64().unwrap_or(0))
}

fn page(nodes: Vec<Value>, next: Option<&str>) -> Reply {
    let answer = json!({"data": {"root": {"list": {
        "pageInfo": {"hasNextPage": next.is_some(), "endCursor": next.unwrap_or("end")},
        "nodes": nodes,
    }}}});
    reply(200, &answer.to_string())
}

fn who() -> Reply {
    let answer = json!({"data": {"viewer": {"login": "ada", "organizations": {"nodes": [
        {"login": "Ferry", "name": "Ferry Lines", "viewerCanCreateRepositories": true}
    ]}}}});
    reply(200, &answer.to_string())
}

/// Two pages of own repos; the rest is short.
fn github(call: &Call) -> Reply {
    match list_of(call) {
        ("me", ..) => who(),
        ("mine", after, _) if after.is_empty() => {
            page(vec![node("ada", "tidepool", NEW)], Some("p2"))
        }
        ("mine", ..) => page(vec![node("ada", "reef", OLD)], None),
        ("contributed", ..) => page(vec![node("lantern", "wick", NEW)], None),
        ("starred", ..) => page(
            vec![
                node("lantern", "wick", NEW),
                Value::Null,
                node("acorn", "oak", OLD),
            ],
            None,
        ),
        ("owner", ..) => page(
            vec![node("Ferry", "gate", NEW), node("Ferry", "rust", OLD)],
            Some("more"),
        ),
        other => panic!("nobody asks for {other:?}"),
    }
}

fn tape() -> Tape {
    let tape = Tape::default();
    tape.on("graphql", github);
    tape
}

fn look(api: &Api, options: &Options) -> Heard<Batch> {
    hear(&Cancel::default(), |sink| {
        sink.done(list(api, options, &sink));
    })
}

/// What the host has after these batches.
fn state(heard: &Heard<Batch>) -> BTreeMap<String, Item> {
    let mut state = BTreeMap::new();
    for batch in &heard.items {
        match batch {
            Batch::Put(items) => {
                let items = items.iter();
                state.extend(items.map(|item| (item.id.to_string(), item.clone())));
            }
            Batch::Gone(ids) => ids.iter().for_each(|id| {
                state.remove(id.as_str());
            }),
            Batch::Complete => {}
        }
    }
    state
}

fn asked(tape: &Tape) -> Vec<(&'static str, String)> {
    let calls = tape.calls();
    let mut asked = calls
        .iter()
        .map(|call| {
            let (list, after, _) = list_of(call);
            (list, after)
        })
        .collect::<Vec<_>>();
    asked.sort();
    asked
}

fn only(show: Show) -> Options {
    Options {
        show: vec![show],
        ..Options::default()
    }
}

#[test]
fn every_list_comes_page_by_page_and_then_all_is_complete() {
    let tape = tape();
    let (api, _) = desk(&tape);
    let heard = look(&api, &Options::default());
    assert_eq!(heard.end(), &Ok(()));
    assert_eq!(heard.items.last(), Some(&Batch::Complete));
    let puts = heard
        .items
        .iter()
        .filter(|batch| matches!(batch, Batch::Put(_)));
    assert!(puts.count() >= 6, "each page comes on its own");

    let state = state(&heard);
    let ids = state.keys().map(String::as_str).collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "github:acorn",
            "github:acorn/oak",
            "github:ada",
            "github:ada/reef",
            "github:ada/tidepool",
            "github:ferry",
            "github:ferry/gate",
            "github:lantern",
            "github:lantern/wick",
        ],
        "the old repo of the organization stays out, an old star does not"
    );
    let wick = &state["github:lantern/wick"];
    assert!(wick.is("starred") && wick.is("contributed"));
    assert_eq!(state["github:ferry"].about.as_deref(), Some("Ferry Lines"));
    assert_eq!(state["github:ferry"].kind, "group");
    // The organization had more pages, but only older ones.
    let owner = asked(&tape)
        .into_iter()
        .filter(|(list, _)| *list == "owner");
    assert_eq!(owner.count(), 1);
}

#[test]
fn a_young_list_asks_nothing_and_an_old_one_forgets_what_is_gone() {
    let tape = tape();
    let (api, desk) = desk(&tape);
    let options = only(Show::Mine);
    let first = state(&look(&api, &options));
    tape.forget_calls();
    let again = look(&api, &options);
    assert!(tape.calls().is_empty());
    assert_eq!(state(&again), first);
    assert_eq!(again.items.last(), Some(&Batch::Complete));

    desk.wait(901);
    tape.on("graphql", |call| match list_of(call).0 {
        "me" => who(),
        _ => page(vec![node("ada", "reef", NEW)], None),
    });
    let ids = state(&look(&api, &options)).into_keys().collect::<Vec<_>>();
    assert_eq!(ids, ["github:ada", "github:ada/reef"]);
}

#[test]
fn a_failed_page_keeps_the_rest_and_the_next_look_goes_on_there() {
    let tape = tape();
    let (api, desk) = desk(&tape);
    tape.on("graphql", |call| match list_of(call) {
        ("mine", after, _) if after == "p2" => reply(200, r#"{"errors":[{"message":"no"}]}"#),
        _ => github(call),
    });
    let heard = look(&api, &Options::default());
    let problem = heard.end().as_ref().expect_err("a page is missing");
    assert_eq!(problem.title, "No new list of your repos");
    assert_eq!(problem.cause.as_deref(), Some("no"));
    assert!(!heard.items.contains(&Batch::Complete));
    let have = state(&heard);
    assert!(have.contains_key("github:ada/tidepool"));
    assert!(
        have.contains_key("github:acorn/oak"),
        "the other lists came"
    );

    tape.on("graphql", github);
    tape.forget_calls();
    let heard = look(&api, &Options::default());
    assert_eq!(asked(&tape), [("mine", "p2".to_string())]);
    assert_eq!(heard.items.last(), Some(&Batch::Complete));
    assert_eq!(state(&heard).len(), 9);

    // Too late to go on: places move while people push.
    tape.on("graphql", |call| match list_of(call) {
        ("mine", after, _) if after == "p2" => reply(200, r#"{"errors":[{"message":"no"}]}"#),
        _ => github(call),
    });
    desk.wait(901);
    look(&api, &only(Show::Mine))
        .end()
        .as_ref()
        .expect_err("no");
    desk.wait(601);
    tape.on("graphql", github);
    tape.forget_calls();
    look(&api, &only(Show::Mine));
    assert_eq!(asked(&tape)[0], ("mine", String::new()));
}

#[test]
fn a_slow_page_is_asked_for_in_smaller_pieces() {
    let tape = tape();
    let (api, _) = desk(&tape);
    tape.on("graphql", |call| match list_of(call) {
        ("mine", _, first) if first > 20 => reply(502, ""),
        _ => github(call),
    });
    assert_eq!(look(&api, &only(Show::Mine)).end(), &Ok(()));
    let sizes = tape
        .calls()
        .iter()
        .map(|call| list_of(call).2)
        .collect::<Vec<_>>();
    assert_eq!(sizes, [0, 50, 25, 12, 12], "and it stays small");
    // Without trouble, only the first page is small.
    let quick = self::tape();
    look(&self::desk(&quick).0, &only(Show::Mine));
    let calls = quick.calls();
    let sizes = calls.iter().map(|call| list_of(call).2);
    assert_eq!(sizes.collect::<Vec<_>>(), [0, 50, 100]);

    tape.on("graphql", |call| match list_of(call).0 {
        "me" => who(),
        _ => reply(502, ""),
    });
    let (api, _) = self::desk(&tape);
    let heard = look(&api, &only(Show::Mine));
    assert!(heard.end().as_ref().is_err_and(|problem| problem.again));
}

#[test]
fn without_a_connection_there_is_one_problem_and_no_loss() {
    let tape = tape();
    let (api, desk) = desk(&tape);
    let before = state(&look(&api, &Options::default()));
    desk.wait(901);
    tape.break_with(Some(Broken::Network("no such host".to_string())));
    let heard = look(&api, &Options::default());
    assert!(heard.end().as_ref().is_err_and(|problem| problem.again));
    assert!(!heard.items.contains(&Batch::Complete));

    // The login is known, but every list fails.
    let me = known_me(&api).expect("kept").body;
    let now = Kept {
        at: api.now(),
        etag: None,
        body: me,
    };
    api.keep("me", &now);
    let heard = look(&api, &Options::default());
    let problem = heard.end().as_ref().expect_err("offline");
    assert_eq!(problem.title, "4 lists of GitHub did not come");
    assert_eq!(state(&heard), before, "the last lists are still there");
}

#[test]
fn a_cancel_is_no_problem_and_completes_nothing() {
    let tape = tape();
    let (api, _) = desk(&tape);
    let cancel = Cancel::default();
    let stop = cancel.clone();
    tape.on("graphql", move |call| {
        if list_of(call).0 == "mine" {
            stop.cancel();
        }
        github(call)
    });
    let heard = hear(&cancel, |sink| {
        sink.done(list(&api, &only(Show::Mine), &sink));
    });
    assert_eq!(heard.end(), &Ok(()));
    assert!(!heard.items.contains(&Batch::Complete));
}

#[test]
fn owners_and_skips_change_the_lists() {
    let tape = tape();
    let (api, _) = desk(&tape);
    let options = Options {
        owners: vec!["Acorn".to_string(), "acorn".to_string()],
        skip: vec!["ferry".to_string()],
        active: "all".to_string(),
        ..only(Show::Organizations)
    };
    tape.on("graphql", |call| match list_of(call) {
        ("me", ..) => who(),
        (_, after, _) if after.is_empty() => page(vec![node("acorn", "oak", OLD)], Some("p2")),
        _ => page(vec![node("acorn", "elm", "2019-01-01T00:00:00Z")], None),
    });
    let ids = state(&look(&api, &options)).into_keys().collect::<Vec<_>>();
    assert_eq!(
        ids,
        ["github:acorn", "github:acorn/elm", "github:acorn/oak"]
    );
    let owners = tape
        .calls()
        .into_iter()
        .skip(1)
        .map(|call| ask(&call).1["owner"].clone());
    assert_eq!(
        owners.collect::<Vec<_>>(),
        ["acorn", "acorn"],
        "two pages of one list"
    );

    tape.on("graphql", |call| match list_of(call).0 {
        "me" => who(),
        _ => reply(200, r#"{"data":{"root":null}}"#),
    });
    let options = Options {
        owners: vec!["nobody".to_string()],
        ..options
    };
    let heard = look(&api, &options);
    let problem = heard.end().as_ref().expect_err("unknown");
    assert!(problem.to_string().contains("nobody"), "{problem}");
}

#[test]
fn a_star_shows_at_once_and_survives_the_next_look() {
    let tape = tape();
    let (api, _) = desk(&tape);
    let options = Options {
        show: vec![Show::Mine, Show::Starred],
        ..Options::default()
    };
    look(&api, &options);
    let again = |starred: bool| {
        tape.on("graphql", move |_| {
            let mut oak = node("acorn", "oak", OLD);
            oak["viewerHasStarred"] = json!(starred);
            reply(200, &json!({"data": {"repository": oak}}).to_string())
        });
        let changed = ["/code/acorn".to_string(), "github:acorn/oak".to_string()];
        hear(&Cancel::default(), |sink| {
            sink.done(look_again(&api, &options, &changed, &sink));
        })
    };
    let heard = again(false);
    assert_eq!(heard.end(), &Ok(()));
    let gone = Batch::Gone(vec![ItemId::new("github:acorn/oak")]);
    assert_eq!(heard.items, [gone], "only the star kept it in the list");
    assert!(!state(&look(&api, &options)).contains_key("github:acorn/oak"));
    let heard = again(true);
    assert!(state(&heard)["github:acorn/oak"].is("starred"));
    assert!(state(&look(&api, &options)).contains_key("github:acorn/oak"));
}

#[test]
fn a_path_of_another_plugin_asks_nothing() {
    let tape = tape();
    let (api, _) = desk(&tape);
    let heard = hear(&Cancel::default(), |sink| {
        let changed = ["/code/ada/tidepool".to_string()];
        sink.done(look_again(&api, &Options::default(), &changed, &sink));
    });
    assert_eq!(heard.end(), &Ok(()));
    assert!(tape.calls().is_empty() && heard.items.is_empty());
}

#[test]
fn a_wrong_setting_is_named() {
    let read = |options: Value| {
        Options::read(&Scan {
            source: "work".to_string(),
            options,
            ..Scan::default()
        })
    };
    assert_eq!(read(json!({})), Ok(Options::default()));
    assert_eq!(read(Value::Null), Ok(Options::default()));
    for (options, word) in [
        (json!({"active": "soon"}), "soon"),
        (json!({"every": "all"}), "every"),
        (json!({"show": ["stared"]}), "stared"),
        (json!({"shows": []}), "shows"),
    ] {
        let problem = read(options).expect_err("wrong");
        let text = problem.to_string();
        assert!(text.contains("\"work\"") && text.contains(word), "{text}");
    }
}

#[test]
fn an_organization_only_brings_its_news_until_the_next_day() {
    let tape = tape();
    let (api, desk) = desk(&tape);
    let options = only(Show::Organizations);
    let full = |call: &Call| match list_of(call) {
        ("me", ..) => who(),
        (_, after, _) if after.is_empty() => page(vec![node("Ferry", "gate", NEW)], Some("p2")),
        _ => page(vec![node("Ferry", "pier", "2026-12-01T00:00:00Z")], None),
    };
    tape.on("graphql", full);
    look(&api, &options);

    // One push since then. The first page reaches what is known already.
    desk.wait(901);
    tape.forget_calls();
    tape.on("graphql", |call| match list_of(call).0 {
        "me" => who(),
        _ => {
            let new = node("Ferry", "buoy", "2026-12-26T15:50:00Z");
            page(vec![new, node("Ferry", "gate", NEW)], Some("p2"))
        }
    });
    let heard = look(&api, &options);
    assert_eq!(heard.items.last(), Some(&Batch::Complete));
    let ids = state(&heard).into_keys().collect::<Vec<_>>();
    let three = [
        "github:ferry",
        "github:ferry/buoy",
        "github:ferry/gate",
        "github:ferry/pier",
    ];
    assert_eq!(ids, three);
    assert_eq!(tape.calls().len(), 2, "who the user is, and one page");

    // The next day, what is gone is gone.
    desk.wait(86_400);
    tape.on("graphql", |call| match list_of(call).0 {
        "me" => who(),
        _ => page(vec![node("Ferry", "gate", NEW)], None),
    });
    let ids = state(&look(&api, &options)).into_keys().collect::<Vec<_>>();
    assert_eq!(ids, ["github:ferry", "github:ferry/gate"]);
}

#[test]
fn a_new_star_costs_one_page() {
    let tape = tape();
    let (api, desk) = desk(&tape);
    let options = only(Show::Starred);
    look(&api, &options);
    desk.wait(901);
    tape.on("graphql", |call| match list_of(call).0 {
        "me" => who(),
        // Its last push is older than the others.
        _ => page(
            vec![
                node("bo", "elm", "2020-01-01T00:00:00Z"),
                node("lantern", "wick", NEW),
            ],
            Some("p2"),
        ),
    });
    tape.forget_calls();
    let heard = look(&api, &options);
    assert_eq!(heard.items.last(), Some(&Batch::Complete));
    assert_eq!(tape.calls().len(), 2, "who the user is, and one page");
    let have = state(&heard);
    for id in ["github:bo/elm", "github:lantern/wick", "github:acorn/oak"] {
        assert!(have.contains_key(id), "{id}");
    }
}
