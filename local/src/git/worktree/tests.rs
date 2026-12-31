use super::*;
use crate::git::{
    fixture::{add, open, remove, repo, Desk, Project},
    kept::KEPT,
};
use navgator_core::plugin::values;
use std::os::unix::fs::{symlink, PermissionsExt};

const REEF: &str = "refs/heads/feat/reef";
const PULL: &str = "refs/pull/7/head";

// spec: docs/specs/checkouts.md#1
#[test]
fn a_clone_and_a_bare_repo_can_do_the_same() {
    let desk = Desk::new();
    for name in ["acorn/tidepool", "acorn/lantern"] {
        let bare = name.ends_with("lantern");
        let path = if bare { desk.container_of(name) } else { desk.clone_of(name) };
        let tree = |branch: &str| open(&path, branch).1;
        let text = |tree: &Path| desk.read(tree.join("file.txt"));
        let follows = |branch: &str| {
            let repo = repo(&path);
            repo.upstream(branch).map(|(remote, there)| format!("{remote} {there}"))
        };
        // The remote moved on since the last fetch.
        let origin = desk.origin(name);
        desk.push(&origin, "refs/heads/main", "main", "newer");

        let new = tree("fix the tide");
        let usual = if bare { "lantern/fix-the-tide" } else { "tidepool.fix-the-tide" };
        assert!(new.ends_with(usual));
        assert_eq!(text(&new), "newer");
        assert_eq!(follows("fix-the-tide"), None, "a push makes its own");

        let reef = tree("origin/feat/reef");
        assert_eq!(text(&reef), "reef");
        assert_eq!(follows("feat/reef").as_deref(), Some("origin feat/reef"));
        assert_eq!(tree("feat/reef"), reef, "one is enough");

        // Someone pushed this one, and nobody fetched it here.
        desk.git(&origin, "branch fresh feat/reef");
        let fresh = tree("fresh");
        assert_eq!(text(&fresh), "reef");
        assert_eq!(follows("fresh").as_deref(), Some("origin fresh"));

        let pull = tree("#7");
        assert_eq!(text(&pull), "proposal");
        desk.git(&pull, "pull -q");

        desk.git(&path, "branch old origin/main");
        for one in [new, reef, fresh, pull, tree("old")] {
            remove(&one, &Values::new()).expect("nothing is lost");
            assert!(!one.exists());
        }
        assert!(repo(&path).has_branch("feat/reef"), "the branch stays");
    }
}

// spec: docs/specs/checkouts.md#9
#[test]
fn it_works_without_a_network_and_says_what_it_cannot_do() {
    let at = Project::new();
    let wrong = |path: &Path, branch: &str| {
        let problem = add(path, &Settings::default(), &values([("branch", branch)]));
        problem.expect_err(branch).to_string()
    };
    at.desk.remove(&at.origin);
    assert!(at.tree("fix").join("README.md").is_file(), "from the last known state");
    assert!(at.tree("feat/reef").is_dir(), "it was fetched before");
    assert!(wrong(&at.path, "#7").starts_with("Cannot get pull request 7: "));
    at.desk.git(".", "init -q empty");
    assert!(wrong(&at.desk.path("empty"), "x").contains("no commit yet"));
}

// spec: docs/specs/checkouts.md#6
#[test]
fn a_failure_leaves_no_trace() {
    let at = Project::new();
    let settings = Settings { run: vec!["false".to_string()], ..Settings::default() };
    add(&at.path, &settings, &values([("branch", "feat/reef")])).expect_err("it fails");
    assert!(!at.repo().has_branch("feat/reef"), "no half a job");

    // Someone else makes the same branch in this moment, and it stays.
    let meanwhile = |text: &str| {
        if text.starts_with("Making") {
            at.git("branch --no-track tide origin/main");
        }
    };
    let ask = values([("branch", "tide")]);
    at.work(&Cancel::default(), &meanwhile, |work| work.add(&Settings::default(), &ask))
        .expect_err("it is theirs");
    assert!(at.repo().has_branch("tide"));
}

