use super::{super::fixture::Desk, *};
use std::fs;

fn repo(path: &Path) -> Repo {
    Repo::around(path).expect("readable").expect("a repo")
}

fn values(pairs: &[(&str, &str)]) -> Values {
    let pairs = pairs.iter();
    pairs
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn make(path: &Path, settings: &Settings, pairs: &[(&str, &str)]) -> Result<PathBuf, Problem> {
    let cancel = Cancel::default();
    let outcome = add(&repo(path), settings, &values(pairs), &cancel, &|_| {})?;
    let id = outcome.select.expect("it selects the worktree").to_string();
    Ok(PathBuf::from(id.trim_start_matches("path:")))
}

fn plain(path: &Path, branch: &str) -> Result<PathBuf, Problem> {
    make(path, &Settings::default(), &[("branch", branch)])
}

fn gone(path: &Path, values: &Values) -> Result<Outcome, Problem> {
    remove(path, values, &Cancel::default(), &|_| {})
}

#[test]
fn a_clone_and_a_bare_repo_can_do_the_same() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let bare = desk.container_of("acorn/lantern");
    for path in [&clone, &bare] {
        // The remote moved on since the last fetch.
        let name = format!("acorn/{}", super::super::read::name(path));
        let work = desk.path("work").join(&name);
        let origin = desk.origin(&name);
        let (from, to) = (origin.to_str().expect("text"), work.to_str().expect("text"));
        desk.git(".", &["clone", "-q", from, to]);
        desk.commit(&work, "newer");
        desk.git_in(
            &work,
            &["push", "-q", origin.to_str().expect("text"), "main"],
        );
        let newest = desk.git_in(&work, &["rev-parse", "main"]);

        let new = plain(path, "fix the tide").expect("a new branch");
        assert!(new.ends_with("tidepool.fix-the-tide") || new.ends_with("lantern/fix-the-tide"));
        assert_eq!(desk.git_in(&new, &["rev-parse", "HEAD"]), newest);
        assert_eq!(
            repo(path).upstream("fix-the-tide"),
            None,
            "a push makes its own"
        );

        let reef = plain(path, "origin/feat/reef").expect("a remote branch");
        assert_eq!(
            fs::read_to_string(reef.join("file.txt")).expect("a file"),
            "reef"
        );
        assert_eq!(
            repo(path).upstream("feat/reef"),
            Some(("origin", "feat/reef"))
        );
        assert_eq!(
            plain(path, "feat/reef").expect("open"),
            reef,
            "one is enough"
        );

        // Someone pushed this one, and nobody fetched it here.
        desk.git_in(&origin, &["branch", "fresh", "feat/reef"]);
        let fresh = plain(path, "fresh").expect("the one of the remote");
        assert_eq!(
            fs::read_to_string(fresh.join("file.txt")).expect("a file"),
            "reef"
        );
        assert_eq!(repo(path).upstream("fresh"), Some(("origin", "fresh")));

        let pull = plain(path, "#7").expect("a pull request");
        assert_eq!(
            fs::read_to_string(pull.join("file.txt")).expect("a file"),
            "proposal"
        );
        desk.git_in(&pull, &["pull", "-q"]);

        desk.git_in(path, &["branch", "old", "origin/main"]);
        let old = plain(path, "old").expect("a local branch");
        assert_eq!(repo(&old).root, repo(path).root);
        for one in [&new, &reef, &fresh, &pull, &old] {
            gone(one, &Values::new()).expect("nothing is lost");
            assert!(!one.exists());
        }
        assert!(
            repo(path).has_ref("refs/heads/feat/reef"),
            "the branch stays"
        );
    }
}

#[test]
fn it_works_without_a_network_and_says_what_it_cannot_do() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    fs::remove_dir_all(desk.origin("acorn/tidepool")).expect("offline");
    let new = plain(&clone, "fix").expect("from the last known state");
    assert!(new.join("README.md").is_file());
    let reef = plain(&clone, "feat/reef").expect("it was fetched before");
    assert!(reef.is_dir());
    let problem = plain(&clone, "#7").expect_err("nobody has it");
    assert!(problem.title.contains("pull request 7") && problem.cause.is_some());

    let empty = desk.path("empty");
    desk.git(".", &["init", "-q", "empty"]);
    let problem = plain(&empty, "x").expect_err("no commit");
    assert!(problem.to_string().contains("no commit yet"), "{problem}");
}

#[test]
fn a_failure_leaves_no_trace_and_an_occupied_folder_alone() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let taken = desk.path("taken");
    fs::create_dir_all(&taken).expect("a folder");
    fs::write(taken.join("mine"), "").expect("written");
    let folder = taken.to_str().expect("text");
    let usual = Settings::default();
    let problem = make(&clone, &usual, &[("branch", "x"), ("folder", folder)]);
    assert!(problem
        .expect_err("taken")
        .to_string()
        .contains("already there"));
    assert!(taken.join("mine").exists());

    let settings = Settings {
        run: vec!["false".to_string()],
        ..Settings::default()
    };
    make(&clone, &settings, &[("branch", "feat/reef")]).expect_err("it fails");
    assert!(
        !repo(&clone).has_ref("refs/heads/feat/reef"),
        "no half a job"
    );

    // A hook that fails comes after the worktree.
    let hook = clone.join(".git/hooks/post-checkout");
    fs::create_dir_all(hook.parent().expect("a folder")).expect("a folder");
    fs::write(&hook, "#!/bin/sh\necho no links >&2\nexit 1\n").expect("written");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(&hook, mode).expect("changed");
    let cancel = Cancel::default();
    let ask = values(&[("branch", "hooked")]);
    let outcome = add(&repo(&clone), &usual, &ask, &cancel, &|_| {}).expect("it is there");
    assert!(outcome.say.contains("no links"), "{}", outcome.say);
}

