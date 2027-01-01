use super::super::tape::{reply, viewer, Room};
use super::*;
use navgator_core::{
    item::ItemId,
    memory::hear,
    plugin::{values, Plugin},
};
use serde_json::json;

const STARS: &str = "user/starred/acorn/tidepool";

fn item(local: bool) -> Item {
    Item {
        same_as: vec!["git:github.com/acorn/tidepool".into()],
        path: local.then(|| "/code/tidepool".to_string()),
        ..Item::new(ItemId::new("x"), kind::REPO, "tidepool")
    }
}

/// What follows when git gets this value for its form.
fn git(id: &str, field: &str, value: &str) -> Option<Effect> {
    Some(Effect::Action(Box::new(hand_over(id, field, value.to_string()))))
}

#[test]
fn a_repo_offers_what_fits_its_place() {
    let ids = |item: &Item| {
        let actions = actions(item).into_iter();
        actions.map(|action| action.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(&item(false)), [OPEN, STAR]);
    let mut here = item(true);
    here.flags.insert("starred".to_string());
    assert_eq!(ids(&here), [OPEN, FROM_PULL, FROM_ISSUE, UNSTAR]);
    here.kind = kind::WORKTREE.to_string();
    assert_eq!(ids(&here), [OPEN, FROM_PULL, FROM_ISSUE]);
    here.same_as.clear();
    assert!(ids(&here).is_empty());
}

#[test]
fn a_star_is_set_and_the_list_looks_again() {
    let room = Room::new();
    let star = |id: &str| room.act(Some(&item(true)), id, &Values::new());
    room.on(STARS, |_| reply(204, ""));
    for (id, method) in [(STAR, "PUT"), (UNSTAR, "DELETE")] {
        assert_eq!(star(id).expect("it works").changed, ["github:acorn/tidepool"]);
        assert_eq!(room.calls()[0].method, method);
    }
    room.on(STARS, |_| reply(403, r#"{"message":"No"}"#));
    let problem = star(STAR).expect_err("refused");
    assert_eq!(problem.to_string(), "acorn/tidepool got no star: No");
}

// spec: docs/specs/checkouts.md#7
#[test]
fn a_pull_request_or_an_issue_becomes_a_worktree() {
    let room = Room::new();
    for (number, home) in [(4, "acorn/tidepool"), (5, "bo/tidepool")] {
        let pull = json!({"number": number,
            "head": {"ref": "feat/moon", "repo": {"full_name": home}},
            "base": {"repo": {"full_name": "acorn/tidepool"}}});
        room.says(&format!("repos/acorn/tidepool/pulls/{number}"), pull);
    }
    let title = "Fix: the `tides` & Moon, when nobody at all looks at the harbour";
    room.says("repos/acorn/tidepool/issues/12", json!({"number": 12, "title": title}));
    let from = |id: &str, text: &str| {
        let outcome = room.act(Some(&item(true)), id, &values([(NUMBER, text)]))?;
        // It is for the repo, whatever it began with.
        let Some(Effect::Action(then)) = outcome.then else { panic!("git goes on") };
        assert_eq!(then.on, Some("git:github.com/acorn/tidepool".into()));
        Ok::<_, Problem>(Some(Effect::Action(Box::new(Action { on: None, ..*then }))))
    };
    for text in ["4", "#4", "https://github.com/acorn/tidepool/pull/4", "#4 Moon 7"] {
        assert_eq!(from(FROM_PULL, text), Ok(git("worktree", "branch", "feat/moon")), "{text}");
    }
    assert_eq!(from(FROM_PULL, "5"), Ok(git("worktree", "branch", "#5")), "of a fork");
    let issue = git("worktree", "branch", "12-fix-the-tides-moon-when-nobody-at-all-looks");
    assert_eq!(from(FROM_ISSUE, "12"), Ok(issue));
    assert!(from(FROM_PULL, "moon").is_err());
    assert!(from(FROM_PULL, "99").is_err_and(|problem| problem.title.contains("#99")));
}

#[test]
fn suggestions_filter_and_hide_pull_requests_among_issues() {
    let room = Room::new();
    room.says(
        "repos/acorn/tidepool/issues?state=open&per_page=100",
        json!([
            {"number": 1, "title": "Wet feet", "user": {"login": "bo"}},
            {"number": 2, "title": "Wet code", "pull_request": {}},
            {"number": 3, "title": "Dry"},
        ]),
    );
    for (typed, numbers) in [("", vec!["1", "3"]), ("wet", vec!["1"]), ("#3", vec!["3"])] {
        let heard = hear(&Cancel::default(), |sink| {
            let with = values([(NUMBER, typed)]);
            room.github.suggest(Some(&item(true)), FROM_ISSUE, NUMBER, &with, sink);
        });
        let found = heard.last().expect("suggestions");
        assert_eq!(found.iter().map(|one| &one.value).collect::<Vec<_>>(), numbers);
    }
    assert_eq!(room.calls().len(), 1, "one question for the whole word");
}

#[test]
fn a_new_repo_is_made_where_the_user_wants_it() {
    let room = Room::new();
    room.says("graphql", viewer());
    for (path, owner) in [
        ("user/repos", "ada"),
        ("orgs/ferry/repos", "ferry"),
        ("repos/acorn/seed/generate", "ferry"),
    ] {
        room.says(path, json!({"name": "reef", "owner": {"login": owner}}));
    }
    let make = |more: Values| {
        let mut with = values([("name", "reef"), ("clone", "true"), ("readme", "true")]);
        with.extend(more);
        let outcome = room.act(None, new_repo::ID, &with).expect("it works");
        let call = room.calls().pop().expect("a call");
        (outcome, call.path, call.body.expect("the repo"))
    };
    let (outcome, path, body) = make(values([]));
    assert_eq!(path, "user/repos");
    assert!(body["private"] == true && body["auto_init"] == true, "{body}");
    assert_eq!(outcome.select, Some(ItemId::new("github:ada/reef")));
    assert_eq!(outcome.then, git("clone", "url", "https://github.com/ada/reef"));

    let (outcome, path, body) =
        make(values([("owner", "ferry"), ("seen", "public"), ("clone", "false")]));
    assert_eq!((path.as_str(), &body["private"]), ("orgs/ferry/repos", &json!(false)));
    assert_eq!(outcome.then, None);
    let (_, path, body) = make(values([("owner", "ferry"), ("template", "acorn/seed")]));
    assert_eq!((path.as_str(), &body["owner"]), ("repos/acorn/seed/generate", &json!("ferry")));

    room.act(None, new_repo::ID, &values([("name", "a b")])).expect_err("a wrong name");
    assert!(room.calls().is_empty());
}

#[test]
fn the_form_knows_the_accounts_and_what_is_wrong() {
    let room = Room::new();
    let first = |near: Option<&Item>| {
        let mut form = room.github.creators(near).remove(0);
        let field = form.fields.remove(0);
        (field.id, field.value)
    };
    assert_eq!(first(None), ("name".to_string(), String::new()), "nobody to choose from");
    let list = json!({"nodes": [super::super::tape::node("ada/reef 2026-12-20")]});
    room.on("graphql", move |call| {
        let mut answer = viewer();
        answer["data"]["root"] = json!({"list": list});
        assert!(call.etag.is_none());
        reply(200, &answer.to_string())
    });
    room.list(json!({"show": ["mine"]}));
    let mut near = item(false);
    near.same_as = vec!["git:github.com/ferry/gate".into()];
    assert_eq!(first(Some(&near)), ("owner".to_string(), "Ferry".to_string()));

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
}

// spec: docs/specs/actions.md#12
#[test]
fn a_problem_offers_a_way_out_that_runs() {
    let room = Room::new();
    let run = |id: &str| {
        let with = values([("url", "https://example.com")]);
        room.act(None, id, &with).expect("it works").then
    };
    for (id, start) in [("install", "brew"), ("sign-in", "gh"), ("scopes", "gh")] {
        let effect = run(id);
        let Some(Effect::Terminal { program, args, .. }) = effect else {
            panic!("a terminal opens: {effect:?}");
        };
        assert_eq!(program.as_deref(), Some(start));
        assert!(args.len() > 1);
    }
    assert_eq!(run("open-url"), Some(Effect::OpenUrl("https://example.com".to_string())));
}