#[test]
fn a_program_can_make_the_worktrees() {
    let desk = Desk::new();
    let bare = desk.container_of("acorn/lantern");
    let tool = "git worktree add -q ../odd-$1 $(git show-ref -q --verify refs/heads/$1 && \
                echo $1 || echo -b $1 $2)";
    let run = ["sh", "-c", tool, "tool", "{branch}", "{base}"].map(str::to_string).to_vec();
    let settings = Settings { run, ..Settings::default() };
    for (branch, folder, text) in [("fix", "odd-fix", "start"), ("#7", "odd-pr-7", "proposal")] {
        add(&bare, &settings, &values([("branch", branch)])).expect("a worktree");
        assert_eq!(desk.read(bare.join(folder).join("file.txt")), text, "it chose the place");
    }
}

// spec: docs/specs/checkouts.md#5
#[test]
fn a_switch_never_overwrites_a_change() {
    let at = Project::new();
    let file = at.path.join("file.txt");
    let stays = |says: &str| {
        at.desk.write(&file, "mine");
        let problem = at.switch("feat/reef").expect_err(says).to_string();
        assert!(problem.contains(says), "{problem}");
        assert_eq!(at.desk.read(&file), "mine");
    };
    stays("file.txt");
    // Git was told not to look.
    for mark in ["skip-worktree", "assume-unchanged"] {
        at.git(&format!("update-index --{mark} file.txt"));
        stays("only here: file.txt");
        at.git(&format!("update-index --no-{mark} file.txt"));
    }
    at.git("checkout -q file.txt");
    assert_eq!(at.switch("feat/reef").expect("switched"), "tidepool is on feat/reef");
    assert_eq!(at.desk.read(&file), "reef");
}

// spec: docs/specs/checkouts.md#2
#[test]
fn nothing_goes_that_is_only_here() {
    let at = Project::new();
    let tree = at.tree("feat/reef");
    let stays = |path: &Path, part: &str| {
        let problem = remove(path, &Values::new()).expect_err(part);
        assert!(problem.to_string().contains(part), "{part}: {problem}");
        assert!(path.exists());
        problem
    };
    stays(&at.path, "the repo itself");
    stays(&at.desk.path("code"), "not a git worktree");

    let edit = || at.desk.write(tree.join("file.txt"), "my settings");
    let git = |line: &str| at.desk.git(&tree, line);
    at.desk.write(tree.join("new.txt"), "");
    stays(&tree, "new.txt");
    at.desk.remove(tree.join("new.txt"));
    edit();
    stays(&tree, "file.txt");
    // Also when git was told not to look at it. The mark stays, too.
    for (hide, mark) in [("skip-worktree", "S "), ("assume-unchanged", "h ")] {
        git("checkout -q file.txt");
        git(&format!("update-index --{hide} file.txt"));
        edit();
        stays(&tree, "file.txt");
        assert_eq!(at.desk.read(tree.join("file.txt")), "my settings");
        assert!(git("ls-files -v file.txt").starts_with(mark));
        git(&format!("update-index --no-{hide} file.txt"));
    }
    git("checkout -q file.txt");

    let lock = format!("worktree lock --reason mine {}", tree.display());
    at.git(&lock);
    stays(&tree, "Someone locked it: mine");
    at.git(&format!("worktree unlock {}", tree.display()));
    at.desk.commit(&tree, "mine");
    stays(&tree, "1 commit that no remote has");
    git("reset -q --hard HEAD~1");
    git("checkout -q --detach");
    stays(&tree, "no branch");
    git("checkout -q feat/reef");

    // Marked and the same is fine, and so is a file that is not on the disk.
    git("update-index --skip-worktree file.txt README.md");
    at.desk.remove(tree.join("README.md"));
    // A link can go. An ignored file goes only when the user says so.
    let shared = at.desk.write("shared", "");
    symlink(&shared, tree.join("link")).expect("a link");
    at.desk.write(tree.join(".env"), "");
    let ask = stays(&tree, ".env").fixes.remove(0);
    assert!(ask.confirm.is_some_and(|text| text.contains(".env")));
    at.desk.write(tree.join("target/a"), "");
    let late = remove(&tree, &ask.values).expect_err("target came later");
    remove(&tree, &late.fixes[0].values).expect("agreed");
    assert!(!tree.exists() && shared.exists());
}

