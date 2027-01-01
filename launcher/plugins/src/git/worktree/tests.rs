use super::*;
use crate::{
    dice::Dice,
    git::{
        fixture::{add, open, remove, repo, switch, work, Desk},
        kept::KEPT,
    },
};
use navgator_core::plugin::values;
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicUsize, Ordering},
};

const REEF: &str = "refs/heads/feat/reef";
const PULL: &str = "refs/pull/7/head";

fn usual(path: &Path, ask: &[(&str, &str)]) -> Result<Outcome, Problem> {
    let ask = ask.iter().map(|(key, value)| (key.to_string(), value.to_string()));
    add(path, &Settings::default(), &ask.collect())
}

fn tree(path: &Path, branch: &str) -> PathBuf {
    open(path, branch).expect(branch).1
}

/// Each text that someone wrote, as long as anything leads to it: a file, a
/// commit here, or one on the server.
fn texts(desk: &Desk, common: &Path) -> BTreeSet<String> {
    let all = "git log --all --reflog --format=%s";
    let find = format!(
        "{{ grep -rhs '^mine' --exclude-dir=.git --exclude-dir=.bare code || true
         {all}; git --git-dir origin/acorn/tidepool/.git log --all --format=%s; }} | grep ^mine || true",
    );
    let find = find.replace(
        all,
        &format!("git --git-dir {} log --all --reflog --format=%s", common.display()),
    );
    desk.sh(".", &find).lines().map(str::to_string).collect()
}

// spec: docs/specs/checkouts.md#1,2,3,5
/// Random work of people and agents, and every action of navgator in between.
#[test]
fn nothing_that_exists_only_here_is_ever_gone_without_a_yes() {
    let removed = AtomicUsize::new(0);
    let play = |dice: &mut Dice| {
        let desk = Desk::new();
        let name = "acorn/tidepool";
        let path = if dice.coin() { desk.clone_of(name) } else { desk.container_of(name) };
        let common = repo(&path).common;
        for step in 0..14 {
            let mut trees = repo(&path).checkouts().expect("readable");
            if trees.is_empty() {
                // All of a bare repo can go.
                tree(&path, "main");
                trees = repo(&path).checkouts().expect("readable");
            }
            let tree = dice.pick(&trees).path.clone();
            let mine = format!("mine-{step}");
            let edit = [
                format!("echo {mine} >file.txt"),
                format!("echo {mine} >.env"),
                format!("echo {mine} >new.txt"),
                format!("save {mine}"),
                format!(
                    "save {mine}; git push -qf origin HEAD:refs/heads/pushed-{step}; git fetch -q"
                ),
                format!("git checkout -q --detach; save {mine}; git checkout -q -"),
                format!("git update-index --skip-worktree file.txt; echo {mine} >file.txt"),
            ];
            // Often someone tidies up, or hardly anything could ever be removed.
            let tidy = "git update-index --no-skip-worktree file.txt
                git reset -q --hard origin/main; git clean -qfd";
            let edit = if dice.roll(3) == 0 { tidy } else { dice.pick(&edit) };
            // A switch of the user can be refused, such as for a changed file.
            desk.sh(&tree, &format!("{{ {edit}; }} || true"));
            if dice.roll(3) == 0 {
                let (to, from) = *dice.pick(&[(REEF, "main"), (PULL, PULL), (PULL, "main")]);
                desk.push(
                    &desk.origin(name),
                    to,
                    from,
                    &format!("echo theirs >.env; git add -f .env; save theirs-{step}"),
                );
            }
            let before = texts(&desk, &common);
            let branch = *dice.pick(&["feat/reef", "#7", "main", "fix", "other"]);
            let mut agreed = String::new();
            let _ = match dice.roll(6) {
                0 | 1 => open(&path, branch).map(|(say, _)| say),
                2 => work(&tree, &Cancel::default(), &|_| {}, |work| {
                    let here = open_at(work.repo, &tree);
                    work.switch(&here, branch).map(|outcome| outcome.say)
                }),
                3 => fetch::all(&repo(&path), &Cancel::default(), &|_| {}).map(|()| String::new()),
                _ => remove(&tree, &Values::new()).or_else(|problem| {
                    let fix = problem.fixes.first().ok_or(problem.clone())?;
                    assert!(fix.confirm.as_ref().is_some_and(|text| text.contains(".env")));
                    agreed = desk.sh(&tree, "cat .env");
                    remove(&tree, &fix.values)
                }),
            };
            removed.fetch_add(usize::from(!tree.exists()), Ordering::Relaxed);
            let after = texts(&desk, &common);
            let gone = before.difference(&after).filter(|text| **text != agreed);
            assert_eq!(gone.collect::<Vec<_>>(), [""; 0], "step {step}");
        }
    };
    // Each waits for git, so they go side by side.
    thread::scope(|scope| {
        let play = &play;
        for seed in 1000..1006 {
            thread::Builder::new()
                .name(format!("history {seed}"))
                .spawn_scoped(scope, move || play(&mut Dice::new(seed, 9)))
                .expect("a thread");
        }
    });
    assert!(removed.into_inner() > 3, "it also does what it is for");
}

