use super::{fixture::*, read::Layout, want::Want, *};
use navgator_core::{
    item::ItemId,
    memory::{hear, Heard},
    plugin::{values, Cancel},
};
use serde_json::json;
use std::fs;

fn run(item: Option<&Item>, action: &str, values: &Values) -> Heard<Step> {
    hear(&Cancel::default(), |sink| Git::default().run(item, action, values, sink))
}

fn ids(actions: &[Action]) -> String {
    actions.iter().map(|action| &*action.id).collect::<Vec<_>>().join(" ")
}

/// The git preview: each state of it as JSON, or why there is none.
fn preview(item: &Item) -> Result<Vec<String>, String> {
    let heard = hear(&Cancel::default(), |sink| Git::default().preview(item, "git", sink));
    heard.end().clone().map_err(|problem| problem.to_string())?;
    Ok(heard.items.iter().map(|doc| serde_json::to_string(doc).expect("JSON")).collect())
}

// spec: docs/specs/strangers.md#5
// spec: docs/specs/checkouts.md#11
#[test]
fn each_kind_of_repo_has_its_facts_actions_and_preview() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let bare = desk.container_of("acorn/lantern");
    desk.sh(".", "git init -qb deep --bare naked.git; git init -qb start empty
        git init -qb start --ref-format=reftable table; mkdir -p hollow/.git lost
        echo 'gitdir: /no/such/place' >lost/.git
        cd code/acorn/tidepool; git worktree add -qb fix ../fix; git checkout -qb mine-too; save theirs; git checkout -q main; git config status.showUntrackedFiles no
        git -c protocol.file.allow=always submodule --quiet add $OLDPWD/origin/acorn/lantern lib
        git reset -q; rm .gitmodules; save mine; printf 'a\\nb\\n' >file.txt; echo >'ein neuer.txt'
        rm README.md; git config core.ignorecase true
        cd ../fix; save ours; git merge mine-too || true");
    let mut branch = Item::new(ItemId::new("branch:x"), kind::BRANCH, "feat/reef");
    branch.facts = values([("repo", &*bare.to_string_lossy()), ("remote", "origin")]);
    let mut own = item(&clone, kind::REPO);
    own.facts = values([("branch", "main")]);
    let usual = "worktree fetch";
    for (item, actions, first, then) in [
        (
            &own,
            "worktree fetch switch",
            "Worktrees",
            &[
                "1 ahead of origin/main",
                "2 changed, 2 new",
                "ein neuer.txt",
                "+2",
                "not pushed",
                "https://github.com/acorn/tidepool/commit/",
                "Branches without a worktree",
                "origin/feat/reef",
                "/fix\"",
            ][..],
        ),
        (&item(&bare, kind::REPO), usual, "\"main\"", &["same as origin/main", "no changes"]),
        (
            &item(&bare.join("main"), kind::WORKTREE),
            "worktree fetch switch remove",
            "main",
            &["start"],
        ),
        (
            &item(&desk.path("code/acorn/fix"), kind::WORKTREE),
            "worktree fetch switch remove",
            "in the middle of a merge",
            &["1 in conflict", "follows no remote branch"],
        ),
        (&branch, "open", "on origin", &["1 ahead of origin/main", "\"reef\""]),
        (&item(&desk.path("naked.git"), kind::REPO), usual, "no worktree yet", &["No commits yet"]),
        (&item(&desk.path("empty"), kind::REPO), usual, "start", &["No commits yet"]),
    ] {
        assert_eq!(ids(&Git::default().actions(item)), actions, "{}", item.id);
        assert_eq!(Git::default().tabs(item).len(), 1);
        let docs = preview(item).expect("a preview");
        assert!(docs.len() == 2 && docs[0].contains(first), "{first}: {docs:?}");
        for part in then {
            assert!(docs[1].contains(part), "{part}: {}", docs[1]);
        }
    }
    let folder = item(&desk.path("code"), kind::FOLDER);
    assert!(Git::default().actions(&folder).is_empty() && Git::default().tabs(&folder).is_empty());

    for (path, layout, name, main, sure) in [
        (clone.clone(), Layout::Clone, "tidepool", "main", true),
        (clone.join("lib"), Layout::Clone, "lib", "main", true),
        (bare, Layout::Container, "lantern", "main", true),
        (desk.path("naked.git"), Layout::Bare, "naked", "deep", true),
        (desk.path("table"), Layout::Clone, "table", "start", false),
    ] {
        if name == "table" {
            desk.sh(&path, "save one");
        }
        let repo = repo(&path);
        assert_eq!((repo.layout, &repo.root, &*repo.name()), (layout, &path, name));
        assert_eq!(Repo::of(&repo.common).expect("readable").root, path);
        assert_eq!(repo.default_branch().as_deref(), Some(main), "{name}");
        // In a clone without a word from its remote, HEAD is only what someone works on.
        assert_eq!((repo.is_default(main), repo.is_default("other")), (sure, false), "{name}");
        let loose = repo.refs("refs/");
        desk.sh(&repo.common, "git --git-dir . pack-refs --all");
        assert_eq!(repo.refs("refs/"), loose, "{name}");
        let has = name != "naked";
        assert_eq!(repo.has_branch(main), has, "{name}");
        assert_eq!(repo.has_ref("refs/remotes/origin/feat/reef"), has && name != "table", "{name}");
        assert!(!repo.has_ref("refs/remotes/origin/feat"));
    }

    // An unpacked archive can have a pipe in the place of a file.
    for name in ["HEAD", "packed-refs", "refs/remotes/origin/HEAD", "BISECT_START"] {
        let file = clone.join(".git").join(name);
        let _ = fs::remove_file(&file);
        pipe(&file);
    }
    fs::create_dir(desk.path("reef")).expect("a folder");
    pipe(&desk.path("reef/.git"));
    desk.sh("empty/.git", "rm config; mkfifo config");
    let (send, answer) = std::sync::mpsc::channel();
    let names = ["lost", "hollow", ".", "reef", "empty"].map(|name| desk.path(name));
    std::thread::spawn(move || {
        let is_repo = |path: &PathBuf| {
            read::look(path).map(|found| !matches!(found, read::Found::Nothing)).ok()
        };
        let clone = repo(&clone);
        send.send((
            names.each_ref().map(is_repo),
            clone.branches().len(),
            clone.checkouts().is_ok(),
        ))
    });
    let answer = answer.recv_timeout(std::time::Duration::from_secs(20)).expect("it does not wait");
    assert_eq!(answer.0, [Some(false), Some(false), Some(false), Some(false), None]);
    assert!(answer.2);
}