// spec: docs/specs/checkouts.md#2
#[test]
fn a_yes_counts_for_one_worktree_and_these_files() {
    let at = Project::new();
    let (one, other) = (at.tree("feat/reef"), at.tree("other"));
    for tree in [&one, &other] {
        at.desk.write(tree.join(".env"), "secret");
    }
    let ask = |tree: &Path, yes: &Values| {
        remove(tree, yes).expect_err("it asks").fixes.pop().map(|fix| fix.values)
    };
    let mut yes = ask(&one, &Values::new()).expect("a fix");
    assert_eq!(ask(&other, &yes), None, "not this one");
    yes.remove(WORKTREE);
    assert_eq!(ask(&other, &yes), None, "a yes for nothing in particular");
    assert!(other.join(".env").exists());

    // A yes for a name with a line break is none for the parts of it.
    let exclude = at.desk.write("exclude", "target*");
    at.git(&format!("config core.excludesFile {}", exclude.display()));
    let (whole, part) = (one.join("target\ny"), one.join("target"));
    at.desk.write(&whole, "");
    let yes_whole = ask(&one, &Values::new()).expect("a fix");
    at.desk.rename(&whole, &part);
    let yes_part = ask(&one, &yes_whole).expect("another file");
    at.desk.rename(&part, &whole);
    ask(&one, &yes_part).expect("another file");
    remove(&one, &yes_whole).expect("this one");
    assert!(!one.exists());
}

// spec: docs/specs/checkouts.md#2
#[test]
fn a_worktree_with_another_one_inside_stays() {
    let at = Project::new();
    let tree = at.tree("feat/reef");
    let yes = values([(WORKTREE, &*tree.to_string_lossy()), (IGNORED, "target/")]);
    // Agents make theirs in a folder that git ignores.
    let agent = format!("worktree add -q -b agent {}/target/agent", tree.display());
    for (name, make) in [
        ("target/agent", agent.as_str()),
        ("target/deep/own", "init -q"),
        ("target/deep/bare.git", "init -q --bare"),
    ] {
        let inner = tree.join(name);
        let from = if make == agent { at.path.clone() } else { at.desk.folder(&inner) };
        at.desk.git(from, make);
        let problem = remove(&tree, &yes).expect_err(name);
        assert!(problem.to_string().contains(name), "{problem}");
        assert!(problem.fixes.is_empty(), "nobody can agree to that");
        at.desk.remove(inner);
    }
    // A link to a repo elsewhere is no reason.
    symlink(&at.path, at.desk.folder(tree.join("target")).join("link")).expect("a link");
    remove(&tree, &yes).expect("agreed");
    assert!(at.path.join("README.md").exists());
}

// spec: docs/specs/checkouts.md#7
#[test]
fn a_pull_request_opens_in_its_last_version() {
    let at = Project::new();
    let tree = at.tree("#7");
    let text = || at.desk.read(tree.join("file.txt"));
    let opens = |part: &str, content: &str| {
        let say = at.open("#7").0;
        assert!(say.contains(part), "{say}");
        assert_eq!(text(), content);
    };
    at.push(PULL, PULL, "second");
    opens("follows", "second");
    remove(&tree, &Values::new()).expect("removed");
    at.push(PULL, PULL, "third");
    opens("is in", "third");
    // It starts over with other commits.
    at.push(PULL, "main", "rebased");
    opens("follows", "rebased");

    // A change in the files stays.
    at.desk.write(tree.join("file.txt"), "edited");
    at.push(PULL, PULL, "fourth");
    opens("still the old version", "edited");
    // It starts over once more while the edit is there. Later it can follow.
    at.push(PULL, "main", "rebased again");
    opens("still the old version", "edited");
    at.desk.git(&tree, "checkout -q file.txt");
    opens("follows", "rebased again");

    // So does a commit.
    at.push(PULL, PULL, "last");
    at.desk.commit(&tree, "mine");
    opens("already open. It differs", "mine");
    // Without it, the branch follows again, also to a version that started over.
    at.push(PULL, "main", "over");
    opens("already open. It differs", "mine");
    let mine = at.desk.id(&tree, "HEAD");
    at.desk.git(&tree, "reset -q --hard HEAD~1");
    opens("follows", "over");
    at.desk.git(&tree, &format!("reset -q --hard {mine}"));
    at.git(&format!("worktree remove {}", tree.display()));
    opens("is in", "mine");
    opens("differs", "mine");
}