#[test]
fn a_program_can_make_the_worktrees() {
    let desk = Desk::new();
    let bare = desk.container_of("acorn/lantern");
    let tool = "git worktree add -q ../odd-$1 $(git show-ref -q --verify refs/heads/$1 && \
                echo $1 || echo -b $1 $2)";
    let settings = Settings {
        run: ["sh", "-c", tool, "tool", "{branch}", "{base}"]
            .map(str::to_string)
            .to_vec(),
        ..Settings::default()
    };
    let new = make(&bare, &settings, &[("branch", "fix")]).expect("a worktree");
    assert_eq!(new, bare.join("odd-fix"), "it chose the place");
    let pull = make(&bare, &settings, &[("branch", "#7")]).expect("a worktree");
    assert_eq!(
        fs::read_to_string(pull.join("file.txt")).expect("a file"),
        "proposal"
    );
}

#[test]
fn a_checkout_can_switch() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let own = repo(&clone).own().expect("a checkout");
    let go = |text: &str| switch(&repo(&clone), &own, text, &Cancel::default(), &|_| {});
    go("feat/reef").expect("switched");
    assert_eq!(
        desk.git_in(&clone, &["branch", "--show-current"]),
        "feat/reef"
    );
    fs::write(clone.join("file.txt"), "mine").expect("written");
    let problem = go("main").expect_err("it would lose a change");
    assert!(problem
        .cause
        .is_some_and(|cause| cause.contains("file.txt")));
    assert_eq!(
        fs::read_to_string(clone.join("file.txt")).expect("a file"),
        "mine"
    );
}

#[test]
fn nothing_goes_that_is_only_here() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let tree = plain(&clone, "feat/reef").expect("a worktree");
    let stays = |path: &Path, part: &str| {
        let problem = gone(path, &Values::new()).expect_err(part);
        assert!(problem.to_string().contains(part), "{part}: {problem}");
        assert!(path.exists());
        problem
    };
    stays(&clone, "the repo itself");
    stays(&desk.path("code"), "not a git worktree");

    fs::write(tree.join("new.txt"), "").expect("written");
    stays(&tree, "new.txt");
    fs::remove_file(tree.join("new.txt")).expect("removed");
    fs::write(tree.join("file.txt"), "edited").expect("written");
    stays(&tree, "file.txt");
    desk.git_in(&tree, &["checkout", "-q", "file.txt"]);

    let text = tree.to_str().expect("text");
    desk.git_in(&clone, &["worktree", "lock", "--reason", "in use", text]);
    stays(&tree, "in use");
    desk.git_in(&clone, &["worktree", "unlock", text]);

    desk.commit(&tree, "mine");
    stays(&tree, "1 commit that no remote has");
    desk.git_in(&tree, &["reset", "-q", "--hard", "HEAD~1"]);
    desk.git_in(&tree, &["checkout", "-q", "--detach"]);
    stays(&tree, "no branch");
    desk.git_in(&tree, &["checkout", "-q", "feat/reef"]);

    // A link can go. An ignored file goes only when the user says so.
    let shared = desk.path("shared");
    fs::write(&shared, "").expect("written");
    std::os::unix::fs::symlink(&shared, tree.join("link")).expect("a link");
    fs::write(tree.join(".env"), "").expect("written");
    let problem = stays(&tree, ".env");
    let fix = &problem.fixes[0];
    assert!(fix
        .confirm
        .as_ref()
        .is_some_and(|text| text.contains(".env")));
    fs::create_dir_all(tree.join("target")).expect("a folder");
    fs::write(tree.join("target/a"), "").expect("written");
    let agreed = fix.values.clone();
    let late = gone(&tree, &agreed).expect_err("target came later");
    let agreed = late.fixes[0].values.clone();
    gone(&tree, &agreed).expect("agreed");
    assert!(!tree.exists() && shared.exists());
}

#[test]
fn a_lost_folder_can_be_forgotten() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let tree = plain(&clone, "fix").expect("a worktree");
    fs::remove_dir_all(&tree).expect("removed");
    let problem = plain(&clone, "fix").expect_err("git still knows it");
    assert_eq!(problem.fixes[0].id, "prune", "{problem}");
    assert!(problem.fixes[0].confirm.is_some(), "it asks first");
    let outcome = prune(&repo(&clone)).expect("pruned");
    assert_eq!(outcome.say, "Forgot 1 worktree.");
    plain(&clone, "fix").expect("now it works");
}

