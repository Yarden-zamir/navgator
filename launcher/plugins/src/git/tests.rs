use super::{fixture::*, *};
use navgator_core::{
    item::ItemId,
    memory::{hear, Heard},
    plugin::{values, Cancel},
};
use serde_json::json;

fn run(item: Option<&Item>, action: &str, values: &Values) -> Heard<Step> {
    hear(&Cancel::default(), |sink| Git::default().run(item, action, values, sink))
}

/// The git preview: each state of it, and the end.
fn preview(item: &Item) -> Heard<Doc> {
    hear(&Cancel::default(), |sink| Git::default().preview(item, "git", sink))
}

#[test]
fn each_item_offers_what_fits() {
    let desk = Desk::new();
    let git = Git::default();
    let ids = |actions: Vec<Action>| {
        actions.into_iter().map(|action| action.id).collect::<Vec<_>>().join(" ")
    };
    let mut clone = item(&desk.clone_of("acorn/tidepool"), kind::REPO);
    clone.facts = values([("branch", "main")]);
    let bare = item(&desk.container_of("acorn/lantern"), kind::REPO);
    let tree = item(&desk.path("code/acorn/lantern/main"), kind::WORKTREE);
    let folder = item(&desk.path("code"), kind::FOLDER);
    let mut away = Item::new(ItemId::new("github:acorn/kettle"), kind::REPO, "kettle");
    away.same_as.push("git:github.com/acorn/kettle".into());
    for (item, actions, tabs) in [
        (&clone, "worktree fetch switch", 1),
        (&bare, "worktree fetch", 1),
        (&tree, "worktree fetch switch remove", 1),
        (&folder, "", 0),
        (&away, "clone", 0),
    ] {
        assert_eq!(ids(git.actions(item)), actions, "{}", item.id);
        assert_eq!(git.tabs(item).len(), tabs, "{}", item.id);
    }

    let url = "https://github.com/acorn/kettle";
    let clone = &git.actions(&away)[0];
    assert_eq!((clone.values["url"].as_str(), clone.fields[0].value.as_str()), (url, url));
    let form = &git.creators(Some(&away))[1].fields;
    assert_eq!((form.len(), &clone.fields[1..]), (3, &form[1..]), "the same form");

    assert_eq!(ids(git.creators(None)), "new clone");
    assert_eq!(git.creators(Some(&bare))[0].fields, git.actions(&bare)[0].fields);
    assert_eq!(ids(git.creators(Some(&bare))), "worktree new clone");
}

// spec: docs/specs/forms.md#1
#[test]
fn the_form_shows_the_path_that_it_makes() {
    let at = Project::new();
    let clone = item(&at.path, kind::REPO);
    let code = at.desk.path("code/acorn");
    let look = |action: &str, values: &Values| Git::default().outlook(Some(&clone), action, values);
    let ask = values([("branch", "fix the tide")]);
    let made = code.join("tidepool.fix-the-tide");
    // Once it is open, opening it again leads there.
    for _ in ["new", "open"] {
        assert_eq!(look("worktree", &ask).result, paths::show(&made));
        let heard = run(Some(&clone), "worktree", &ask);
        assert!(heard.items.len() > 1 || made.exists(), "it says what it does");
        let Ok(Step::Finished(outcome)) = heard.last() else {
            panic!("it ends with an outcome");
        };
        assert_eq!(outcome.select, Some(ItemId::path(&made.to_string_lossy())));
    }

    let folder = code.to_string_lossy();
    for (action, ask, wrong) in [
        ("worktree", values([("branch", "a..b")]), "branch"),
        ("worktree", values([("branch", "x"), ("folder", &*folder)]), "folder"),
        ("switch", values([("branch", "a..b")]), "branch"),
        ("new", values([("name", "tidepool")]), "name"),
    ] {
        assert_eq!(look(action, &ask).wrong[0].0, wrong, "{action}");
    }
    for (action, ask) in [("new", ("name", "kettle")), ("clone", ("url", "acorn/kettle"))] {
        assert_eq!(look(action, &values([ask])).result, paths::show(&code.join("kettle")));
    }
}

// spec: docs/specs/forms.md#2
#[test]
fn suggestions_come_from_here_and_then_from_the_remote() {
    let at = Project::new();
    at.desk.git(&at.origin, "branch reef-new main");
    let clone = item(&at.path, kind::REPO);
    let ask = |field: &str, text: &str| {
        let values = values([(field, text)]);
        let heard = hear(&Cancel::default(), |sink| {
            Git::default().suggest(Some(&clone), "worktree", field, &values, sink);
        });
        assert_eq!(heard.end(), &Ok(()));
        let names = |list: Vec<Suggestion>| list.into_iter().map(|one| one.value).collect();
        heard.items.into_iter().map(names).collect::<Vec<Vec<_>>>()
    };
    let reef = "origin/feat/reef";
    assert_eq!(ask("branch", "reef"), [vec![reef], vec![reef, "origin/reef-new"]]);
    assert_eq!(ask("base", "main"), [["main"]]);
    let start = at.desk.path("code/ac");
    let folder = paths::show(&at.desk.path("code/acorn"));
    assert_eq!(ask("folder", &start.to_string_lossy()), [[folder]]);
}