// spec: docs/specs/checkouts.md#5
#[test]
fn a_new_version_never_overwrites_an_ignored_file() {
    let at = Project::new();
    let tree = at.tree("#7");
    // The new version has a file where one that git ignores is here, and one
    // in a folder where an ignored file has the name of the folder.
    let files = [(".env", "theirs"), ("target/x", "theirs")];
    for name in [PULL, "refs/heads/has-env"] {
        at.desk.push_files(&at.origin, name, PULL, &files);
    }
    for name in [".env", "target"] {
        let mine = [&tree, &at.path].map(|folder| at.desk.write(folder.join(name), "mine"));
        let pull = at.open("#7").0;
        let switch = at.switch("has-env").expect_err("it would overwrite").to_string();
        for said in [pull, switch] {
            assert!(said.contains(name) && said.contains("only here"), "{said}");
        }
        for file in mine {
            assert_eq!(at.desk.read(&file), "mine");
            at.desk.remove(file);
        }
    }
    // Now nothing is in the way.
    assert!(at.open("#7").0.contains("follows"));
    at.switch("has-env").expect("switched");
    for folder in [&tree, &at.path] {
        assert_eq!(at.desk.read(folder.join(".env")), "theirs");
    }
}

// spec: docs/specs/checkouts.md#6
#[test]
fn stop_counts_until_the_last_step() {
    let at = Project::new();
    // The user presses Stop when this shows.
    let stop_at = |word: &str, what: &dyn Fn(&Work) -> Result<Outcome, Problem>| {
        let cancel = Cancel::default();
        let say = |text: &str| {
            if text.starts_with(word) {
                cancel.cancel();
            }
        };
        at.work(&cancel, &say, |work| what(work).expect_err(word));
    };
    for word in ["Fetching", "Making"] {
        let ask = values([("branch", "fix")]);
        stop_at(word, &|work| work.add(&Settings::default(), &ask));
        assert!(!at.repo().has_branch("fix"), "{word}");
    }
    stop_at("Switching", &|work| work.switch(&at.own(), "feat/reef"));
    assert_eq!(at.git("branch --show-current"), "main");
    let tree = at.tree("fix");
    for word in ["Looking", "Removing"] {
        stop_at(word, &|work| super::remove(&tree, &Values::new(), work.cancel, work.say));
        assert!(tree.exists(), "{word}");
    }
}

/// A folder of the repo that becomes a file in the other branch, and back, is
/// nothing that is only here.
#[test]
fn a_folder_can_become_a_file() {
    let at = Project::new();
    let docs = at.path.join("docs");
    at.desk.write(docs.join("one.md"), "1");
    at.git("add docs");
    at.git("commit -q -m folder");
    at.git("checkout -q -b flat");
    at.git("rm -rq docs");
    at.desk.write(&docs, "all");
    at.git("add docs");
    at.git("commit -q -m file");
    at.switch("main").expect("a file became a folder");
    assert!(docs.is_dir());
    // With something of the user in the folder, it stays.
    let mine = at.desk.write(docs.join("mine.txt"), "mine");
    let problem = at.switch("flat").expect_err("it would go").to_string();
    assert!(problem.contains("docs/mine.txt"), "{problem}");
    at.desk.remove(mine);
    at.switch("flat").expect("a folder became a file");
    assert!(docs.is_file());
}

/// Most disks of a Mac keep both names in one file.
#[test]
fn a_name_in_another_case_is_the_same_branch() {
    let at = Project::new();
    if at.git("config --default false core.ignorecase") != "true" {
        return;
    }
    let tree = at.tree("fix/tide");
    assert_eq!(at.tree("Fix/Tide"), tree);
    assert!(at.switch("FIX/tide").expect("it leads there").contains("already open"));
    assert_eq!(at.git("branch --show-current"), "main");
    // Here git makes a file in the folder `fix`, but HEAD has the new name.
    let mixed = at.tree("Fix/other");
    for name in ["Fix/other", "fix/other"] {
        assert_eq!(at.tree(name), mixed, "{name}");
    }
    // The branch of the remote keeps its name.
    let reef = at.tree("Feat/Reef");
    assert_eq!(at.desk.git(reef, "branch --show-current"), "feat/reef");
}