#[test]
fn a_yes_for_one_worktree_counts_for_no_other() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let one = plain(&clone, "feat/reef").expect("a worktree");
    let other = plain(&clone, "other").expect("a worktree");
    for tree in [&one, &other] {
        fs::write(tree.join(".env"), "secret").expect("written");
    }
    let ask = gone(&one, &Values::new()).expect_err("it asks");
    let mut yes = ask.fixes[0].values.clone();
    let problem = gone(&other, &yes).expect_err("not this one");
    assert!(
        problem.to_string().contains("another worktree"),
        "{problem}"
    );
    yes.remove(WORKTREE);
    gone(&other, &yes).expect_err("a yes for nothing in particular");
    assert!(other.join(".env").exists());
    gone(&one, &ask.fixes[0].values).expect("this one");
    assert!(!one.exists());
}

#[test]
fn a_change_that_git_was_told_to_ignore_stays() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let tree = plain(&clone, "feat/reef").expect("a worktree");
    for (on, off) in [
        ("--skip-worktree", "--no-skip-worktree"),
        ("--assume-unchanged", "--no-assume-unchanged"),
    ] {
        desk.git_in(&tree, &["update-index", on, "file.txt"]);
        fs::write(tree.join("file.txt"), "my settings").expect("written");
        let problem = gone(&tree, &Values::new()).expect_err(on);
        assert!(problem.to_string().contains("file.txt"), "{on}: {problem}");
        let text = fs::read_to_string(tree.join("file.txt")).expect("a file");
        assert_eq!(text, "my settings");
        let marks = desk.git_in(&tree, &["ls-files", "-v", "file.txt"]);
        assert!(!marks.starts_with("H "), "the mark stays: {marks}");
        desk.git_in(&tree, &["update-index", off, "file.txt"]);
        desk.git_in(&tree, &["checkout", "-q", "file.txt"]);
    }
    // Marked and the same is fine, and so is a file that is not on the disk.
    desk.git_in(
        &tree,
        &["update-index", "--skip-worktree", "file.txt", "README.md"],
    );
    fs::remove_file(tree.join("README.md")).expect("removed");
    gone(&tree, &Values::new()).expect("nothing is lost");
}

#[test]
fn a_pull_request_opens_in_its_last_version() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let origin = desk.origin("acorn/tidepool");
    let work = desk.path("work");
    let (from, to) = (origin.to_str().expect("text"), work.to_str().expect("text"));
    desk.git(".", &["clone", "-q", from, to]);
    desk.git_in(&work, &["fetch", "-q", "origin", "refs/pull/7/head"]);
    desk.git_in(&work, &["checkout", "-q", "-b", "p", "FETCH_HEAD"]);
    let push = |text: &str| {
        desk.commit(&work, text);
        desk.git_in(&work, &["push", "-q", "-f", "origin", "p:refs/pull/7/head"]);
    };
    let open = || {
        let ask = values(&[("branch", "#7")]);
        let usual = Settings::default();
        add(&repo(&clone), &usual, &ask, &Cancel::default(), &|_| {}).expect("it opens")
    };
    let tree = plain(&clone, "#7").expect("a pull request");
    let text = || fs::read_to_string(tree.join("file.txt")).expect("a file");
    push("second");
    open();
    assert_eq!(text(), "second", "while it is open");
    gone(&tree, &Values::new()).expect("removed");
    push("third");
    open();
    assert_eq!(text(), "third", "a branch from before");

    // It starts over with other commits.
    desk.git_in(&work, &["reset", "-q", "--hard", "HEAD~2"]);
    push("rebased");
    open();
    assert_eq!(text(), "rebased");

    // A change in the files stays.
    push("fourth");
    fs::write(tree.join("file.txt"), "edited").expect("written");
    let say = open().say;
    assert!(say.contains("still the old version"), "{say}");
    assert_eq!(text(), "edited");
    // It starts over once more while the edit is there. Later it can follow.
    desk.git_in(&work, &["reset", "-q", "--hard", "HEAD~2"]);
    push("rebased again");
    assert!(open().say.contains("still the old version"));
    desk.git_in(&tree, &["checkout", "-q", "file.txt"]);
    open();
    assert_eq!(text(), "rebased again");

    // So does a commit.
    push("last");
    desk.commit(&tree, "mine");
    let path = tree.to_str().expect("text");
    for _ in ["open", "closed"] {
        let say = open().say;
        assert!(say.contains("differs"), "{say}");
        assert_eq!(text(), "mine");
        desk.git_in(&clone, &["worktree", "remove", path]);
    }
}

#[test]
fn a_worktree_with_another_one_inside_stays() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let tree = plain(&clone, "feat/reef").expect("a worktree");
    // Agents make theirs in a folder that git ignores.
    let inner = tree.join("target/agent");
    let path = inner.to_str().expect("text");
    desk.git_in(&clone, &["worktree", "add", "-q", "-b", "agent", path]);
    fs::write(inner.join("work.txt"), "unsaved").expect("written");
    let yes = |names: &str| {
        let tree = tree.to_str().expect("text");
        values(&[(WORKTREE, tree), (IGNORED, names)])
    };
    let problem = gone(&tree, &yes("target/")).expect_err("work is inside");
    assert!(problem.to_string().contains("target/agent"), "{problem}");
    assert!(problem.fixes.is_empty(), "nobody can agree to that");
    assert!(inner.join("work.txt").exists());
    desk.git_in(&clone, &["worktree", "remove", "--force", path]);

    // The same for a repo of its own, also a bare one.
    for (name, args) in [
        ("target/deep/own", &["init", "-q"][..]),
        ("target/deep/bare.git", &["init", "-q", "--bare"][..]),
    ] {
        let own = tree.join(name);
        fs::create_dir_all(&own).expect("a folder");
        desk.git_in(&own, args);
        let problem = gone(&tree, &yes("target/")).expect_err(name);
        assert!(problem.to_string().contains(name), "{problem}");
        fs::remove_dir_all(own).expect("removed");
    }
    // A link to a repo elsewhere is no reason.
    std::os::unix::fs::symlink(&clone, tree.join("target/link")).expect("a link");
    gone(&tree, &yes("target/")).expect("agreed");
    assert!(clone.join("README.md").exists());
}

