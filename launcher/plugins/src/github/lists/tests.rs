use super::super::{
    tape::{node, reply, variables, viewer, Room},
    wire::{Call, Reply},
};
use super::*;
use navgator_core::{
    item::Tier,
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
const BROKEN: Pages = &[ALL[0], ALL[2], ALL[3], ALL[4], ALL[5]];
const LESS: Pages = &[("mine", &["ada/reef 2026-12-20"], "")];
/// A push, and a star for a repo that is older than the others. The first page
/// reaches what is known already.
const NEWS: Pages = &[
    ("ferry", &["Ferry/buoy 2026-12-27", "Ferry/gate 2026-12-20"], "p2"),
    ("starred", &["bo/elm 2020-01-01", "lantern/wick 2026-12-20"], "p2"),
];
const ACORN: Pages =
    &[("acorn", &["acorn/oak 2026-01-02"], "p2"), ("acorn p2", &["acorn/elm 2019-01-01"], "")];

fn place(call: &Call) -> String {
    let query = call.body.as_ref().expect("a question")["query"].as_str().expect("a text");
    let names = [
        ("{viewer{login", "me"),
        ("search(type:ISSUE", "pulls"),
        ("repository(", "one"),
        ("starredRepositories", "starred"),
        ("repositoriesContributedTo", "contributed"),
        ("root:viewer", "mine"),
    ];
    let list = names.iter().find(|(part, _)| query.contains(part)).map(|(_, name)| *name);
    let list = list.or(variables(call)["owner"].as_str()).expect("a list");
    let after = variables(call)["after"].as_str().unwrap_or_default();
    format!("{list} {after}").trim_end().to_string()
}

/// GitHub with these pages. It fails for everything else.
fn page(call: &Call, pages: Pages) -> Reply {
    let data = match place(call).as_str() {
        "me" => viewer(),
        "pulls" => json!({"search": {"nodes": []}}),
        place => {
            let Some((_, repos, next)) = pages.iter().find(|(name, ..)| *name == place) else {
                return reply(200, r#"{"errors":[{"message":"no"}]}"#);
            };
            let node = |repo: &&str| if repo.is_empty() { Value::Null } else { node(repo) };
            let info = json!({"hasNextPage": !next.is_empty(), "endCursor": next});
            let nodes = repos.iter().map(node).collect::<Value>();
            json!({"root": {"list": {"pageInfo": info, "nodes": nodes}}})
        }
    };
    reply(200, &json!({ "data": data }).to_string())
}

/// What the host has after these batches: each repo with what is special, and
/// how the look ended.
fn heard(heard: &Heard<Batch>) -> (String, String) {
    let mut state = BTreeMap::new();
    for batch in &heard.items {
        match batch {
            Batch::Put(items) => state.extend(items.iter().map(|item| (item.id.as_str(), item))),
            Batch::Gone(ids) => state.retain(|id, _| !ids.iter().any(|gone| gone.as_str() == *id)),
            _ => {}
        }
    }
    let end = heard.end().as_ref().map_or_else(Problem::to_string, |()| String::new());
    assert_eq!(heard.items.last() == Some(&Batch::Complete), end.is_empty());
    let repos = state.keys().filter_map(|id| id.strip_prefix("github:"));
    (repos.filter(|name| name.contains('/')).collect::<Vec<_>>().join(" "), end)
}

// spec: docs/specs/freshness.md#9,10,11
/// One account over two days: what GitHub has, how much later, which lists, what
/// was asked, and what is there then.
#[test]
fn a_look_asks_only_for_what_can_be_new_and_loses_nothing() {
    let all = json!({});
    let mine = json!({"show": ["mine"]});
    let fresh = json!({"show": ["mine"], "every": "0h"});
    let near = json!({"show": ["organizations", "starred"], "skip": ["DULL"]});
    let acorn = json!({"show": [], "owners": ["Acorn", "acorn"], "active": "all"});
    let five = "acorn/oak ada/reef ada/tidepool ferry/gate lantern/wick";
    let (two, near_two) = ("ada/reef ada/tidepool", "acorn/oak ferry/gate lantern/wick");
    let room = Room::new();
    for (pages, later, options, asked, repos, problem) in [
        // A page is missing. The other lists came, and the next look goes on there.
        (
            BROKEN,
            0,
            &all,
            "contributed dull ferry mine mine p2 starred",
            "acorn/oak ada/tidepool ferry/gate lantern/wick",
            "No new list of your repos: no",
        ),
        (ALL, 0, &all, "mine p2", five, ""),
        (ALL, 0, &all, "", five, ""),
        (ALL, 0, &fresh, "mine mine p2", two, ""),
        // Too late to go on: places move while people push.
        (BROKEN, 901, &mine, "mine mine p2", two, "No new list of your repos: no"),
        (ALL, HALF + 1, &mine, "mine mine p2", two, ""),
        (LESS, 901, &mine, "mine", "ada/reef", ""),
        // Nothing answers, and the last lists are still there.
        (&[], 901, &near, "ferry starred", near_two, "2 lists of GitHub did not come: no"),
        // A known list only brings its news, and the next day all of it.
        (
            NEWS,
            901,
            &near,
            "ferry starred",
            "acorn/oak bo/elm ferry/buoy ferry/gate lantern/wick",
            "",
        ),
        (ALL, FULL, &near, "ferry starred", near_two, ""),
        (ACORN, 0, &acorn, "acorn acorn p2", "acorn/elm acorn/oak", ""),
        (
            ALL,
            0,
            &json!({"show": [], "owners": ["nobody"]}),
            "nobody",
            "",
            "No new list of the repos of nobody: no",
        ),
    ] {
        room.wait(later);
        room.on("", move |call| Ok(page(call, pages)));
        room.calls();
        let look = room.scan(&Scan { options: options.clone(), ..Scan::default() });
        let mut places = room.calls().iter().map(place).collect::<Vec<_>>();
        places.retain(|place| place != "pulls" && place != "me");
        places.sort();
        let why = format!("{options} after {later}");
        assert_eq!(places.join(" "), asked, "{why}");
        assert_eq!(heard(&look), (repos.to_string(), problem.to_string()), "{why}");
    }

    // After the limit nothing is asked until it ends. The other limit is open.
    room.wait(901);
    room.on("", |call| {
        Ok(match call.path.as_str() {
            "graphql" => reply(200, r#"{"errors":[{"type":"RATE_LIMITED","message":"No"}]}"#)
                .with("retry-after", 600),
            _ => reply(204, ""),
        })
    });
    room.calls();
    let scan = Scan { options: mine.clone(), fresh: true, ..Scan::default() };
    for (later, calls) in [(0, 1), (0, 0), (601, 1)] {
        room.wait(later);
        let end = room.scan(&scan).end().clone().expect_err("limited");
        assert_eq!(room.calls().len(), calls);
        assert!(end.again && end.to_string().ends_with("no more requests for 10 minutes"), "{end}");
    }
    let mut oak = Item::new(ItemId::new("x"), "repo", "oak");
    oak.same_as.push("git:github.com/acorn/oak".into());
    room.act(Some(&oak), "star", &Default::default()).expect("starred");

    // A star shows at once, and survives the next look.
    room.wait(601);
    room.on("", |call| Ok(page(call, ALL)));
    let options = json!({"show": ["mine", "starred"]});
    room.scan(&Scan { options: options.clone(), ..Scan::default() });
    for starred in [false, true] {
        let mut oak = node("acorn/oak 2026-01-02");
        oak["viewerHasStarred"] = starred.into();
        room.says("", json!({"data": {"repository": oak}}));
        let changed = ["/code/acorn", "github:acorn/oak"].map(str::to_string).to_vec();
        let look = room.scan(&Scan { options: options.clone(), changed, ..Scan::default() });
        let gone = Batch::Gone(vec![ItemId::new("github:acorn/oak")]);
        assert_eq!(look.items == [gone], !starred, "only the star kept it in the list");
        let all = heard(&room.scan(&Scan { options: options.clone(), ..Scan::default() })).0;
        assert_eq!(all.contains("acorn/oak"), starred);
    }
    room.calls();
    let changed = vec!["/code/ada/tidepool".to_string()];
    assert!(room.scan(&Scan { changed, ..Scan::default() }).items.is_empty());
    assert!(room.calls().is_empty(), "a path of another plugin");
}

#[test]
fn pages_come_one_by_one_and_slow_ones_in_pieces() {
    // The most repos that GitHub can give at a time, and how many we ask for.
    for (most, sizes) in [(100, vec![50, 100]), (20, vec![50, 25, 12, 12]), (0, vec![50, 25, 12])] {
        let room = Room::new();
        room.on("", move |call| {
            Ok(match variables(call)["first"].as_u64() {
                Some(first) if first > most => reply(502, ""),
                _ => page(call, ALL),
            })
        });
        let look = room.scan(&Scan { options: json!({"show": ["mine"]}), ..Scan::default() });
        let asked = room.calls();
        let asked = asked.iter().filter_map(|call| variables(call)["first"].as_u64());
        assert_eq!(asked.collect::<Vec<_>>(), sizes);
        let again = look.end().as_ref().is_err_and(|problem| problem.again);
        assert_eq!((look.end().is_err(), again), (most == 0, most == 0), "it gives up");
        let puts = look.items.iter().filter(|batch| matches!(batch, Batch::Put(_)));
        assert!(most == 0 || puts.count() > 3, "each page comes on its own");
    }
    // Without its main part, an answer says why it is not there.
    for (answer, title) in [
        (json!({"viewer": {}}), "GitHub does not say who you are"),
        (json!({"root": {"list": {"nodes": null}}}), "No new list of your repos"),
    ] {
        let room = Room::new();
        let errors = json!([{"type": "INSUFFICIENT_SCOPES", "message": "needs more"}]);
        let refusal = json!({"data": answer, "errors": errors}).to_string();
        let knows_me = title.contains("list");
        room.on("", move |call| {
            Ok(match place(call).as_str() {
                "me" if knows_me => page(call, ALL),
                _ => reply(200, &refusal),
            })
        });
        let look = room.scan(&Scan { options: json!({"show": ["mine"]}), ..Scan::default() });
        let problem = look.end().as_ref().expect_err("too few rights");
        assert_eq!((&*problem.title, &*problem.fixes[0].id), (title, "scopes"));
        assert_eq!(known_me(&room.github.api).is_some(), knows_me);
    }
    // A cancel is no problem, and completes nothing.
    let (room, cancel) = (Room::new(), Cancel::default());
    let stop = cancel.clone();
    room.on("", move |call| {
        if place(call) == "mine" {
            stop.cancel();
        }
        Ok(page(call, ALL))
    });
    let look = hear(&cancel, |sink| room.github.scan(&Scan::default(), sink));
    assert_eq!(look.end(), &Ok(()));
    assert!(!look.items.contains(&Batch::Complete));
}

#[test]
fn a_wrong_setting_is_named() {
    for (options, word) in [
        (json!({"active": "soon"}), "soon"),
        (json!({"every": "all"}), "every"),
        (json!({"show": ["stared"]}), "stared"),
        (json!({"shows": []}), "shows"),
    ] {
        let scan = Scan { source: "work".to_string(), options, ..Scan::default() };
        let text = Options::read(&scan).expect_err("wrong").to_string();
        assert!(text.contains("\"work\"") && text.contains(word), "{text}");
    }
}

// spec: docs/specs/items.md#1,2
// spec: docs/specs/strangers.md#1
#[test]
fn a_repo_becomes_an_item_and_near_things_have_a_lower_tier() {
    let organizations = vec![Owner { login: "ferry".to_string(), ..Owner::default() }];
    let me = Me { login: "Ada".to_string(), organizations };
    let repo = |about: &str| Repo::read(&node(about)).expect("a repo");
    let item = repo("Ada/Tidepool 2026-12-20").item(&me, false);
    let site = item.site.as_ref().map(|site| &*site.url);
    assert_eq!((item.id.as_str(), item.prefix.as_deref()), ("github:ada/tidepool", Some("Ada/")));
    assert_eq!(item.parent, Some(repo::id("ada")));
    assert_eq!(item.same_as, ["git:github.com/ada/tidepool"]);
    assert_eq!(
        (item.about.as_deref(), site),
        (Some("Tide charts"), Some("https://tides.example.com"))
    );
    assert_eq!(Vec::from_iter(&item.flags), ["mine", "private", "remote", "starred"]);
    assert_eq!((&*item.facts["lang"], &*item.facts["stars"]), ("Rust", "12"));
    assert_eq!(item.changed, json!("2026-12-20T00:00:00Z").time());
    // An empty repo has no language, no push and no texts.
    assert!(Repo::read(&json!({"name": "new", "owner": {"login": "ferry"}, "description": null}))
        .is_some());
    assert!(Repo::read(&json!({"name": "no owner"})).is_none());
    // A fork brings the website and the pushes of a stranger.
    for (about, fork, contributed, trusted, untouched, tier) in [
        ("Ada/reef 2024-06-01", false, false, true, false, Tier::Mine),
        ("Ada/reef 2024-06-01", true, false, false, true, Tier::Mine),
        ("ada/reef 2025-02-01", true, false, false, false, Tier::Mine),
        ("Ferry/reef 2025-02-01", false, false, false, false, Tier::Ours),
        ("lantern/reef 2025-02-01", false, true, false, false, Tier::Ours),
        ("lantern/reef 2025-02-01", false, false, false, false, Tier::Others),
    ] {
        let item = Repo { fork, ..repo(about) }.item(&me, contributed);
        let site = item.site.as_ref().expect("a website").trusted;
        assert_eq!((site, item.is("untouched"), item.tier), (trusted, untouched, tier), "{about}");
        assert_eq!(item.is("contributed"), contributed);
    }
}

#[test]
fn a_search_asks_in_the_words_of_github() {
    let gate = ("github:ferry/tide-gate", Tier::Ours);
    let far = ("github:lantern/tidepool", Tier::Others);
    let all = "tide language:\"rust\" in:name,description fork:true";
    let near = format!("{all} user:Ada user:Ferry");
    for (text, repos, asked) in [
        ("tide lang:rust is:dirty", vec![gate, gate, far], vec![all, &near]),
        (
            "@lantern \"tide pool\"",
            vec![gate],
            vec!["\"tide pool\" in:name,description fork:true user:lantern"],
        ),
        ("", vec![], vec![]),
        ("t", vec![], vec![]),
        ("is:dirty", vec![], vec![]),
        ("!tide", vec![], vec![]),
        ("@\"a b\"", vec![], vec![]),
    ] {
        let room = Room::new();
        room.on("", |call| {
            let data = variables(call)["words"].as_str().map_or_else(viewer, |words| {
                let mut nodes = vec![node("ferry/tide-gate 2020-01-01")];
                if !words.contains("user:") {
                    nodes.extend(["dull/tide 2026-12-01", "lantern/tidepool 2026-12-01"].map(node));
                }
                json!({"found": {"nodes": nodes}})
            });
            Ok(reply(200, &json!({ "data": data }).to_string()))
        });
        let scan = Scan { options: json!({"skip": ["Dull"]}), ..Scan::default() };
        let look = hear(&Cancel::default(), |sink| room.github.search(&scan, text, sink));
        assert_eq!(look.end(), &Ok(()));
        let mut found = Vec::new();
        for batch in &look.items {
            let Batch::Put(items) = batch else { panic!("only items: {batch:?}") };
            let items = items.iter().filter(|item| item.kind == "repo");
            found.extend(items.map(|item| (item.id.as_str(), item.tier)));
        }
        found.sort();
        assert_eq!(found, repos, "{text}: each search shows on its own");
        let calls = room.calls();
        let mut words =
            calls.iter().filter_map(|call| variables(call)["words"].as_str()).collect::<Vec<_>>();
        words.sort();
        assert_eq!(words, asked, "{text}");
    }
}