fn open_at(repo: &Repo, tree: &Path) -> Checkout {
    let all = repo.checkouts().expect("readable");
    all.into_iter().find(|one| one.path == tree).expect("a checkout")
}

// spec: docs/specs/checkouts.md#2
#[test]
fn a_removal_names_what_is_only_here_and_asks_for_exactly_that() {
    let desk = Desk::new();
    let path = desk.clone_of("acorn/tidepool");
    let [tree, other] = ["feat/reef", "other"].map(|branch| tree(&path, branch));
    let stays = |path: &Path, yes: &Values, says: &str| {
        let problem = remove(path, yes).expect_err(says);
        assert!(path.exists() && problem.to_string().contains(says), "{says}: {problem}");
        problem.fixes.first().map(|fix| fix.values.clone())
    };
    let none = Values::new();
    stays(&path, &none, "the repo itself");
    stays(&desk.path("code"), &none, "not a git worktree");
    let yes = values([(WORKTREE, &*tree.to_string_lossy()), (IGNORED, "target/")]);
    for (make, says, undo) in [
        ("echo >new.txt", "new files that no commit has: new.txt", "rm new.txt"),
        ("echo >a; echo >b; echo >c; echo >d; echo >e", "a, b, c, d and 1 more", "rm [a-e]"),
        ("save mine", "1 commit that no remote has", "git reset -q --hard HEAD~1"),
        ("git checkout -q --detach", "no branch", "git checkout -q -"),
        ("git worktree lock --reason mine .", "locked it: mine", "git worktree unlock ."),
        ("git worktree lock .", "locked it: without a reason", "git worktree unlock ."),
        (
            "git worktree lock .; chmod 0 $(git rev-parse --git-dir)/locked",
            "locked it: without a reason",
            "chmod 600 $(git rev-parse --git-dir)/locked; git worktree unlock .",
        ),
        (
            "git worktree add -q -b agent target/agent",
            "target/agent",
            "git worktree remove target/agent",
        ),
        (
            "git init -q ../o; T=$PWD; cd ../o; save x; git worktree add -q $T/target/theirs",
            "target/theirs",
            "rm -rf target ../o",
        ),
        ("git init -q target/deep/own", "target/deep/own", "rm -rf target"),
        ("git init -q --bare target/deep/x.git", "target/deep/x.git", "rm -rf target"),
        ("git init -q --bare target/x/.bare", "target/x", "rm -rf target"),
    ] {
        desk.sh(&tree, make);
        assert_eq!(stays(&tree, &yes, says), None, "nobody can agree to {says}");
        desk.sh(&tree, undo);
    }
    for mark in ["skip-worktree", "assume-unchanged"] {
        desk.sh(&tree, &format!("git update-index --{mark} file.txt; echo mine >file.txt"));
        stays(&tree, &none, "file.txt");
        let marked =
            desk.sh(&tree, "cat file.txt; git ls-files -v file.txt | grep -v ^H; git status -s");
        assert_eq!(marked.lines().count(), 2, "the mark stays too: {marked}");
        desk.sh(&tree, &format!("git update-index --no-{mark} file.txt; git checkout file.txt"));
    }

    // The names of ignored files are the same everywhere.
    desk.sh(&other, "echo >.env");
    desk.sh(&tree, "echo >.env; ln -s .. link; git update-index --skip-worktree file.txt README.md; rm README.md");
    let mut yes = stays(&tree, &none, ".env").expect("a question");
    assert_eq!(yes[IGNORED], ".env", "what a link leads to stays");
    assert_eq!(stays(&other, &yes, "another worktree"), None);
    yes.remove(WORKTREE);
    assert_eq!(stays(&other, &yes, "another worktree"), None, "a yes for nothing in particular");
    // A yes for a name with a line break is none for its parts, and none for
    // what came later.
    desk.sh(&tree, "mv .env 'target\ny'");
    let whole = stays(&tree, &none, "target").expect("a question");
    desk.sh(&tree, "mv target* target");
    let part = stays(&tree, &whole, "target").expect("a question");
    desk.sh(&tree, "mv target 'target\ny'");
    stays(&tree, &part, "target");
    remove(&tree, &whole).expect("these files");
    // A folder with only some of the names is no repo.
    desk.sh(&other, "rm .env; mkdir -p target/x/refs target/y/objects; touch target/x/HEAD");
    let yes = values([(WORKTREE, &*other.to_string_lossy()), (IGNORED, "target/")]);
    remove(&other, &yes).expect("no repo is in it");
    assert!(
        !tree.exists() && desk.path("code/acorn").exists() && repo(&path).has_branch("feat/reef")
    );
}