#[test]
fn a_new_version_never_overwrites_an_ignored_file() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let origin = desk.origin("acorn/tidepool");
    let work = desk.path("work");
    let (from, to) = (origin.to_str().expect("text"), work.to_str().expect("text"));
    desk.git(".", &["clone", "-q", from, to]);
    desk.git_in(&work, &["fetch", "-q", "origin", "refs/pull/7/head"]);
    desk.git_in(&work, &["checkout", "-q", "-b", "p", "FETCH_HEAD"]);
    let tree = plain(&clone, "#7").expect("a pull request");
    // The new version has a file where one that git ignores is here, and one
    // in a folder where an ignored file has the name of the folder.
    fs::write(work.join(".env"), "theirs").expect("written");
    fs::create_dir_all(work.join("target")).expect("a folder");
    fs::write(work.join("target/x"), "theirs").expect("written");
    desk.git_in(&work, &["add", "-f", ".env", "target/x"]);
    desk.commit(&work, "adds files");
    desk.git_in(
        &work,
        &["push", "-q", "origin", "p:refs/pull/7/head", "p:has-env"],
    );
    let ask = values(&[("branch", "#7")]);
    let own = |path: &Path| {
        let checkouts = repo(path).checkouts().expect("readable");
        let mut all = checkouts.into_iter();
        all.find(|one| one.path == path).expect("a checkout")
    };
    let again = || {
        let usual = Settings::default();
        let outcome = add(&repo(&clone), &usual, &ask, &Cancel::default(), &|_| {});
        outcome.expect("it is open").say
    };
    let go = || {
        switch(
            &repo(&clone),
            &own(&clone),
            "has-env",
            &Cancel::default(),
            &|_| {},
        )
    };
    for name in [".env", "target"] {
        for folder in [&tree, &clone] {
            fs::write(folder.join(name), "mine").expect("written");
        }
        let say = again();
        assert!(say.contains(name) && say.contains("only here"), "{say}");
        let problem = go().expect_err("it would overwrite").to_string();
        assert!(problem.contains(name), "{problem}");
        for folder in [&tree, &clone] {
            let text = fs::read_to_string(folder.join(name)).expect("a file");
            assert_eq!(text, "mine");
            fs::remove_file(folder.join(name)).expect("removed");
        }
    }
    // Now nothing is in the way.
    assert!(again().contains("follows"));
    go().expect("switched");
    for folder in [&tree, &clone] {
        let text = fs::read_to_string(folder.join(".env")).expect("a file");
        assert_eq!(text, "theirs");
    }
}

#[test]
fn a_switch_never_overwrites_a_hidden_change() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let own = repo(&clone).own().expect("a checkout");
    let go = || {
        switch(
            &repo(&clone),
            &own,
            "feat/reef",
            &Cancel::default(),
            &|_| {},
        )
    };
    for mark in ["--skip-worktree", "--assume-unchanged"] {
        desk.git_in(&clone, &["update-index", mark, "file.txt"]);
        fs::write(clone.join("file.txt"), "mine").expect("written");
        let problem = go().expect_err(mark).to_string();
        assert!(problem.contains("file.txt"), "{problem}");
        let text = fs::read_to_string(clone.join("file.txt")).expect("a file");
        assert_eq!(text, "mine");
    }
}

#[test]
fn stop_counts_until_the_last_step() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    // The user presses Stop when this shows.
    let stop_at = |word: &'static str| {
        let cancel = Cancel::default();
        let stop = cancel.clone();
        let say = move |text: &str| {
            if text.starts_with(word) {
                stop.cancel();
            }
        };
        (cancel, say)
    };
    let ask = values(&[("branch", "fix")]);
    for word in ["Fetching", "Making"] {
        let (cancel, say) = stop_at(word);
        let usual = Settings::default();
        add(&repo(&clone), &usual, &ask, &cancel, &say).expect_err(word);
        assert!(!repo(&clone).has_ref("refs/heads/fix"), "{word}");
    }
    let (cancel, say) = stop_at("Switching");
    let own = repo(&clone).own().expect("a checkout");
    switch(&repo(&clone), &own, "feat/reef", &cancel, &say).expect_err("stopped");
    assert_eq!(desk.git_in(&clone, &["branch", "--show-current"]), "main");
    let tree = plain(&clone, "fix").expect("a worktree");
    for word in ["Looking", "Removing"] {
        let (cancel, say) = stop_at(word);
        remove(&tree, &Values::new(), &cancel, &say).expect_err(word);
        assert!(tree.exists(), "{word}");
    }
}