#[test]
fn a_problem_names_what_is_wrong() {
    let git = Git::default();
    assert!(git.configure(&json!({ "worktree": "x" })).is_err());
    git.configure(&json!({ "run": ["wt-new", "{branch}"] })).expect("valid");
    assert_eq!(git.settings().run.len(), 2);
    assert!(run(None, "fetch", &Values::new()).end().is_err());
    let desk = Desk::new();
    desk.git(".", "init -q alone");
    for (name, wrong) in [("gone", "is gone"), ("alone", "has no remote")] {
        let heard = run(Some(&item(&desk.path(name), kind::REPO)), "fetch", &Values::new());
        let problem = heard.end().clone().expect_err(name).to_string();
        assert!(problem.contains(wrong), "{problem}");
    }
}

#[test]
fn a_preview_works_for_every_kind() {
    let desk = Desk::new();
    let bare = desk.container_of("acorn/lantern");
    let mut branch = Item::new(ItemId::new("branch:x"), kind::BRANCH, "feat/reef");
    branch.facts = values([("repo", &*bare.to_string_lossy()), ("remote", "origin")]);
    for item in [
        item(&desk.clone_of("acorn/tidepool"), kind::REPO),
        item(&bare, kind::REPO),
        item(&bare.join("main"), kind::WORKTREE),
        branch,
    ] {
        assert_eq!(Git::default().tabs(&item).len(), 1);
        let heard = preview(&item);
        assert_eq!((heard.items.len(), heard.end()), (2, &Ok(())), "{}", item.id);
    }
}

/// An agent can remove a worktree while its row is still in the list.
#[test]
fn a_worktree_that_is_gone_stands_for_no_other() {
    let desk = Desk::new();
    let bare = desk.container_of("acorn/lantern");
    let clone = desk.clone_of("acorn/tidepool");
    for (repo, main, tree) in [
        (&bare, bare.join("main"), bare.join("fix")),
        (&clone, clone.clone(), clone.join(".claude/worktrees/agent")),
    ] {
        desk.git(repo, &format!("worktree add -q -b fix {}", tree.display()));
        desk.git(repo, &format!("worktree remove {}", tree.display()));
        let gone = item(&tree, kind::WORKTREE);
        let heard = run(Some(&gone), "switch", &values([("branch", "feat/reef")]));
        let problem = heard.end().clone().expect_err("it is gone").to_string();
        assert!(problem.contains("is gone"), "{problem}");
        assert_eq!(desk.git(main, "branch --show-current"), "main");
        let heard = preview(&gone);
        assert!(heard.items.is_empty() && heard.end().is_err(), "no state of another");
        // The repo itself still has its best checkout.
        assert_eq!(preview(&item(repo, kind::REPO)).end(), &Ok(()));
    }
}

// spec: docs/specs/checkouts.md#5
#[test]
fn a_fetch_never_writes_over_commits_that_are_only_here() {
    let desk = Desk::new();
    let origin = desk.origin("acorn/lantern");
    desk.git(".", &format!("clone -q --mirror {} mirror.git", origin.display()));
    let mirror = desk.path("mirror.git");
    let repo = item(&mirror, kind::REPO);
    let fetch = || run(Some(&repo), "fetch", &Values::new()).end().clone();
    let stays = |name: &str| {
        let problem = fetch().expect_err("it would go").to_string();
        assert!(problem.contains(&format!("not have: {name}. Push")), "{problem}");
        desk.id(&mirror, name)
    };
    desk.git(&mirror, "worktree add -q ../tree feat/reef");
    let tree = desk.path("tree");
    let mine = desk.commit(&tree, "mine");
    desk.git(&tree, "checkout -q --detach");
    assert_eq!(stays("feat/reef"), mine);
    // The same for a new worktree that asks for the branch there.
    let folder = desk.path("new");
    let start = [("branch", "new"), ("base", "origin/feat/reef")];
    let ask = values([start[0], start[1], ("folder", &*folder.to_string_lossy())]);
    assert_eq!(run(Some(&repo), "worktree", &ask).end(), &Ok(()));
    assert_eq!(desk.id(&mirror, "feat/reef"), mine);

    // The remote has it now, under another name.
    desk.git(&tree, &format!("push -q {} HEAD:refs/heads/other", origin.display()));
    fetch().expect("nothing is lost");
    assert_ne!(desk.id(&mirror, "feat/reef"), mine);
    assert_eq!(desk.id(&mirror, "other"), mine);

    // With `prune`, a branch that is only here would go too.
    desk.git(&tree, "checkout -q -b here");
    desk.commit(&tree, "more");
    desk.git(&tree, "checkout -q --detach main");
    fetch().expect("it stays");
    desk.git(&mirror, "config fetch.prune true");
    stays("here");
}
