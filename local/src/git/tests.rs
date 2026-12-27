use super::{fixture::Desk, *};
use navgator_core::{
    item::ItemId,
    plugin::{Cancel, Event},
};
use serde_json::json;
use std::sync::Mutex;

fn item(path: &Path, word: &str) -> Item {
    let mut item = Item::new(
        ItemId::path(&path.to_string_lossy()),
        word,
        read::name(path),
    );
    item.path = Some(path.to_string_lossy().into_owned());
    item
}

fn values(pairs: &[(&str, &str)]) -> Values {
    let pairs = pairs.iter();
    pairs
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn answers<T: Send + 'static>(ask: impl FnOnce(Sink<T>)) -> (Vec<T>, Option<Problem>) {
    let seen = Arc::new(Mutex::new((Vec::new(), None)));
    let put = Arc::clone(&seen);
    ask(Sink::new(Cancel::default(), move |event| {
        let mut seen = put.lock().expect("no panic");
        match event {
            Event::Item(item) => seen.0.push(item),
            Event::Done(result) => seen.1 = Some(result.err()),
        }
    }));
    let mut seen = seen.lock().expect("no panic");
    let end = seen.1.take().expect("it ends");
    (std::mem::take(&mut seen.0), end)
}

fn ids(actions: &[Action]) -> Vec<&str> {
    actions.iter().map(|action| action.id.as_str()).collect()
}

#[test]
fn each_item_offers_what_fits() {
    let desk = Desk::new();
    let git = Git::default();
    let mut clone = item(&desk.clone_of("acorn/tidepool"), kind::REPO);
    clone.facts.insert("branch".to_string(), "main".to_string());
    let bare = item(&desk.container_of("acorn/lantern"), kind::REPO);
    let tree = item(&desk.path("code/acorn/lantern/main"), kind::WORKTREE);
    assert_eq!(ids(&git.actions(&clone)), ["worktree", "fetch", "switch"]);
    assert_eq!(ids(&git.actions(&bare)), ["worktree", "fetch"]);
    assert_eq!(
        ids(&git.actions(&tree)),
        ["worktree", "fetch", "switch", "remove"]
    );
    let folder = item(&desk.path("code"), kind::FOLDER);
    assert!(git.actions(&folder).is_empty() && git.tabs(&folder).is_empty());

    let mut away = Item::new(ItemId::new("github:acorn/kettle"), kind::REPO, "kettle");
    away.same_as.push("git:github.com/acorn/kettle".to_string());
    let actions = git.actions(&away);
    assert_eq!(ids(&actions), ["clone"]);
    assert_eq!(actions[0].values["url"], "https://github.com/acorn/kettle");
    let form = &git.creators(Some(&away))[1].fields;
    assert_eq!(form.len(), 3);
    assert_eq!(actions[0].fields[1..], form[1..], "the same form");
    assert_eq!(
        actions[0].fields[0].value,
        "https://github.com/acorn/kettle"
    );
    assert!(git.tabs(&away).is_empty());

    assert_eq!(ids(&git.creators(None)), ["new", "clone"]);
    let creators = git.creators(Some(&bare));
    assert_eq!(ids(&creators), ["worktree", "new", "clone"]);
    assert_eq!(creators[0].fields[1].value, "origin/main");
}