/// A folder of the repo that becomes a file in the other branch, and back, is
/// nothing that is only here.
#[test]
fn a_folder_can_become_a_file() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let docs = clone.join("docs");
    fs::create_dir_all(&docs).expect("a folder");
    fs::write(docs.join("one.md"), "1").expect("written");
    desk.git_in(&clone, &["add", "docs"]);
    desk.git_in(&clone, &["commit", "-q", "-m", "folder"]);
    desk.git_in(&clone, &["checkout", "-q", "-b", "flat"]);
    desk.git_in(&clone, &["rm", "-rq", "docs"]);
    fs::write(&docs, "all").expect("written");
    desk.git_in(&clone, &["add", "docs"]);
    desk.git_in(&clone, &["commit", "-q", "-m", "file"]);
    let go = |to: &str| {
        let own = repo(&clone).checkouts().expect("readable").remove(0);
        switch(&repo(&clone), &own, to, &Cancel::default(), &|_| {})
    };
    go("main").expect("a file became a folder");
    assert!(docs.is_dir());
    // With something of the user in the folder, it stays.
    fs::write(docs.join("mine.txt"), "mine").expect("written");
    let problem = go("flat").expect_err("it would go").to_string();
    assert!(problem.contains("docs/mine.txt"), "{problem}");
    fs::remove_file(docs.join("mine.txt")).expect("removed");
    go("flat").expect("a folder became a file");
    assert!(docs.is_file());
}

/// Most disks of a Mac keep both names in one file.
#[test]
fn a_name_in_another_case_is_the_same_branch() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let ignores = desk.git_in(&clone, &["config", "--default", "false", "core.ignorecase"]);
    if ignores != "true" {
        return;
    }
    let tree = plain(&clone, "fix/tide").expect("a worktree");
    assert_eq!(plain(&clone, "Fix/Tide").expect("open"), tree);
    let own = repo(&clone).own().expect("a checkout");
    let to = "FIX/tide";
    switch(&repo(&clone), &own, to, &Cancel::default(), &|_| {}).expect("it leads there");
    assert_eq!(desk.git_in(&clone, &["branch", "--show-current"]), "main");

    // Here git makes a file in the folder `fix`, but HEAD has the new name.
    let mixed = plain(&clone, "Fix/other").expect("a worktree");
    for name in ["Fix/other", "fix/other"] {
        assert_eq!(plain(&clone, name).expect("open"), mixed, "{name}");
    }
    // The branch of the remote keeps its name.
    let reef = plain(&clone, "Feat/Reef").expect("a worktree");
    assert_eq!(
        desk.git_in(&reef, &["branch", "--show-current"]),
        "feat/reef"
    );
}

/// Agents and rebases commit without a branch.
#[test]
fn commits_without_a_branch_stay_after_the_worktree() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let refs = |start: &str| repo(&clone).refs(start);
    let kept = super::super::kept::KEPT;
    let tree = plain(&clone, "fix").expect("a worktree");
    let base = desk.git_in(&tree, &["rev-parse", "HEAD"]);
    // A commit that was replaced on the branch is in the log of the branch.
    desk.commit(&tree, "replaced");
    desk.git_in(&tree, &["reset", "-q", "--hard", &base]);
    let say = gone(&tree, &Values::new()).expect("nothing is lost").say;
    assert!(!say.contains("kept") && refs(kept).is_empty(), "{say}");

    let tree = plain(&clone, "fix").expect("a worktree");
    let mut last = Vec::new();
    for line in ["one", "two"] {
        desk.git_in(&tree, &["checkout", "-q", "--detach", &base]);
        desk.commit(&tree, line);
        desk.commit(&tree, &format!("{line} more"));
        last.push(desk.git_in(&tree, &["rev-parse", "HEAD"]));
    }
    // A tag has the second one.
    desk.git_in(&clone, &["tag", "safe", &last[1]]);
    desk.git_in(&tree, &["checkout", "-q", "fix"]);
    let say = gone(&tree, &Values::new()).expect("nothing is lost").say;
    let name = format!("{kept}/{}", last[0]);
    assert!(say.contains(&name), "{say}");
    assert_eq!(refs(kept).join(" "), name, "one leads to both");
    assert_eq!(desk.git_in(&clone, &["rev-parse", &name]), last[0]);
    assert!(!tree.exists());
}

#[test]
fn a_worktree_on_a_disk_that_is_away_is_not_forgotten() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let (disk, away) = (desk.path("disk"), desk.path("away"));
    fs::create_dir_all(&disk).expect("a folder");
    let add = |path: &Path| {
        let path = path.to_str().expect("text");
        desk.git_in(&clone, &["worktree", "add", "-q", "--detach", path]);
    };
    let (far, locked, lost) = (disk.join("far"), desk.path("locked"), desk.path("lost"));
    for path in [&far, &locked, &lost] {
        add(path);
    }
    desk.commit(&lost, "only here");
    let only = desk.git_in(&lost, &["rev-parse", "HEAD"]);
    let path = locked.to_str().expect("text");
    desk.git_in(&clone, &["worktree", "lock", path]);
    fs::write(far.join("staged"), "").expect("written");
    desk.git_in(&far, &["add", "staged"]);

    fs::rename(&disk, &away).expect("moved");
    fs::remove_dir_all(&locked).expect("removed");
    fs::remove_dir_all(&lost).expect("removed");
    let (_, forget) = repo(&clone).linked().expect("readable");
    assert_eq!(forget.len(), 1, "only this one is offered");
    // The place is taken, and forgetting others does not help.
    let ask = [("branch", "x"), ("folder", path)];
    let problem = make(&clone, &Settings::default(), &ask).expect_err("locked");
    assert!(problem.fixes.is_empty(), "{problem}");

    let say = prune(&repo(&clone)).expect("pruned").say;
    assert!(say.starts_with("Forgot 1 worktree. "), "{say}");
    let kept = format!("{}/{only}", super::super::kept::KEPT);
    assert!(say.contains(&kept) && repo(&clone).has_ref(&kept), "{say}");
    let known = desk.git_in(&clone, &["worktree", "list"]);
    assert!(known.contains("far") && known.contains("locked"), "{known}");
    assert!(!known.contains("lost"), "{known}");
    fs::rename(&away, &disk).expect("back");
    let status = desk.git_in(&far, &["status", "--porcelain"]);
    assert_eq!(status, "A  staged");
}