// spec: docs/specs/checkouts.md#3
/// Agents and rebases commit without a branch.
#[test]
fn commits_without_a_branch_stay_after_the_worktree() {
    let at = Project::new();
    let gone = |tree: &Path| remove(tree, &Values::new()).expect("nothing is lost");
    let tree = at.tree("fix");
    // A commit that was replaced on the branch is in the log of the branch.
    at.desk.commit(&tree, "replaced");
    at.desk.git(&tree, "reset -q --hard HEAD~1");
    assert!(!gone(&tree).contains("kept"));
    assert!(at.repo().refs(KEPT).is_empty());

    let tree = at.tree("fix");
    let last = ["one", "two", "three"].map(|line| {
        at.desk.git(&tree, "checkout -q --detach fix");
        at.desk.commit(&tree, line);
        at.desk.commit(&tree, &format!("{line} more"))
    });
    // A tag has the second one, and the log of another worktree the third.
    at.git(&format!("tag safe {}", last[1]));
    let other = at.tree("other");
    at.desk.git(&other, &format!("checkout -q --detach {}", last[2]));
    at.desk.git(&other, "checkout -q other");
    at.desk.git(&tree, "checkout -q fix");
    let name = format!("{KEPT}/{}", last[0]);
    assert!(gone(&tree).contains(&name));
    assert_eq!(at.repo().refs(KEPT).join(" "), name, "one leads to both");
    assert_eq!(at.desk.id(&at.path, &name), last[0]);
    // Now the third one is only there. Nothing goes while nobody can say so.
    let commondir = at.path.join(".git/worktrees/tidepool.other/commondir");
    at.desk.rename(&commondir, "commondir");
    remove(&other, &Values::new()).expect_err("git cannot read its log");
    kept::keep(&at.repo(), &[commondir.with_file_name("")]).expect_err("the same");
    at.desk.rename("commondir", &commondir);
    assert!(gone(&other).contains(&last[2]));
}

// spec: docs/specs/checkouts.md#3
/// Git leaves out what it cannot read of a log, and says nothing. What only that
/// log leads to would go without a word.
#[test]
fn a_log_that_git_cannot_read_still_counts() {
    let at = Project::new();
    let lost = |name: &str| {
        let tree = at.tree(name);
        at.desk.git(&tree, "checkout -q --detach");
        let only = at.desk.commit(&tree, name);
        at.desk.git(&tree, &format!("checkout -q {name}"));
        at.desk.remove(&tree);
        (only, at.path.join(format!(".git/worktrees/tidepool.{name}/logs/HEAD")))
    };
    // The last line broke off behind its two ids, as after a crash.
    let (only, log) = lost("broken");
    let text = at.desk.read(&log);
    let line = text.lines().find(|line| line.split(' ').nth(1) == Some(&only)).expect("its line");
    at.desk.write(&log, &line[..90]);
    let say = prune(&at.repo()).expect("forgotten").say;
    assert!(say.contains(&only), "{say}");
    assert_eq!(at.desk.id(&at.path, &format!("{KEPT}/{only}")), only);

    let (only, log) = lost("closed");
    let mode = |mode| fs::set_permissions(&log, fs::Permissions::from_mode(mode)).expect("ours");
    mode(0o000);
    let problem = prune(&at.repo()).expect_err("nobody can say what goes");
    assert!(problem.to_string().contains("logs/HEAD"), "{problem}");
    mode(0o600);
    assert!(prune(&at.repo()).expect("forgotten").say.contains(&only));
}

