use super::super::{
    repo::tests::me,
    tape::{desk, hear, reply, Tape},
};
use super::*;
use navgator_core::item::ItemId;

fn item(local: bool) -> Item {
    let mut item = Item::new(ItemId::new("x"), kind::REPO, "tidepool");
    item.same_as = vec!["git:github.com/acorn/tidepool".to_string()];
    item.path = local.then(|| "/code/tidepool".to_string());
    item
}

fn values(pairs: &[(&str, &str)]) -> Values {
    let pairs = pairs.iter();
    pairs
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn go(tape: &Tape, item: Option<&Item>, id: &str, with: &Values) -> Result<Outcome, Problem> {
    let (api, _) = desk(tape);
    let heard = hear(&Cancel::default(), |sink| {
        sink.done(run(&api, item, id, with, &sink));
    });
    heard.end().clone()?;
    match heard.items.into_iter().last() {
        Some(Step::Finished(outcome)) => Ok(outcome),
        other => panic!("it ends with an outcome: {other:?}"),
    }
}

/// The plugin, the id and the values of the action that follows.
fn next(outcome: &Outcome) -> (&str, &str, Values) {
    match &outcome.then {
        Some(Effect::Action(action)) => (&action.plugin, &action.id, action.values.clone()),
        other => panic!("another action follows: {other:?}"),
    }
}

#[test]
fn a_repo_offers_what_fits_its_place() {
    let ids = |item: &Item| {
        let actions = actions(item).into_iter();
        actions.map(|action| action.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(&item(false)), [OPEN, CLONE, STAR]);
    let mut here = item(true);
    here.flags.insert("starred".to_string());
    assert_eq!(ids(&here), [OPEN, FROM_PULL, FROM_ISSUE, UNSTAR]);
    here.kind = kind::WORKTREE.to_string();
    assert_eq!(ids(&here), [OPEN, FROM_PULL, FROM_ISSUE]);
    here.same_as.clear();
    assert!(ids(&here).is_empty());
}

#[test]
fn a_clone_is_the_work_of_git() {
    let tape = Tape::default();
    let outcome = go(&tape, Some(&item(false)), CLONE, &Values::new()).expect("it works");
    let address = values(&[("address", "https://github.com/acorn/tidepool")]);
    assert_eq!(next(&outcome), ("git", "clone", address));
    assert!(tape.calls().is_empty());
}

#[test]
fn a_star_is_set_and_the_list_looks_again() {
    let tape = Tape::default();
    tape.on("user/starred/acorn/tidepool", |_| reply(204, ""));
    for (id, method) in [(STAR, "PUT"), (UNSTAR, "DELETE")] {
        tape.forget_calls();
        let outcome = go(&tape, Some(&item(true)), id, &Values::new()).expect("it works");
        assert_eq!(outcome.changed, ["github:acorn/tidepool"]);
        assert_eq!(tape.calls()[0].method, method);
    }
    tape.on("user/starred/acorn/tidepool", |_| {
        reply(403, r#"{"message":"No"}"#)
    });
    let problem = go(&tape, Some(&item(true)), STAR, &Values::new()).expect_err("refused");
    assert_eq!(problem.to_string(), "acorn/tidepool got no star: No");
}

#[test]
fn a_pull_request_becomes_the_fields_of_a_worktree() {
    let tape = Tape::default();
    let pull = |number: u64, home: &str| {
        json!({"number": number, "title": "Moon", "user": {"login": "bo"},
            "head": {"ref": "feat/moon", "repo": {"full_name": home}},
            "base": {"repo": {"full_name": "acorn/tidepool"}}})
        .to_string()
    };
    let (own, fork) = (pull(4, "acorn/tidepool"), pull(5, "bo/tidepool"));
    tape.on("repos/acorn/tidepool/pulls/4", move |_| reply(200, &own));
    tape.on("repos/acorn/tidepool/pulls/5", move |_| reply(200, &fork));
    let from = |text: &str| {
        let outcome = go(
            &tape,
            Some(&item(true)),
            FROM_PULL,
            &values(&[("number", text)]),
        );
        outcome.map(|outcome| next(&outcome).2)
    };
    let own = values(&[("from", "feat/moon"), ("branch", "feat/moon")]);
    for text in [
        "4",
        "#4",
        "https://github.com/acorn/tidepool/pull/4",
        "#4 Moon 7",
    ] {
        assert_eq!(from(text).as_ref(), Ok(&own), "{text}");
    }
    let fork = values(&[("from", "pull/5/head"), ("branch", "pr-5-feat/moon")]);
    assert_eq!(from("5"), Ok(fork));
    assert!(from("moon").is_err());
    assert!(from("99").is_err_and(|problem| problem.title.contains("#99")));
}

#[test]
fn an_issue_names_the_branch() {
    let tape = Tape::default();
    tape.on("repos/acorn/tidepool/issues/12", |_| {
        reply(200, r#"{"number": 12, "title": "Fix: the `tides` & Moon, when nobody at all looks at the harbour"}"#)
    });
    let outcome = go(
        &tape,
        Some(&item(true)),
        FROM_ISSUE,
        &values(&[("number", "12")]),
    );
    let outcome = outcome.expect("it works");
    let branch = values(&[("branch", "12-fix-the-tides-moon-when-nobody-at-all-looks")]);
    assert_eq!(next(&outcome), ("git", "worktree", branch));
}

#[test]
fn suggestions_filter_and_hide_pull_requests_among_issues() {
    let tape = Tape::default();
    tape.on(
        "repos/acorn/tidepool/issues?state=open&per_page=100",
        |_| {
            reply(
                200,
                r#"[{"number": 1, "title": "Wet feet", "user": {"login": "bo"}},
            {"number": 2, "title": "Wet code", "pull_request": {}},
            {"number": 3, "title": "Dry"}]"#,
            )
        },
    );
    let (api, _) = desk(&tape);
    let ask = |typed: &str| {
        let with = values(&[("number", typed)]);
        let heard = hear(&Cancel::default(), |sink| {
            let item = item(true);
            let end = suggest(
                &api,
                &Options::default(),
                Some(&item),
                FROM_ISSUE,
                "number",
                &with,
                &sink,
            );
            sink.done(end);
        });
        assert_eq!(heard.end(), &Ok(()));
        let last = heard.items.into_iter().last().expect("suggestions");
        last.into_iter().map(|one| one.value).collect::<Vec<_>>()
    };
    assert_eq!(ask(""), ["1", "3"]);
    assert_eq!(ask("wet"), ["1"]);
    assert_eq!(ask("#3"), ["3"]);
    assert_eq!(tape.calls().len(), 1, "one question for the whole word");
}

#[test]
fn a_new_repo_is_made_where_the_user_wants_it() {
    let tape = Tape::default();
    tape.on("graphql", |_| {
        reply(
            200,
            r#"{"data":{"viewer":{"login":"ada","organizations":{"nodes":[]}}}}"#,
        )
    });
    for path in [
        "user/repos",
        "orgs/ferry/repos",
        "repos/acorn/seed/generate",
    ] {
        tape.on(path, |call| {
            let body = call.body.as_ref().expect("the repo");
            let owner = if call.path == "user/repos" {
                "ada"
            } else {
                "ferry"
            };
            reply(
                201,
                &json!({"name": body["name"], "owner": {"login": owner}}).to_string(),
            )
        });
    }
    let make = |more: &[(&str, &str)]| {
        tape.forget_calls();
        let mut with = values(&[("name", "reef"), ("clone", "true"), ("readme", "true")]);
        with.extend(values(more));
        let outcome = go(&tape, None, NEW_REPO, &with).expect("it works");
        let call = tape.calls().pop().expect("a call");
        (outcome, call.path, call.body.expect("the repo"))
    };
    let (outcome, path, body) = make(&[]);
    assert_eq!(path, "user/repos");
    assert_eq!(
        (&body["private"], &body["auto_init"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(outcome.select, Some(ItemId::new("github:ada/reef")));
    let address = values(&[("address", "https://github.com/ada/reef")]);
    assert_eq!(next(&outcome), ("git", "clone", address));

    let (outcome, path, body) = make(&[("owner", "ferry"), ("seen", "public"), ("clone", "false")]);
    assert_eq!(
        (path.as_str(), &body["private"]),
        ("orgs/ferry/repos", &json!(false))
    );
    assert_eq!(outcome.then, None);
    let (_, path, body) = make(&[("owner", "ferry"), ("template", "acorn/seed")]);
    assert_eq!(path, "repos/acorn/seed/generate");
    assert_eq!(body["owner"], "ferry");

    tape.forget_calls();
    go(&tape, None, NEW_REPO, &values(&[("name", "a b")])).expect_err("a wrong name");
    assert!(tape.calls().is_empty());
}

#[test]
fn the_form_knows_the_accounts_and_what_is_wrong() {
    let mut near = item(false);
    near.same_as = vec!["git:github.com/ferry/gate".to_string()];
    let form = creators(Some(&me()), Some(&near)).remove(0);
    assert_eq!(
        (form.fields[0].id.as_str(), form.fields[0].value.as_str()),
        ("owner", "ferry")
    );
    let form = creators(None, None).remove(0);
    assert_eq!(form.fields[0].id, "name", "nobody to choose from");

    let look = |pairs: &[(&str, &str)]| {
        outlook(
            Some(&me()),
            |_, name| name == "reef",
            NEW_REPO,
            &values(pairs),
        )
    };
    let good = look(&[("name", "tide")]);
    assert_eq!(
        (good.result.as_str(), good.wrong.len()),
        ("github.com/Ada/tide", 0)
    );
    let bad: [&[(&str, &str)]; 4] = [
        &[],
        &[("name", "a b")],
        &[("name", "reef")],
        &[("name", "tide"), ("template", "seed")],
    ];
    for pairs in bad {
        assert_eq!(look(pairs).wrong.len(), 1, "{pairs:?}");
    }
}

#[test]
fn a_problem_offers_a_way_out_that_runs() {
    let tape = Tape::default();
    for (id, program) in [("install", "brew"), ("sign-in", "gh"), ("scopes", "gh")] {
        let outcome = go(&tape, None, id, &Values::new()).expect("it works");
        let Some(Effect::Terminal {
            program: Some(have),
            ..
        }) = outcome.then
        else {
            panic!("a terminal opens");
        };
        assert_eq!(have, program);
    }
    let outcome = go(
        &tape,
        None,
        "open-url",
        &values(&[("url", "https://example.com")]),
    );
    let url = Effect::OpenUrl("https://example.com".to_string());
    assert_eq!(outcome.expect("it works").then, Some(url));
}