// spec: docs/specs/checkouts.md#3,4
/// Agents and rebases commit without a branch. Git leaves out what it cannot
/// read of a log, and says nothing.
#[test]
fn commits_without_a_branch_stay_after_the_worktree() {
    for (table, logs) in [("files", "true"), ("reftable", "true"), ("reftable", "false")] {
        let desk = Desk::new();
        desk.sh(
            ".",
            &format!(
                "git init -qb main --ref-format={table} repo; cd repo; save start
            git config core.logAllRefUpdates {logs}"
            ),
        );
        let path = desk.path("repo");
        let lost = |name: &str, script: &str| {
            desk.sh(
                &path,
                &format!("git worktree add -q --detach ../{name}; cd ../{name}; {script}"),
            )
        };
        let one = lost("one", "save one; save two; git rev-parse HEAD; rm -r ../one");
        let keeps = |ids: &[&str]| {
            let say = prune(&repo(&path)).expect("forgotten").say;
            assert!(ids.iter().all(|id| repo(&path).has_ref(&format!("{KEPT}/{id}"))), "{say}");
            say
        };
        let say = keeps(&[&one]);
        assert!(say.starts_with("Forgot 1 worktree. A commit") && say.contains(&one), "{say}");
        if logs == "false" {
            continue;
        }
        // One has a tag, one is in the log of another worktree, and two are in no log
        // but that of their own.
        let back = "git rev-parse HEAD; git checkout -q --detach main";
        let more =
            lost("more", &format!("save a; git tag safe; {back}; save b; {back}; save c; {back}"));
        let [_, b, c] = more.lines().collect::<Vec<_>>()[..] else { panic!("three: {more}") };
        lost("other", &format!("git checkout -q {b}; git checkout -q --detach main"));
        desk.sh(".", "rm -r more");
        assert!(keeps(&[c]).contains(c), "only this one");
        desk.sh(".", "rm -r other");
        keeps(&[b]);
        if table == "files" {
            // One line broke off behind its two ids and one within them, as after
            // a crash.
            let log = "$(git rev-parse --git-dir)/logs/HEAD";
            let broken = format!(
                "save x; git rev-parse HEAD; git checkout -q --detach main
                L={log}; sed '$d' $L | cut -c1-90 >x; echo 'dead beef' | cat x - >$L; rm -r ../broken"
            );
            keeps(&[&lost("broken", &broken)]);
            lost("closed", &format!("save y; chmod 0 {log}; rm -r ../closed"));
            let problem = prune(&repo(&path)).expect_err("nobody can say what goes");
            assert!(problem.to_string().contains("logs/HEAD"), "{problem}");
            desk.sh(
                &path,
                "chmod 600 .git/worktrees/closed/logs/HEAD; rm .git/worktrees/closed/commondir",
            );
            prune(&repo(&path)).expect_err("git cannot read its log");
            assert!(path.join(".git/worktrees/closed").exists());
        }
    }
}