/// Its logs are no files.
#[test]
fn commits_stay_in_a_repo_with_reftable() {
    let desk = Desk::new();
    let format = "--ref-format=reftable";
    desk.git(".", &["init", "-q", "-b", "main", format, "table"]);
    let table = desk.path("table");
    desk.commit(&table, "start");
    let tree = desk.path("tree");
    let path = tree.to_str().expect("text");
    desk.git_in(&table, &["worktree", "add", "-q", "--detach", path]);
    desk.commit(&tree, "only here");
    let only = desk.git_in(&tree, &["rev-parse", "HEAD"]);
    let (linked, _) = repo(&table).linked().expect("readable");
    let gitdir = linked[0].gitdir.clone();
    let say = super::super::kept::keep(&repo(&table), &[gitdir]).expect("kept");
    assert!(say.is_some_and(|say| say.contains(&only)));
}

fn say(path: &Path, branch: &str) -> String {
    let ask = values(&[("branch", branch)]);
    let usual = Settings::default();
    let outcome = add(&repo(path), &usual, &ask, &Cancel::default(), &|_| {});
    outcome.expect("a worktree").say
}

/// A pull request of the same repo comes with the name of its branch.
#[test]
fn a_branch_from_last_week_follows_its_remote() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let origin = desk.origin("acorn/tidepool");
    let work = desk.path("work");
    let (from, to) = (origin.to_str().expect("text"), work.to_str().expect("text"));
    desk.git(".", &["clone", "-q", "-b", "feat/reef", from, to]);
    desk.git_in(&clone, &["branch", "-q", "feat/reef", "origin/feat/reef"]);
    let push = |text: &str| {
        desk.commit(&work, text);
        desk.git_in(&work, &["push", "-q", "-f", "origin", "feat/reef"]);
    };
    let tree = desk.path("code/acorn/tidepool.reef");
    let text = || fs::read_to_string(tree.join("file.txt")).expect("a file");
    let close = || {
        let path = tree.to_str().expect("text");
        desk.git_in(&clone, &["worktree", "remove", path]);
    };
    push("second");
    assert!(say(&clone, "feat/reef").contains("follows origin/feat/reef"));
    assert_eq!(text(), "second");
    close();
    let nothing_new = say(&clone, "feat/reef");
    assert!(!nothing_new.contains("origin"), "{nothing_new}");
    close();

    // The same for a switch.
    push("third");
    let own = repo(&clone).own().expect("a checkout");
    let to = "feat/reef";
    let outcome = switch(&repo(&clone), &own, to, &Cancel::default(), &|_| {});
    assert!(outcome.expect("switched").say.contains("follows"));
    let here = fs::read_to_string(clone.join("file.txt")).expect("a file");
    assert_eq!(here, "third");
    desk.git_in(&clone, &["checkout", "-q", "main"]);

    // The remote starts over, so its old commits are only here now.
    desk.git_in(&work, &["reset", "-q", "--hard", "HEAD~1"]);
    push("fourth");
    let differs = say(&clone, "feat/reef");
    let far = "1 commit behind origin/feat/reef";
    assert!(differs.contains(far), "{differs}");
    assert_eq!(text(), "third");
    close();

    // Nobody answers.
    fs::rename(&origin, desk.path("offline")).expect("moved");
    let offline = say(&clone, "feat/reef");
    assert!(offline.contains("does not answer"), "{offline}");
    close();
    fs::rename(desk.path("offline"), &origin).expect("back");
    desk.git_in(&origin, &["branch", "-D", "feat/reef"]);
    let deleted = say(&clone, "feat/reef");
    assert!(
        deleted.contains("origin has no feat/reef any more"),
        "{deleted}"
    );
    assert_eq!(text(), "third");
}