#[test]
fn the_form_shows_the_path_that_it_makes() {
    let desk = Desk::new();
    let git = Git::default();
    let clone = item(&desk.clone_of("acorn/tidepool"), kind::REPO);
    let code = desk.path("code/acorn");
    let look =
        |action: &str, pairs: &[(&str, &str)]| git.outlook(Some(&clone), action, &values(pairs));
    let shown = |path: &str| paths::show(&code.join(path));
    let ask = [("branch", "fix the tide")];
    let outlook = look("worktree", &ask);
    assert_eq!(outlook.result, shown("tidepool.fix-the-tide"));
    let (steps, problem) = answers(|sink| git.run(Some(&clone), "worktree", &values(&ask), sink));
    assert_eq!(problem, None);
    let Some(Step::Finished(outcome)) = steps.last() else {
        panic!("it ends with an outcome");
    };
    let made = code.join("tidepool.fix-the-tide");
    assert_eq!(outcome.select, Some(ItemId::path(&made.to_string_lossy())));
    assert!(steps.len() > 1, "it says what it does");
    // Now it is open, and opening it again leads there.
    assert_eq!(
        look("worktree", &ask).result,
        shown("tidepool.fix-the-tide")
    );

    assert_eq!(look("worktree", &[("branch", "a..b")]).wrong[0].0, "branch");
    let folder = code.to_string_lossy();
    let taken = look("worktree", &[("branch", "x"), ("folder", &folder)]);
    assert_eq!(taken.wrong[0].0, "folder");
    assert_eq!(look("new", &[("name", "kettle")]).result, shown("kettle"));
    assert_eq!(look("new", &[("name", "tidepool")]).wrong[0].0, "name");
    assert_eq!(
        look("clone", &[("url", "acorn/kettle")]).result,
        shown("kettle")
    );
}

#[test]
fn suggestions_come_from_here_and_then_from_the_remote() {
    let desk = Desk::new();
    let git = Git::default();
    let clone = item(&desk.clone_of("acorn/tidepool"), kind::REPO);
    let origin = desk.origin("acorn/tidepool");
    desk.git_in(&origin, &["branch", "reef-new", "main"]);
    let ask = |field: &str, text: &str| {
        let values = values(&[(field, text)]);
        let (lists, problem) =
            answers(|sink| git.suggest(Some(&clone), "worktree", field, &values, sink));
        assert_eq!(problem, None);
        let values = |list: Vec<Suggestion>| list.into_iter().map(|one| one.value).collect();
        lists.into_iter().map(values).collect::<Vec<Vec<_>>>()
    };
    assert_eq!(
        ask("branch", "reef"),
        [
            vec!["origin/feat/reef"],
            vec!["origin/feat/reef", "origin/reef-new"]
        ]
    );
    assert_eq!(ask("base", "main"), [["main"]]);
    let start = desk.path("code/ac");
    let folders = ask("folder", start.to_str().expect("text"));
    assert_eq!(folders, [[paths::show(&desk.path("code/acorn"))]]);
}

#[test]
fn a_problem_names_what_is_wrong() {
    let desk = Desk::new();
    let git = Git::default();
    assert!(git.configure(&json!({ "worktree": "x" })).is_err());
    git.configure(&json!({ "run": ["wt-new", "{branch}"] }))
        .expect("valid");
    assert_eq!(git.settings().run.len(), 2);

    let gone = item(&desk.path("gone"), kind::REPO);
    let (_, problem) = answers(|sink: Sink<Doc>| git.preview(&gone, "git", sink));
    assert!(problem.expect("it is gone").to_string().contains("is gone"));
    let (_, problem) = answers(|sink| git.run(None, "fetch", &Values::new(), sink));
    assert!(problem.is_some());
}

#[test]
fn a_preview_works_for_every_kind() {
    let desk = Desk::new();
    let git = Git::default();
    let clone = desk.clone_of("acorn/tidepool");
    let bare = desk.container_of("acorn/lantern");
    let mut branch = Item::new(ItemId::new("branch:x"), kind::BRANCH, "feat/reef");
    branch.facts = values(&[("repo", bare.to_str().expect("text")), ("remote", "origin")]);
    for item in [
        item(&clone, kind::REPO),
        item(&bare, kind::REPO),
        item(&bare.join("main"), kind::WORKTREE),
        branch,
    ] {
        assert_eq!(git.tabs(&item).len(), 1);
        let (docs, problem) = answers(|sink| git.preview(&item, "git", sink));
        assert_eq!((docs.len(), problem), (2, None), "{}", item.id);
    }
}