// spec: docs/specs/checkouts.md#4
#[test]
fn only_a_worktree_that_is_lost_for_sure_is_forgotten() {
    let desk = Desk::new();
    let path = desk.clone_of("acorn/tidepool");
    desk.sh(&path, "mkdir ../disk; for name in disk/far locked lost bad shut taken; do
            git worktree add -q --detach ../$name; done
        git worktree add -q --detach --relative-paths ../near; git worktree lock ../locked; : >.git/worktrees/bad/HEAD
        cd ../disk/far; echo >staged; git add staged; cd ../..; mv disk away; rm -r locked lost bad taken; chmod 0 shut
        git init -q o; cd o; save x; git worktree add -q --detach ../taken");
    let place = |name: &str| {
        let folder = desk.path("code/acorn").join(name);
        usual(&path, &[("branch", "x"), ("folder", &folder.to_string_lossy())])
    };
    for name in ["locked", "bad"] {
        let problem = place(name).expect_err("the place is taken");
        assert!(problem.fixes.is_empty(), "to forget others does not help: {problem}");
    }
    let fix = place("lost").expect_err("git still knows it").fixes.remove(0);
    assert!(fix.id == "prune" && fix.confirm.is_some_and(|text| text.contains("2 worktrees ")));
    assert_eq!(prune(&repo(&path)).expect("pruned").say, "Forgot 2 worktrees.");
    assert_eq!(desk.sh(&path, "ls .git/worktrees"), "bad\nfar\nlocked\nnear\nshut");
    desk.sh(&path, "chmod 755 ../shut");
    let bad = path.join(".git/worktrees/bad");
    kept::keep(&repo(&path), &[bad]).expect_err("nobody knows what it was on");
    place("lost").expect("now it works");
    assert_eq!(desk.sh(&path, "mv ../away ../disk; cd ../disk/far; git status -s"), "A  staged");
}

// spec: docs/specs/checkouts.md#5
#[test]
fn nothing_writes_over_a_file_that_is_only_here() {
    let desk = Desk::new();
    let path = desk.clone_of("acorn/tidepool");
    let pull = tree(&path, "#7");
    let files = "echo theirs >.env; mkdir target; echo theirs >target/x; git add -f .; save new";
    for (name, from) in [(PULL, PULL), ("refs/heads/has-env", "main")] {
        desk.push(&desk.origin("acorn/tidepool"), name, from, files);
    }
    // One in the place of a new file, one in the place of its folder, and one
    // that git was told not to look at.
    for (make, file) in [
        ("echo mine >.env", ".env"),
        ("echo mine >target", "target"),
        ("git update-index --skip-worktree file.txt; echo mine >file.txt", "file.txt"),
        ("git update-index --assume-unchanged file.txt; echo mine >file.txt", "file.txt"),
    ] {
        let _ = [&path, &pull].map(|tree| desk.sh(tree, make));
        let opened = open(&path, "#7").expect("it is open").0;
        let switched = switch(&path, "has-env").expect_err("it would overwrite").to_string();
        for (said, tree) in [(opened, &pull), (switched, &path)] {
            assert!(said.contains(&format!("only here: {file}")), "{said}");
            let undo = "git update-index --no-skip-worktree file.txt; git update-index --no-assume-unchanged file.txt
                git checkout -q file.txt; rm -rf .env target";
            assert_eq!(desk.sh(tree, &format!("cat {file}; {undo}")), "mine");
        }
    }
    assert!(open(&path, "#7").expect("now it can").0.contains("follows"));
    assert_eq!(switch(&path, "has-env").expect("now it can"), "tidepool is on has-env");
    assert_eq!(desk.sh(&path, "cat .env ../tidepool.pr-7/.env"), "theirs\ntheirs");

    // A folder of the repo that becomes a file, and back, is nothing of the user.
    desk.sh(
        &path,
        "git checkout -qb folder main; mkdir docs; echo >docs/one; git add .; save folder
        git checkout -qb flat; git rm -qr docs; echo >docs; git add .; save file",
    );
    switch(&path, "folder").expect("a file became a folder");
    desk.sh(&path, "echo >docs/mine");
    let problem = switch(&path, "flat").expect_err("it would go").to_string();
    assert!(problem.contains("docs/mine"), "{problem}");
    desk.sh(&path, "rm docs/mine");
    switch(&path, "flat").expect("a folder became a file");
}

// spec: docs/specs/checkouts.md#5
#[test]
fn a_fetch_never_writes_over_commits_that_are_only_here() {
    let desk = Desk::new();
    let origin = desk.origin("acorn/lantern");
    desk.sh(
        ".",
        &format!(
            "git clone -q --mirror {} m; cd m; git worktree add -q ../tree feat/reef
        cd ../tree; save mine; git checkout -q --detach",
            origin.display()
        ),
    );
    let (mirror, tree) = (desk.path("m"), desk.path("tree"));
    let fetch = || fetch::all(&repo(&mirror), &Cancel::default(), &|_| {});
    let tip = |name: &str| desk.sh(&mirror, &format!("git log -1 --format=%s {name}"));
    let stays = |name: &str| {
        let problem = fetch().expect_err("it would go").to_string();
        assert!(problem.contains(&format!("not have: {name}. Push")), "{problem}");
        assert_eq!(tip(name), "mine");
    };
    stays("feat/reef");
    // The same for a new worktree that asks for the branch there.
    let folder = desk.path("new");
    let ask =
        [("branch", "new"), ("base", "origin/feat/reef"), ("folder", &*folder.to_string_lossy())];
    usual(&mirror, &ask).expect("a worktree");
    assert_eq!(tip("feat/reef"), "mine");
    // The remote has it now, under another name.
    desk.sh(&tree, &format!("git push -q {} HEAD:refs/heads/other", origin.display()));
    fetch().expect("nothing is lost");
    assert_eq!((&*tip("feat/reef"), &*tip("other")), ("reef", "mine"));
    // With `prune`, a branch that is only here would go too.
    desk.sh(&tree, "git checkout -qb here; save more; save mine; git checkout -q --detach main");
    fetch().expect("it stays");
    desk.sh(&mirror, "git config fetch.prune true");
    stays("here");
    // What navgator fetched itself is no work of anyone here.
    desk.sh(&mirror, "git update-ref refs/navgator/followed/9 here; git branch -qD here");
    fetch().expect("only a copy goes");
}

// spec: docs/specs/checkouts.md#7
#[test]
fn a_branch_follows_its_remote_and_never_at_the_price_of_work_here() {
    let desk = Desk::new();
    let (path, origin) = (desk.clone_of("acorn/tidepool"), desk.origin("acorn/tidepool"));
    let pull = tree(&path, "#7");
    desk.sh(&path, "git branch -q feat/reef origin/feat/reef");
    let close = || desk.sh(&path, "git worktree remove ../tidepool.reef");
    let push = |name: &str, from: &str, text: &str| {
        desk.push(&origin, name, from, &format!("save '{text}'"));
    };
    // Where the new version starts and what it has, what someone does in the
    // worktree, what navgator says, and what is there then.
    for (from, new, script, says, text) in [
        (PULL, "second", "", "already open. It follows", "second"),
        ("", "", "", "It has the last version", "second"),
        ("main", "over", "", "follows", "over"),
        (PULL, "third", "echo edited >file.txt", "still the old version: Its files", "edited"),
        ("main", "again", "", "still the old version", "edited"),
        ("", "", "git checkout file.txt", "follows", "again"),
        (PULL, "last", "save mine", "already open. It differs", "mine"),
        ("main", "anew", "", "It differs", "mine"),
        ("", "", "git reset -q --hard HEAD~1", "follows", "anew"),
        ("main", "found", "git bisect start -q; git checkout -q --detach", "goes on there", "anew"),
        ("", "", "git bisect reset 2>&1", "follows", "found"),
        // A rebase with a conflict, also when no file has changes right now.
        (
            PULL,
            "newer",
            "git branch x main; git worktree add -q ../x x; (cd ../x; save other)
            git rebase x || true",
            "goes on there",
            "",
        ),
        ("", "", "save both", "goes on there", "both"),
    ] {
        desk.sh(&pull, script);
        if !new.is_empty() {
            push(PULL, from, new);
        }
        let say = open(&path, "#7").expect("it is there").0;
        assert!(say.contains(says), "{new} {script}: {say}");
        assert!(text.is_empty() || desk.sh(&pull, "cat file.txt") == text, "{new} {script}");
    }
    assert!(switch(&path, "#7").expect("it leads there").contains("already open"));
    desk.sh(&pull, "git rebase --continue; git worktree remove .");
    let (say, _) = open(&path, "#7").expect("open again");
    assert!(say.contains("is in") && say.contains("It differs"), "{say}");

    // The same for the branch of a colleague, each time in a new worktree.
    for (from, new, says, text) in [
        (REEF, "second", "follows origin/feat/reef", "second"),
        ("", "", "is in", "second"),
        ("main", "third", "1 commit behind origin/feat/reef and stays", "second"),
    ] {
        if !new.is_empty() {
            push(REEF, from, new);
        }
        let (say, tree) = open(&path, "feat/reef").expect("a worktree");
        assert!(say.contains(says) && (!new.is_empty() || !say.contains("origin")), "{say}");
        assert_eq!(desk.sh(tree, "cat file.txt"), text);
        close();
    }
    // One that follows another name was only made from it.
    desk.sh(&path, "git branch -q --track mine origin/main");
    let (say, made) = open(&path, "mine").expect("a worktree");
    assert_eq!(say, format!("mine is in {}", paths::show(&made)));
    for (script, says) in [
        ("mv .git away", "does not answer"),
        ("mv away .git; git branch -D feat/reef", "origin has no feat/reef any more"),
    ] {
        desk.sh(&origin, script);
        assert!(open(&path, "feat/reef").expect("as it was").0.contains(says), "{says}");
        close();
    }

    // Its disk is away. With a moved branch, the new files would look deleted.
    let away = desk.path("code/disk/other");
    desk.sh(&origin, "git branch other main");
    usual(&path, &[("branch", "other"), ("folder", &away.to_string_lossy())]).expect("a worktree");
    push("refs/heads/other", "main", "newer");
    desk.sh("code", "mv disk away");
    switch(&path, "other").expect_err("another worktree has it");
    assert_eq!(
        desk.sh("code", "mv away disk; cd disk/other; git status -s; cat file.txt"),
        "start"
    );
}

/// An agent can commit while navgator compares.
#[test]
fn a_commit_after_the_comparison_stays_on_its_branch() {
    let desk = Desk::new();
    let path = desk.clone_of("acorn/tidepool");
    let tree = tree(&path, "old");
    work(&path, &Cancel::default(), &|_| {}, |work| {
        let compared =
            work.compare("old", "refs/remotes/origin/feat/reef", None).expect("compared");
        assert_eq!(compared.state, Forward::Behind);
        desk.sh(&tree, "save mine");
        let here = open_at(work.repo, &tree);
        for (open, then) in [(Some(&here), "git checkout -q --detach"), (None, "")] {
            work.replace("old", &compared, open).expect_err("the branch is another one now");
            assert_eq!(desk.sh(&tree, &format!("git log -1 --format=%s old; {then}")), "mine");
        }
    });
}

// spec: docs/specs/checkouts.md#6
#[test]
fn a_stop_or_a_failure_leaves_no_trace() {
    let desk = Desk::new();
    let path = desk.clone_of("acorn/tidepool");
    let old = tree(&path, "old");
    // The user presses Stop when this shows.
    let stop_at = |word: &str, what: &dyn Fn(&Work) -> Result<Outcome, Problem>| {
        let cancel = Cancel::default();
        let say = |text: &str| {
            if text.starts_with(word) {
                cancel.cancel()
            }
        };
        work(&path, &cancel, &say, |work| what(work).expect_err(word));
    };
    let fix = values([("branch", "fix")]);
    for word in ["Fetching", "Making"] {
        stop_at(word, &|work| work.add(&Settings::default(), &fix));
    }
    stop_at("Switching", &|work| work.switch(&open_at(work.repo, &path), "feat/reef"));
    for word in ["Looking", "Removing"] {
        stop_at(word, &|work| super::remove(&old, &Values::new(), work.cancel, work.say));
    }
    let broken = Settings { run: vec!["false".to_string()], ..Settings::default() };
    add(&path, &broken, &values([("branch", "feat/reef")])).expect_err("it fails");
    let branches =
        "git branch --format='%(refname:short)' | sort | xargs; git branch --show-current";
    assert_eq!(desk.sh(&path, branches), "main old\nmain");
    // Someone else makes the same branch in this moment, and it stays.
    let meanwhile = |text: &str| {
        if text.starts_with("Making") {
            desk.sh(&path, "git branch --no-track fix origin/main");
        }
    };
    work(&path, &Cancel::default(), &meanwhile, |work| work.add(&Settings::default(), &fix))
        .expect_err("it is theirs");
    assert!(old.exists() && repo(&path).has_branch("fix"));

    // A hook can fail when git is done. Then it is no failure.
    let hook =
        "echo '#!/bin/sh\necho no links >&2; exit 1' >$D/post-checkout; chmod +x $D/post-checkout";
    desk.sh(&path, &format!("D=.git/hooks; mkdir -p $D; {hook}"));
    desk.sh(desk.origin("acorn/tidepool"), "git branch fresh main");
    let switched = switch(&path, "feat/reef").expect("it is there");
    for (say, branch) in
        [(switched, "feat/reef"), (open(&path, "fresh").expect("there").0, "fresh")]
    {
        assert!(say.contains(", but: ") && say.contains("no links"), "{say}");
        assert_eq!(repo(&path).upstream(branch), Some(("origin", branch)));
    }
}

// spec: docs/specs/checkouts.md#1,9
#[test]
fn a_clone_and_a_bare_repo_can_do_the_same() {
    for name in ["acorn/tidepool", "acorn/lantern"] {
        let desk = Desk::new();
        let bare = name.ends_with("lantern");
        let path = if bare { desk.container_of(name) } else { desk.clone_of(name) };
        let origin = desk.origin(name);
        // The remote moved on since the last fetch.
        desk.push(&origin, "refs/heads/main", "main", "save newer");
        desk.sh(&origin, "git branch fresh feat/reef; git branch pr/8 feat/reef");
        for (branch, folder, text, follows) in [
            ("fix the tide", "fix-the-tide", "newer", None),
            ("origin/feat/reef", "reef", "reef", Some(("origin", "feat/reef"))),
            ("feat/reef", "reef", "reef", Some(("origin", "feat/reef"))),
            // Nobody fetched it here.
            ("fresh", "fresh", "reef", Some(("origin", "fresh"))),
            ("pr/8", "8", "proposal", None),
            ("#7", "pr-7", "proposal", Some(("origin", PULL))),
        ] {
            if branch == "pr/8" {
                // Of two things with this name, the branch counts once it is known.
                open(&path, branch).expect_err("there is no such pull request");
                desk.sh(tree(&path, "fresh"), "git fetch -q");
                assert_eq!(
                    desk.sh(tree(&path, branch), "cat file.txt; git worktree remove ."),
                    "reef"
                );
                continue;
            }
            let made = tree(&path, branch);
            let usual =
                if bare { format!("lantern/{folder}") } else { format!("tidepool.{folder}") };
            assert!(made.ends_with(&usual), "{branch}: {}", made.display());
            assert_eq!(desk.sh(&made, "cat file.txt"), text, "{branch}");
            let on = repo(&path).checkouts().expect("readable");
            let on = on.iter().find(|one| one.path == made).and_then(Checkout::branch);
            let on = on.expect("a branch").to_string();
            assert_eq!(repo(&path).upstream(&on), follows, "{branch}");
            if branch == "#7" {
                desk.sh(&made, "git pull -q");
            }
            if branch != "origin/feat/reef" {
                remove(&made, &Values::new()).expect("nothing is lost");
            }
        }
        if desk.sh(tree(&path, "fix/tide"), "git config --default x core.ignorecase") == "true" {
            // Most disks of a Mac keep both names in one file.
            assert_eq!(tree(&path, "Fix/Tide"), tree(&path, "fix/tide"));
            assert_eq!(desk.sh(tree(&path, "Feat/Reef"), "git branch --show-current"), "feat/reef");
        }

        // A program of the user can make them, and chooses the place.
        let tool = "git worktree add -q ../odd-$1 $(git show-ref -q --verify refs/heads/$1 && \
                    echo $1 || echo -b $1 $2)";
        let run = ["sh", "-c", tool, "tool", "{branch}", "{base}"].map(str::to_string).to_vec();
        let settings = Settings { run, ..Settings::default() };
        for (branch, text) in [("own", "newer"), ("#7", "proposal")] {
            let made = add(&path, &settings, &values([("branch", branch)])).expect("a worktree");
            let made = made.select.expect("a folder");
            assert_eq!(desk.sh(made.on_disk().expect("a folder"), "cat file.txt"), text);
        }

        // A branch here with a slash is not one of a remote.
        let (reef, from) =
            (tree(&path, "feat/reef"), [("branch", "on-reef"), ("base", "feat/reef")]);
        desk.sh(&reef, "save mine");
        usual(&path, &from).expect("a worktree");
        assert_eq!(desk.sh(tree(&path, "on-reef"), "cat file.txt"), "mine");

        // Without a network, from the last known state.
        desk.sh(".", "mv origin away");
        assert_eq!(desk.sh(tree(&path, "offline"), "cat file.txt"), "newer");
        for (branch, what) in [("#8", "pull request 8"), ("origin/nope", "nope from origin")] {
            let problem = open(&path, branch).expect_err("nobody answers").to_string();
            assert!(problem.starts_with(&format!("Cannot get {what}: ")), "{problem}");
        }
        desk.sh(".", "git init -q empty");
        let problem = open(&desk.path("empty"), "x").expect_err("nothing to start from");
        assert!(problem.to_string().contains("no commit yet"), "{problem}");
    }
}