#[test]
fn a_branch_in_a_rebase_does_not_move() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let origin = desk.origin("acorn/tidepool");
    let tree = plain(&clone, "#7").expect("a pull request");
    // It stops at a conflict: main has another text in the same file.
    desk.commit(&clone, "other");
    let output = std::process::Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@example.invalid"])
        .args(["rebase", "main"])
        .current_dir(&tree)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output();
    assert!(!output.expect("git runs").status.success(), "a conflict");
    let before = desk.git_in(&clone, &["rev-parse", "pr-7"]);
    desk.git_in(&origin, &["update-ref", "-d", "refs/heads/feat/reef"]);
    let work = desk.path("work");
    let (from, to) = (origin.to_str().expect("text"), work.to_str().expect("text"));
    desk.git(".", &["clone", "-q", from, to]);
    desk.git_in(&work, &["fetch", "-q", "origin", "refs/pull/7/head"]);
    desk.git_in(&work, &["checkout", "-q", "-b", "p", "FETCH_HEAD"]);
    desk.commit(&work, "newer");
    desk.git_in(&work, &["push", "-q", "origin", "p:refs/pull/7/head"]);

    let own = repo(&clone).own().expect("a checkout");
    let outcome = switch(&repo(&clone), &own, "#7", &Cancel::default(), &|_| {});
    assert!(outcome
        .expect("it leads there")
        .say
        .contains("already open"));
    let open = say(&clone, "#7");
    assert!(open.contains("still the old version"), "{open}");
    // Also when no file has changes right now.
    fs::write(tree.join("file.txt"), "both").expect("written");
    desk.git_in(&tree, &["add", "file.txt"]);
    desk.git_in(&tree, &["commit", "-q", "-m", "both"]);
    let open = say(&clone, "#7");
    assert!(open.contains("still the old version"), "{open}");
    assert_eq!(desk.git_in(&clone, &["rev-parse", "pr-7"]), before);
    desk.git_in(&tree, &["rebase", "--continue"]);
    let branch = desk.git_in(&tree, &["branch", "--show-current"]);
    assert_eq!(branch, "pr-7");
}

fn hook(clone: &Path, script: &str) {
    let hook = clone.join(".git/hooks/post-checkout");
    fs::create_dir_all(hook.parent().expect("a folder")).expect("a folder");
    fs::write(&hook, format!("#!/bin/sh\n{script}\n")).expect("written");
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    fs::set_permissions(&hook, mode).expect("changed");
}

#[test]
fn a_hook_that_fails_comes_after_the_switch() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    hook(&clone, "echo no links >&2; exit 1");
    let own = repo(&clone).own().expect("a checkout");
    let go = |to: &str| switch(&repo(&clone), &own, to, &Cancel::default(), &|_| {});
    let say = go("feat/reef").expect("it is there").say;
    assert!(
        say.contains("is on feat/reef") && say.contains("no links"),
        "{say}"
    );
    let there = Some(("origin", "feat/reef"));
    assert_eq!(repo(&clone).upstream("feat/reef"), there);

    let origin = desk.origin("acorn/tidepool");
    desk.git_in(&origin, &["branch", "fresh", "main"]);
    let ask = values(&[("branch", "fresh")]);
    let usual = Settings::default();
    let outcome = add(&repo(&clone), &usual, &ask, &Cancel::default(), &|_| {});
    assert!(outcome.expect("it is there").say.contains("no links"));
    assert_eq!(repo(&clone).upstream("fresh"), Some(("origin", "fresh")));
}

#[test]
fn a_branch_that_someone_else_made_meanwhile_stays() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let meanwhile = |text: &str| {
        if text.starts_with("Making") {
            desk.git_in(&clone, &["branch", "--no-track", "tide", "origin/main"]);
        }
    };
    let ask = values(&[("branch", "tide")]);
    let usual = Settings::default();
    let outcome = add(&repo(&clone), &usual, &ask, &Cancel::default(), &meanwhile);
    outcome.expect_err("it is theirs");
    assert!(repo(&clone).has_ref("refs/heads/tide"));
}

#[test]
fn a_branch_can_have_the_name_of_a_pull_request() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    desk.git_in(&clone, &["branch", "pr/7", "origin/feat/reef"]);
    let tree = plain(&clone, "pr/7").expect("a worktree");
    let text = |tree: &Path| fs::read_to_string(tree.join("file.txt")).expect("a file");
    assert_eq!(text(&tree), "reef");
    assert_eq!(text(&plain(&clone, "#7").expect("a worktree")), "proposal");
    let origin = desk.origin("acorn/tidepool");
    desk.git_in(&origin, &["branch", "pr/8", "feat/reef"]);
    desk.git_in(&clone, &["fetch", "-q"]);
    assert_eq!(text(&plain(&clone, "pr/8").expect("a worktree")), "reef");
}

#[test]
fn an_ignored_file_can_have_a_line_break_in_its_name() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let tree = plain(&clone, "feat/reef").expect("a worktree");
    fs::create_dir_all(tree.join("a")).expect("a folder");
    fs::write(tree.join("a/.gitignore"), "x*\n").expect("written");
    desk.git_in(&tree, &["add", "a"]);
    desk.git_in(&tree, &["commit", "-q", "-m", "ignore"]);
    desk.git_in(&tree, &["push", "-q", "origin", "HEAD"]);
    fs::write(tree.join("a/x\ny"), "").expect("written");
    let ask = gone(&tree, &Values::new()).expect_err("it asks");
    // A yes for that name is none for the parts of it.
    fs::rename(tree.join("a/x\ny"), tree.join("a/x")).expect("moved");
    let other = gone(&tree, &ask.fixes[0].values).expect_err("another file");
    fs::rename(tree.join("a/x"), tree.join("a/x\ny")).expect("moved");
    gone(&tree, &other.fixes[0].values).expect_err("not this one");
    gone(&tree, &ask.fixes[0].values).expect("agreed");
    assert!(!tree.exists());
}