/// An agent can remove a worktree while its row is still in the list.
#[test]
fn a_worktree_that_is_gone_stands_for_no_other() {
    let desk = Desk::new();
    let git = Git::default();
    let bare = desk.container_of("acorn/lantern");
    let clone = desk.clone_of("acorn/tidepool");
    for (repo, main, tree) in [
        (&bare, bare.join("main"), bare.join("fix")),
        (&clone, clone.clone(), clone.join(".claude/worktrees/agent")),
    ] {
        let path = tree.to_str().expect("text");
        desk.git_in(repo, &["worktree", "add", "-q", "-b", "fix", path]);
        let gone = item(&tree, kind::WORKTREE);
        desk.git_in(repo, &["worktree", "remove", path]);
        let ask = values(&[("branch", "feat/reef")]);
        let (_, problem) = answers(|sink| git.run(Some(&gone), "switch", &ask, sink));
        let problem = problem.expect("it is gone").to_string();
        assert!(problem.contains("is gone"), "{problem}");
        assert_eq!(desk.git_in(&main, &["branch", "--show-current"]), "main");
        let (docs, problem) = answers(|sink| git.preview(&gone, "git", sink));
        assert!(docs.is_empty() && problem.is_some(), "no state of another");
        // The repo itself still has its best checkout.
        let (_, problem) = answers(|sink| git.preview(&item(repo, kind::REPO), "git", sink));
        assert_eq!(problem, None);
    }
}

fn fetch(path: &Path) -> Result<String, Problem> {
    let git = Git::default();
    let item = item(path, kind::REPO);
    let (steps, problem) = answers(|sink| git.run(Some(&item), "fetch", &Values::new(), sink));
    match (steps.into_iter().last(), problem) {
        (_, Some(problem)) => Err(problem),
        (Some(Step::Finished(outcome)), None) => Ok(outcome.say),
        _ => panic!("it ends"),
    }
}

#[test]
fn a_fetch_never_writes_over_commits_that_are_only_here() {
    let desk = Desk::new();
    let origin = desk.origin("acorn/lantern");
    let mirror = desk.path("mirror.git");
    let from = origin.to_str().expect("text");
    desk.git(".", &["clone", "-q", "--mirror", from, "mirror.git"]);
    let tree = desk.path("tree");
    let path = tree.to_str().expect("text");
    desk.git_in(&mirror, &["worktree", "add", "-q", path, "feat/reef"]);
    desk.commit(&tree, "mine");
    let mine = desk.git_in(&tree, &["rev-parse", "HEAD"]);
    desk.git_in(&tree, &["checkout", "-q", "--detach"]);
    let tip = |name: &str| desk.git_in(&mirror, &["rev-parse", name]);
    let problem = fetch(&mirror).expect_err("it would go").to_string();
    assert!(
        problem.contains("feat/reef") && !problem.contains("main"),
        "{problem}"
    );
    assert_eq!(tip("feat/reef"), mine);
    // The same for a new worktree that asks for the branch there.
    let mut ask = values(&[("branch", "new"), ("base", "origin/feat/reef")]);
    ask.insert("folder".to_string(), desk.path("new").display().to_string());
    let git = Git::default();
    let repo = item(&mirror, kind::REPO);
    let (_, problem) = answers(|sink| git.run(Some(&repo), "worktree", &ask, sink));
    assert_eq!(problem, None);
    assert_eq!(tip("feat/reef"), mine);

    // The remote has it now, under another name.
    desk.git_in(&tree, &["push", "-q", from, "HEAD:refs/heads/other"]);
    fetch(&mirror).expect("nothing is lost");
    assert_ne!(tip("feat/reef"), mine);
    assert_eq!(tip("other"), mine);

    // With `prune`, a branch that is only here would go too.
    desk.git_in(&tree, &["checkout", "-q", "-b", "here"]);
    desk.commit(&tree, "more");
    desk.git_in(&tree, &["checkout", "-q", "--detach", "main"]);
    fetch(&mirror).expect("it stays");
    desk.git_in(&mirror, &["config", "fetch.prune", "true"]);
    let problem = fetch(&mirror).expect_err("it would go").to_string();
    assert!(problem.contains("here"), "{problem}");
    tip("here");
}

#[test]
fn a_fetch_without_a_remote_says_so() {
    let desk = Desk::new();
    desk.git(".", &["init", "-q", "alone"]);
    let problem = fetch(&desk.path("alone")).expect_err("nobody to ask");
    assert!(problem.to_string().contains("has no remote"), "{problem}");
    assert!(fetch(&desk.clone_of("acorn/tidepool")).is_ok());
}