// spec: docs/specs/checkouts.md#3
/// Its logs are no files, and git writes none when the config says so.
#[test]
fn commits_stay_in_a_repo_with_reftable() {
    let desk = Desk::new();
    for logs in ["true", "false"] {
        desk.git(".", &format!("init -q -b main --ref-format=reftable {logs}"));
        let table = desk.path(logs);
        desk.git(&table, &format!("config core.logAllRefUpdates {logs}"));
        desk.commit(&table, "start");
        let tree = desk.path(format!("{logs}-tree"));
        desk.git(&table, &format!("worktree add -q --detach {}", tree.display()));
        let only = desk.commit(&tree, "only here");
        desk.remove(&tree);
        let say = prune(&repo(&table)).expect("pruned").say;
        assert!(say.contains(&only), "{say}");
        assert_eq!(desk.id(&table, &format!("{KEPT}/{only}")), only);
    }
}

// spec: docs/specs/checkouts.md#4
#[test]
fn only_a_worktree_that_is_lost_for_sure_is_forgotten() {
    let at = Project::new();
    let desk = &at.desk;
    desk.folder("disk");
    let names = ["disk/far", "locked", "lost", "bad"];
    let [far, locked, lost, bad] = names.map(|name| {
        let path = desk.path(name);
        at.git(&format!("worktree add -q --detach {}", path.display()));
        path
    });
    let only = desk.commit(&lost, "only here");
    at.git(&format!("worktree lock {}", locked.display()));
    desk.write(far.join("staged"), "");
    desk.git(&far, "add staged");
    // Nobody can read what this one was on.
    desk.write(at.path.join(".git/worktrees/bad/HEAD"), "");

    desk.rename("disk", "away");
    for path in [&locked, &lost, &bad] {
        desk.remove(path);
    }
    let place = |path: &Path| {
        let ask = values([("branch", "x"), ("folder", &*path.to_string_lossy())]);
        add(&at.path, &Settings::default(), &ask)
    };
    let problem = place(&locked).expect_err("the place is taken");
    assert!(problem.fixes.is_empty(), "to forget others does not help: {problem}");
    let problem = place(&lost).expect_err("git still knows it");
    let fix = &problem.fixes[0];
    assert!(fix.id == "prune" && fix.confirm.as_ref().is_some_and(|text| text.contains("1 work")));

    let say = prune(&at.repo()).expect("pruned").say;
    let kept = format!("{KEPT}/{only}");
    assert!(say.starts_with("Forgot 1 worktree. ") && say.contains(&kept), "{say}");
    assert!(at.repo().has_ref(&kept));
    let known = desk.path(at.path.join(".git/worktrees"));
    for (name, stays) in [("far", true), ("locked", true), ("bad", true), ("lost", false)] {
        assert_eq!(known.join(name).exists(), stays, "{name}");
    }
    place(&lost).expect("now it works");
    desk.rename("away", "disk");
    assert_eq!(desk.git(&far, "status --porcelain"), "A  staged");
}

/// A pull request of the same repo comes with the name of its branch.
#[test]
fn a_branch_from_last_week_follows_its_remote() {
    let at = Project::new();
    at.git("branch -q feat/reef origin/feat/reef");
    // Open it, look, and close it again.
    let opens = |part: &str, content: &str| {
        let (say, tree) = at.open("feat/reef");
        assert!(say.contains(part), "{say}");
        assert_eq!(at.desk.read(tree.join("file.txt")), content);
        at.git(&format!("worktree remove {}", tree.display()));
        say
    };
    at.push(REEF, REEF, "second");
    opens("follows origin/feat/reef", "second");
    assert!(!opens("is in", "second").contains("origin"), "nothing new");

    // The same for a switch.
    at.push(REEF, REEF, "third");
    assert!(at.switch("feat/reef").expect("switched").contains("follows"));
    assert_eq!(at.desk.read(at.path.join("file.txt")), "third");
    at.git("checkout -q main");

    // The remote starts over, so its old commits are only here now.
    at.push(REEF, "feat/reef~1", "fourth");
    opens("1 commit behind origin/feat/reef", "third");

    // Nobody answers.
    at.desk.rename(&at.origin, "offline");
    opens("does not answer", "third");
    at.desk.rename("offline", &at.origin);
    at.desk.git(&at.origin, "branch -D feat/reef");
    opens("origin has no feat/reef any more", "third");
}