/// An agent can commit while navgator compares.
#[test]
fn a_commit_after_the_comparison_stays_on_its_branch() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let tree = plain(&clone, "old").expect("a worktree");
    let head = || desk.git_in(&tree, &["rev-parse", "HEAD"]);
    let new = Pull {
        new: "refs/remotes/origin/feat/reef".to_string(),
        old: None,
    };
    let compared = compare(&repo(&clone), "old", &new).expect("compared");
    assert_eq!(compared.state, Forward::Behind);
    desk.commit(&tree, "mine");
    let mine = head();
    let open = open(&repo(&clone), "old").expect("readable");
    let go = |open: Option<&Checkout>| {
        replace(&repo(&clone), "old", &compared, open, &Cancel::default())
    };
    go(open.as_ref()).expect_err("the branch is another one now");
    assert_eq!(desk.git_in(&clone, &["rev-parse", "old"]), mine);
    // The same when nobody has it open.
    desk.git_in(&tree, &["checkout", "-q", "--detach"]);
    go(None).expect_err("the branch is another one now");
    assert_eq!(desk.git_in(&clone, &["rev-parse", "old"]), mine);
}

/// Its index is for the old commit, so with a moved branch the new files would
/// look like staged deletions.
#[test]
fn a_branch_of_a_worktree_that_is_away_does_not_move() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let origin = desk.origin("acorn/tidepool");
    let (disk, away) = (desk.path("disk"), desk.path("away"));
    fs::create_dir_all(&disk).expect("a folder");
    let usual = Settings::default();
    let put = |branch: &str, name: &str| {
        let folder = disk.join(name);
        let ask = [
            ("branch", branch),
            ("folder", folder.to_str().expect("text")),
        ];
        make(&clone, &usual, &ask).expect("a worktree")
    };
    let reef = put("feat/reef", "reef");
    let pull = put("#7", "pull");
    // This one is in the middle of a rebase, so its HEAD has no branch.
    desk.commit(&clone, "other");
    let output = std::process::Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@example.invalid"])
        .args(["rebase", "main"])
        .current_dir(&pull)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output();
    assert!(!output.expect("git runs").status.success(), "a conflict");
    // Both get a new version.
    let work = desk.path("work");
    let (from, to) = (origin.to_str().expect("text"), work.to_str().expect("text"));
    desk.git(".", &["clone", "-q", from, to]);
    for name in ["refs/heads/feat/reef", "refs/pull/7/head"] {
        desk.git_in(&work, &["fetch", "-q", "origin", name]);
        desk.git_in(&work, &["checkout", "-q", "--detach", "FETCH_HEAD"]);
        desk.commit(&work, "newer");
        desk.git_in(&work, &["push", "-q", "origin", &format!("HEAD:{name}")]);
    }
    let tips = || desk.git_in(&clone, &["rev-parse", "feat/reef", "pr-7"]);
    let before = tips();

    fs::rename(&disk, &away).expect("moved");
    let own = repo(&clone).own().expect("a checkout");
    for branch in ["feat/reef", "#7"] {
        let outcome = switch(&repo(&clone), &own, branch, &Cancel::default(), &|_| {});
        outcome.expect_err("another worktree has it");
        make(&clone, &usual, &[("branch", branch)]).expect_err("the same");
        assert_eq!(tips(), before, "{branch}");
    }
    fs::rename(&away, &disk).expect("back");
    assert_eq!(desk.git_in(&reef, &["status", "--porcelain"]), "");
}

/// Git does not write a log when the config says so.
#[test]
fn a_head_without_a_log_stays_with_reftable_too() {
    let desk = Desk::new();
    let format = "--ref-format=reftable";
    desk.git(".", &["init", "-q", "-b", "main", format, "table"]);
    let table = desk.path("table");
    desk.git_in(&table, &["config", "core.logAllRefUpdates", "false"]);
    desk.commit(&table, "start");
    let tree = desk.path("tree");
    let path = tree.to_str().expect("text");
    desk.git_in(&table, &["worktree", "add", "-q", "--detach", path]);
    desk.commit(&tree, "only here");
    let only = desk.git_in(&tree, &["rev-parse", "HEAD"]);
    fs::remove_dir_all(&tree).expect("removed");
    let say = prune(&repo(&table)).expect("pruned").say;
    assert!(say.contains(&only), "{say}");
    let kept = format!("{}/{only}", super::super::kept::KEPT);
    assert_eq!(desk.git_in(&table, &["rev-parse", &kept]), only);
}

#[test]
fn a_worktree_whose_head_nobody_can_read_is_not_forgotten() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let bad = plain(&clone, "bad").expect("a worktree");
    let fine = plain(&clone, "fine").expect("a worktree");
    let (linked, _) = repo(&clone).linked().expect("readable");
    let bad_one = linked.iter().find(|one| one.path == bad);
    let gitdir = bad_one.expect("it is there").gitdir.clone();
    fs::write(gitdir.join("HEAD"), "").expect("written");
    for tree in [&bad, &fine] {
        fs::remove_dir_all(tree).expect("removed");
    }
    let say = prune(&repo(&clone)).expect("pruned").say;
    assert_eq!(say, "Forgot 1 worktree.");
    assert!(gitdir.exists());
}