// spec: docs/specs/checkouts.md#11
/// An agent can move or remove a worktree while its row is still in the list.
#[test]
fn worktrees_are_found_wherever_they_are_and_one_that_is_gone_stands_for_no_other() {
    let desk = Desk::new();
    let bare = desk.container_of("acorn/lantern");
    let clone = desk.clone_of("acorn/tidepool");
    for (repo, git, tree) in [
        (&bare, "git -C .bare", bare.join("fix")),
        (&clone, "git", clone.join(".claude/worktrees/agent")),
    ] {
        let (old, far) = (tree.display(), desk.path("some where/else"));
        desk.sh(
            repo,
            &format!(
                "{git} worktree add -qb fix {old}; mkdir '{0}'; mv {old} '{0}/else'
            cd '{0}/else'; git worktree repair 2>&1; git worktree lock --reason mine .",
                far.parent().expect("a folder").display()
            ),
        );
        let found = fixture::repo(repo).linked().expect("readable");
        let last = found.0.iter().find(|one| one.path == far).expect("it is found");
        assert_eq!((last.branch(), found.1.len()), (Some("fix"), 0));
        assert_eq!(last.locked.as_deref().map(str::trim), Some("mine"));
        assert!(last.changed().is_some());
        assert!(
            matches!(read::look(&far), Ok(read::Found::Worktree(owner)) if owner.root == *repo)
        );
        desk.sh(repo, "rm -r '../../../some where' 2>/dev/null || rm -r ../../some*");

        let gone = item(&tree, kind::WORKTREE);
        let heard = run(Some(&gone), "switch", &values([("branch", "feat/reef")]));
        let problem = heard.end().clone().expect_err("it is gone").to_string();
        assert!(problem.contains("is gone"), "{problem}");
        assert!(preview(&gone).is_err(), "no state of another");
        // The repo itself still has its best checkout.
        assert!(preview(&item(repo, kind::REPO)).expect("a preview")[0].contains("\"main\""));
    }
}