/// Stops at a conflict: main has another text in the same file.
fn rebase(at: &Project, tree: &Path) {
    at.desk.commit(&at.path, "other");
    assert!(!at.desk.try_git(tree, "rebase main").status.success(), "a conflict");
}

#[test]
fn a_branch_in_a_rebase_does_not_move() {
    let at = Project::new();
    let tree = at.tree("#7");
    rebase(&at, &tree);
    let before = at.desk.id(&at.path, "pr-7");
    at.push(PULL, PULL, "newer");
    assert!(at.switch("#7").expect("it leads there").contains("already open"));
    let stays = || {
        let say = at.open("#7").0;
        assert!(say.contains("still the old version"), "{say}");
        assert_eq!(at.desk.id(&at.path, "pr-7"), before);
    };
    stays();
    // Also when no file has changes right now.
    at.desk.commit(&tree, "both");
    stays();
    at.desk.git(&tree, "rebase --continue");
    assert_eq!(at.desk.git(&tree, "branch --show-current"), "pr-7");
}

/// Its index is for the old commit, so with a moved branch the new files would
/// look like staged deletions.
#[test]
fn a_branch_of_a_worktree_that_is_away_does_not_move() {
    let at = Project::new();
    let disk = at.desk.folder("disk");
    let usual = Settings::default();
    let [reef, pull] = [("feat/reef", "reef"), ("#7", "pull")].map(|(branch, name)| {
        let folder = disk.join(name);
        let ask = values([("branch", branch), ("folder", &*folder.to_string_lossy())]);
        add(&at.path, &usual, &ask).expect("a worktree");
        folder
    });
    // This one is in the middle of a rebase, so its HEAD has no branch.
    rebase(&at, &pull);
    for name in [REEF, PULL] {
        at.push(name, name, "newer");
    }
    let tips = || at.git("rev-parse feat/reef pr-7");
    let before = tips();

    at.desk.rename("disk", "away");
    for branch in ["feat/reef", "#7"] {
        at.switch(branch).expect_err("another worktree has it");
        add(&at.path, &usual, &values([("branch", branch)])).expect_err("the same");
        assert_eq!(tips(), before, "{branch}");
    }
    at.desk.rename("away", "disk");
    assert_eq!(at.desk.git(&reef, "status --porcelain"), "");
}

#[test]
fn a_hook_that_fails_comes_after_the_work() {
    let at = Project::new();
    at.desk.git(&at.origin, "branch fresh main");
    at.desk.hook(&at.path, "#!/bin/sh\necho no links >&2; exit 1");
    let switched = at.switch("feat/reef").expect("it is there");
    assert!(switched.contains("is on feat/reef"), "{switched}");
    for (say, branch) in [(switched, "feat/reef"), (at.open("fresh").0, "fresh")] {
        assert!(say.contains("no links"), "{say}");
        assert_eq!(at.repo().upstream(branch), Some(("origin", branch)));
    }
}

#[test]
fn a_branch_can_have_the_name_of_a_pull_request() {
    let at = Project::new();
    at.git("branch pr/7 origin/feat/reef");
    at.desk.git(&at.origin, "branch pr/8 feat/reef");
    at.git("fetch -q");
    for (branch, text) in [("pr/7", "reef"), ("pr/8", "reef"), ("#7", "proposal")] {
        assert_eq!(at.desk.read(at.tree(branch).join("file.txt")), text, "{branch}");
    }
}

/// An agent can commit while navgator compares.
#[test]
fn a_commit_after_the_comparison_stays_on_its_branch() {
    let at = Project::new();
    let tree = at.tree("old");
    at.work(&Cancel::default(), &|_| {}, |work| {
        let reef = "refs/remotes/origin/feat/reef";
        let compared = work.compare("old", reef, None).expect("compared");
        assert_eq!(compared.state, Forward::Behind);
        let mine = at.desk.commit(&tree, "mine");
        let open = super::open(&at.repo(), "old").expect("readable");
        // The same when nobody has it open.
        for open in [open.as_ref(), None] {
            work.replace("old", &compared, open).expect_err("the branch is another one now");
            assert_eq!(at.desk.id(&at.path, "old"), mine);
            at.desk.git(&tree, "checkout -q --detach");
        }
    });
}