// spec: docs/specs/forms.md#1,2,5
// spec: docs/specs/checkouts.md#1,7
#[test]
fn the_forms_know_what_a_text_means_and_where_it_leads() {
    let desk = Desk::new();
    let path = desk.clone_of("acorn/tidepool");
    let bare = desk.container_of("acorn/lantern");
    desk.sh(&path, "git branch pr/9");
    desk.sh(desk.origin("acorn/tidepool"), "git branch reef-new");
    let (near, bare) = (item(&path, kind::REPO), item(&bare, kind::REPO));
    let page = "https://github.com/acorn/tidepool";
    let pages = ["tree/feat/reef", "pull/7/files"].map(|end| format!("{page}/{end}"));
    let there = |branch: &str| Want::Remote { remote: "origin".into(), branch: branch.into() };
    let pull = || Want::Pull { remote: "origin".into(), number: 7 };
    for (text, want) in [
        (" main ", Want::Local("main".into())),
        ("origin/main", Want::Local("main".into())),
        ("pr/9", Want::Local("pr/9".into())),
        ("feat/reef", there("feat/reef")),
        ("origin/feat/reef", there("feat/reef")),
        ("origin/not-fetched", there("not-fetched")),
        (&pages[0], there("feat/reef")),
        ("#7", pull()),
        ("pr/7", pull()),
        (&pages[1], pull()),
        ("fix the tide", Want::New("fix-the-tide".into())),
    ] {
        assert_eq!(Want::read(&repo(&path), text), Ok(want), "{text}");
    }

    let look = |near: &Item, action: &str, ask: &[(&str, &str)], settings: Value| {
        let git = Git::default();
        git.configure(&settings).expect("valid");
        let ask = ask.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
        let outlook = git.outlook(Some(near), action, &ask);
        outlook.wrong.first().map_or(outlook.result, |(field, why)| format!("{field}: {why}"))
    };
    let code = paths::show(&desk.path("code"));
    let own = || json!({ "worktrees": "/trees/{name}/{branch}", "repos": "/src/{owner}/{name}" });
    let owned = Item { prefix: Some("acorn/".into()), ..near.clone() };
    let group = item(&desk.path("code/acorn"), kind::GROUP);
    let flat = item(&desk.path("code/loose"), kind::FOLDER);
    for (near, action, field, text, settings, leads) in [
        (&near, "worktree", "branch", "feat/reef", json!(null), "~/acorn/tidepool.reef"),
        (&bare, "worktree", "branch", "feat/reef", json!(null), "~/acorn/lantern/reef"),
        // The short name is taken.
        (&bare, "worktree", "branch", "fix/main", json!(null), "~/acorn/lantern/fix-main"),
        (&near, "worktree", "branch", "feat/reef", own(), "/trees/tidepool/feat-reef"),
        (&near, "worktree", "branch", "main", json!(null), "~/acorn/tidepool"),
        (&near, "worktree", "branch", "a..b", json!(null), "branch: A branch name cannot have \"..\" or \"@{\""),
        (&near, "switch", "branch", "-x", json!(null), "branch: A branch name cannot start with a dash"),
        (&near, "switch", "branch", "x.lock", json!(null), "branch: A branch name cannot have an empty part, a part that starts with a dot, or \".lock\""),
        (&near, "switch", "branch", "a//b", json!(null), "branch: A branch name cannot have an empty part, a part that starts with a dot, or \".lock\""),
        (&near, "switch", "branch", "a/", json!(null), "branch: A branch name cannot end with a dot or a slash"),
        (&near, "switch", "branch", "a:b", json!(null), "branch: A branch name cannot have ':'"),
        (&near, "switch", "branch", "HEAD", json!(null), "branch: A branch name cannot be HEAD"),
        (&near, "switch", "branch", "", json!(null), "branch: Name a branch, or a pull request such as #12"),
        (&near, "switch", "branch", "https://github.com/ferry/x/pull/7", json!(null), "branch: That pull request is not of acorn/tidepool"),
        (&near, "new", "name", "tidepool", json!(null), "name: ~/acorn/tidepool is already there"),
        (&near, "new", "name", "a/b", json!(null), "name: A name has no slash and starts with no dot"),
        (&near, "new", "name", "kettle", json!(null), "~/acorn/kettle"),
        (&owned, "new", "name", "kettle", own(), "/src/acorn/kettle"),
        (&near, "clone", "url", "acorn/kettle", json!(null), "~/acorn/kettle"),
        (&owned, "clone", "url", "Acorn/kettle", json!(null), "~/acorn/kettle"),
        (&owned, "clone", "url", "ferry/kettle", json!(null), "~/ferry/kettle"),
        (&group, "clone", "url", "https://github.com/ferry/kettle/pull/7", json!(null), "~/ferry/kettle"),
        (&flat, "clone", "url", "git@github.com:ferry/kettle.git", json!(null), "~/kettle"),
        (&flat, "clone", "url", "https://gitlab.com/a/b/kettle", own(), "/src/a/b/kettle"),
        (&flat, "clone", "url", "/srv/kettle.git", json!(null), "~/kettle"),
        (&near, "clone", "url", "kettle", json!(null), "url: This is no address of a repo"),
        (&near, "clone", "url", "--upload-pack=x", json!(null), "url: An address cannot start with a dash"),
    ] {
        let leads = leads.replace('~', &code);
        assert_eq!(look(near, action, &[(field, text)], settings), leads, "{action} {text}");
    }
    let taken = [("branch", "x"), ("folder", &*near.path.clone().expect("a folder"))];
    assert!(look(&near, "worktree", &taken, json!(null)).starts_with("folder: "));
    for (settings, part) in [
        (json!({ "worktrees": "trees/{branch}" }), "worktrees"),
        (json!({ "worktrees": "~/trees" }), "{branch}"),
        (json!({ "repos": "~/code" }), "{name}"),
        (json!({ "wt": 1 }), "wt"),
    ] {
        let problem = Git::default().configure(&settings).expect_err("a mistake").to_string();
        assert!(problem.contains(part), "{problem}");
    }

    let suggest = |field: &str, text: &str| {
        let heard = hear(&Cancel::default(), |sink| {
            Git::default().suggest(Some(&near), "worktree", field, &values([(field, text)]), sink);
        });
        let names = |list: Vec<Suggestion>| list.into_iter().map(|one| one.value).collect();
        heard.items.into_iter().map(names).collect::<Vec<Vec<_>>>()
    };
    let reef = "origin/feat/reef";
    assert_eq!(suggest("branch", "reef"), [vec![reef], vec![reef, "origin/reef-new"]]);
    assert_eq!(suggest("base", "main"), [["main"]]);
    let start = desk.path("code/ac");
    assert_eq!(suggest("folder", &start.to_string_lossy()), [[format!("{code}/acorn")]]);

    let git = Git::default();
    let mut away = Item::new(ItemId::new("github:acorn/kettle"), kind::REPO, "kettle");
    away.same_as.push("git:github.com/acorn/kettle".into());
    let clone = &git.actions(&away)[0];
    let url = "https://github.com/acorn/kettle";
    assert_eq!((&*clone.id, &*clone.values["url"], &*clone.fields[0].value), ("clone", url, url));
    for (near, all) in
        [(None, "new clone"), (Some(&near), "worktree new clone"), (Some(&away), "new clone")]
    {
        assert_eq!(ids(&git.creators(near)), all);
    }
    for (item, action, wrong) in [
        (None, "fetch", "Select a project first"),
        (Some(item(&desk.path("gone"), kind::REPO)), "fetch", "is gone"),
        (Some(away), "fetch", "is not on this Mac"),
        (Some(near.clone()), "fly", "no action"),
    ] {
        let problem = run(item.as_ref(), action, &Values::new()).end().clone().expect_err(wrong);
        assert!(problem.to_string().contains(wrong), "{problem}");
    }
}

// spec: docs/specs/checkouts.md#8
#[test]
fn a_new_repo_is_there_as_a_whole_or_not_at_all() {
    for (layout, checkout) in [("clone", ""), ("bare", "main")] {
        let desk = Desk::new();
        let origin = desk.origin("acorn/tidepool");
        let inside = desk.path("code");
        let make = |action: &str, field: &str, text: &str| {
            let ask =
                values([(field, text), ("inside", &inside.to_string_lossy()), ("layout", layout)]);
            let heard = run(None, action, &ask);
            heard.last().map(|last| match last {
                Step::Finished(outcome) => outcome.changed[0].clone(),
                other => panic!("it ends with an outcome: {other:?}"),
            })
        };
        // What a process that ended left goes. That of one that works stays, and
        // so does what only looks alike.
        let left = |pid: &str| format!("mkdir -p code/.tidepool{UNFINISHED}{pid}-x/.git");
        let pid = std::process::id().to_string();
        desk.sh(
            ".",
            &format!("true & P=$!; wait; {}; {}; mkdir code/.tidepool-1-x", left("$P"), left(&pid)),
        );
        make("clone", "url", &desk.path("missing").to_string_lossy()).expect_err("no repo");
        let there = format!(".tidepool-1-x\n.tidepool{UNFINISHED}{pid}-x");
        assert_eq!(desk.sh("code", "ls -A | sort"), there);

        let url = origin.to_string_lossy();
        let path = PathBuf::from(make("clone", "url", &url).expect("a clone"));
        let files = path.join(checkout);
        assert_eq!(desk.sh(&files, "git status -sb; cat file.txt"), "## main...origin/main\nstart");
        assert_eq!(repo(&path).refs("refs/heads/"), ["refs/heads/main"]);
        assert!(repo(&path).has_ref("refs/remotes/origin/feat/reef"));
        // Another program can take the name while it loads.
        desk.sh(".", "mv code/tidepool code/first");
        let ask =
            values([("url", &*url), ("inside", &inside.to_string_lossy()), ("layout", layout)]);
        let meanwhile = |_: &str| drop(desk.sh("code", "mkdir -p tidepool"));
        let (usual, cancel) = (Settings::default(), Cancel::default());
        let taken = new::clone(&usual, None, &ask, &cancel, &meanwhile).expect_err("it is taken");
        assert!(taken.to_string().contains("is already there"), "{taken}");
        let all = format!("{there}\nfirst\ntidepool");
        assert_eq!(desk.sh("code", "ls -A | sort; rmdir tidepool; mv first tidepool"), all);
        let again = make("clone", "url", &url).expect_err("it is there").to_string();
        assert!(again.contains("already") && files.join("README.md").is_file(), "{again}");

        let new = PathBuf::from(make("new", "name", "kettle").expect("a repo")).join(checkout);
        assert_eq!(desk.sh(&new, "save first; git branch --show-current"), "main");
        if layout == "bare" {
            // The HEAD of a remote can name a branch that is not there.
            let odd = "cd origin/acorn; cp -r tidepool odd; cp -r tidepool sea; cd odd
                git branch -m main tide; git symbolic-ref HEAD refs/heads/nowhere; cd ../sea
                git symbolic-ref HEAD refs/heads/nowhere; git init -qb tide ../none";
            desk.sh(".", odd);
            for (name, folder) in [("odd", "feat-reef"), ("sea", "main"), ("none", "tide")] {
                let url = origin.with_file_name(name);
                let made = make("clone", "url", &url.to_string_lossy()).expect("a clone");
                assert!(Path::new(&made).join(folder).join(".git").exists(), "{name}");
            }
        }
    }
}
