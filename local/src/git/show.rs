//! The git preview. What the files say comes first; what git has to work out
//! follows.

use super::{
    read::{branch_ref, name, remote_ref, Checkout, Head, Repo},
    run::Git,
    worktree::{default_base, prune_action},
    BRANCH,
};
use crate::files::paths;
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Span, Tone},
    item::ItemId,
    plugin::{Action, Cancel, Sink},
    problem::Problem,
};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    thread,
};

const COMMITS: usize = 15;
const CHANGES: usize = 40;
const TREES: usize = 20;
const BRANCHES: usize = 15;

const COMMIT: &str = "\u{f417}";
const REMOTE: &str = "\u{f0c2}";
const APART: &str = "\u{f0ec}";

/// A repo or a worktree. `whole` also shows what belongs to the repo. The
/// result says whether the checkout has changes.
pub fn checkout(
    repo: &Repo,
    checkout: Option<&Checkout>,
    whole: bool,
    sink: &Sink<Doc>,
) -> Result<Option<bool>, Problem> {
    let mut page = Page::default();
    page.facts.push(match checkout.map(|one| &one.head) {
        Some(Head::Branch(branch)) => Fact::new(BRANCH, branch),
        Some(Head::Detached(id)) => {
            Fact::new(COMMIT, format!("no branch, at {}", &id[..id.len().min(8)]))
        }
        None => Fact::new(BRANCH, "no worktree yet"),
    });
    page.facts.extend(checkout.and_then(unfinished).map(|busy| Fact::new("\u{f071}", busy)));
    let mut linked = Vec::new();
    if whole {
        let all = repo.linked();
        let all = all.map_err(|error| Problem::new("Cannot read the worktrees").because(error));
        let (found, lost) = all?;
        page.worktrees = worktrees(&found, lost.len());
        linked = found;
    }
    sink.put(page.doc());

    let folder = checkout.map_or(&repo.common, |one| &one.path);
    let git = Git::at(folder).until(&sink.cancel);
    // Each start of git takes a while on a busy Mac, so they run together.
    let (status, sizes) = thread::scope(|scope| {
        let status = scope.spawn(|| {
            let new = "--untracked-files=normal";
            checkout.map(|_| {
                git.read(&["status", "--porcelain=v2", "--branch", "-z", "--no-renames", new])
            })
        });
        let sizes = scope.spawn(|| {
            let args = ["diff", "--numstat", "-z", "--no-renames", "HEAD"];
            checkout.and_then(|_| git.read(&args).ok()).unwrap_or_default()
        });
        let branches = scope.spawn(|| whole.then(|| branches(repo, &linked, &sink.cancel))?);
        page.commits = Some(commits(repo, &git, "HEAD"));
        page.branches = branches.join().expect("no look panics");
        (status.join().expect("no look panics"), sizes.join().expect("no look panics"))
    });
    // Everything else is good even when the status is not.
    let status = status.transpose().map_err(|failed| failed.so("Cannot say what changed here"));
    let mut dirty = None;
    if let Ok(Some(status)) = &status {
        let status = Status::read(status);
        dirty = Some(!status.files.is_empty());
        page.facts.extend(status.facts(checkout.and_then(Checkout::branch)));
        page.changes = status.lines(&line_counts(&sizes));
    }
    sink.put(page.doc());
    status.map(|_| dirty)
}

/// A branch without a checkout.
pub fn branch(repo: &Repo, name: &str, remote: Option<&str>, sink: &Sink<Doc>) {
    let (full, place) = match remote {
        Some(remote) => (remote_ref(remote, name), Fact::new(REMOTE, format!("on {remote}"))),
        None => {
            let place = Fact::new("\u{f108}", "only on this Mac, without a worktree");
            (branch_ref(name), place)
        }
    };
    let mut page = Page { facts: vec![Fact::new(BRANCH, name), place], ..Page::default() };
    sink.put(page.doc());
    let git = Git::at(&repo.common).until(&sink.cancel);
    if let Some(base) = default_base(repo) {
        let range = format!("{base}...{full}");
        // Two branches without a common past have no distance.
        if let Ok(counts) = git.line(&["rev-list", "--left-right", "--count", &range]) {
            let (behind, ahead) = two_numbers(&counts, '\t').unwrap_or_default();
            page.facts.push(Fact::new(APART, distance(ahead, behind, &base)));
        }
    }
    page.commits = Some(commits(repo, &git, &full));
    sink.put(page.doc());
}

fn two_numbers(text: &str, between: char) -> Option<(usize, usize)> {
    let (one, other) = text.split_once(between)?;
    Some((one.parse().ok()?, other.parse().ok()?))
}

/// The parts that are there so far.
#[derive(Default)]
struct Page {
    facts: Vec<Fact>,
    changes: Vec<Vec<Span>>,
    commits: Option<Block>,
    worktrees: Option<Block>,
    branches: Option<Block>,
}

impl Page {
    fn doc(&self) -> Doc {
        let changes = Some(&self.changes).filter(|lines| !lines.is_empty());
        let changes = changes.map(|lines| Block::Lines { lines: lines.clone() });
        let parts = [&changes, &self.commits, &self.worktrees, &self.branches];
        let parts = parts.into_iter().flatten().cloned();
        Doc::of([Block::facts(self.facts.clone())].into_iter().chain(parts))
    }
}

/// A merge or a rebase that waits for the user.
fn unfinished(checkout: &Checkout) -> Option<String> {
    let signs = [
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("MERGE_HEAD", "merge"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("BISECT_LOG", "bisect"),
    ];
    let (_, what) = signs.iter().find(|(file, _)| checkout.gitdir.join(file).exists())?;
    Some(format!("in the middle of a {what}"))
}

fn worktrees(linked: &[Checkout], lost: usize) -> Option<Block> {
    let mut linked = linked.iter().map(|one| (one.changed(), one)).collect::<Vec<_>>();
    linked.sort_by_key(|(changed, _)| Reverse(*changed));
    let row = |(changed, one): &(Option<i64>, &Checkout)| {
        let name = name(&one.path);
        let branch = one.branch().unwrap_or("no branch");
        // The name of the folder is often the end of the branch.
        let mut about = Vec::from_iter((branch != name).then(|| branch.to_string()));
        about.extend(changed.map(paths::ago));
        let to = Link::Item(ItemId::path(&one.path.to_string_lossy()));
        Row::new(BRANCH, name).about(about.join(" · ")).to(to)
    };
    let mut rows = linked.iter().take(TREES).map(row).collect::<Vec<_>>();
    let quiet = |text: String| Row::new("", text).tone(Tone::Quiet);
    if linked.len() > TREES {
        rows.push(quiet(format!("and {} more", linked.len() - TREES)));
    }
    if lost > 0 {
        let text = format!("{} lost their folder. Forget them", paths::count(lost, "worktree"));
        rows.push(quiet(text).to(Link::action(prune_action(lost))));
    }
    (!rows.is_empty()).then(|| Block::rows("Worktrees", rows))
}

/// The last commits, and which of them no remote has.
fn commits(repo: &Repo, git: &Git, at: &str) -> Block {
    let count = format!("-{COMMITS}");
    let (log, here) = thread::scope(|scope| {
        let here = scope.spawn(|| git.read(&["rev-list", &count, at, "--not", "--remotes"]));
        let log = git.names(&["log", &count, "-z", "--format=%H%x1f%s%x1f%ct%x1f%an", at, "--"]);
        (log, here.join().expect("no look panics").unwrap_or_default())
    });
    let log = match log {
        Ok(log) => log,
        // A repo without a commit is fine. Anything else says why.
        Err(_) if repo.refs("refs/heads/").is_empty() => return Block::note("No commits yet"),
        Err(failed) => return Block::note(failed.cause),
    };
    let here = here.lines().collect::<HashSet<_>>();
    let remote = repo.remote();
    let rows = log.iter().filter_map(|line| {
        let [id, subject, time, author] = fields(line)?;
        let about = format!("{author} · {}", paths::ago(time.parse().ok()?));
        let row = Row::new(COMMIT, subject);
        let Some(remote) = &remote else {
            return Some(row.about(about));
        };
        Some(if here.contains(id) {
            row.about(about + " · not pushed").tone(Tone::Accent)
        } else {
            row.about(about).to(remote.commit_page(id).map(Link::Url))
        })
    });
    Block::rows("Commits", rows)
}

/// What git puts between two `%x1f`.
fn fields<const N: usize>(line: &str) -> Option<[&str; N]> {
    line.split('\u{1f}').collect::<Vec<_>>().try_into().ok()
}

/// The last branches that have no checkout. Each opens in a worktree.
fn branches(repo: &Repo, linked: &[Checkout], cancel: &Cancel) -> Option<Block> {
    let own = repo.own();
    let open = linked.iter().chain(&own).filter_map(Checkout::branch).collect::<HashSet<_>>();
    // Ask for more, because some have a checkout.
    let count = format!("--count={}", BRANCHES + 2 * open.len() + 1);
    let format = "--format=%(refname)%1f%(committerdate:unix)%1f%(authorname)";
    let args = ["for-each-ref", "--sort=-committerdate", &count, format];
    let git = Git::at(&repo.common).until(cancel);
    let list = git.read(&[&args[..], &["refs/heads", "refs/remotes"]].concat()).ok()?;
    let mut seen = HashSet::new();
    let rows = list.lines().filter_map(|line| {
        let [name, time, author] = fields(line)?;
        let (icon, text, branch) = match name.strip_prefix("refs/remotes/") {
            Some(name) => (REMOTE, name, name.split_once('/')?.1),
            None => (BRANCH, name.strip_prefix("refs/heads/")?, name.strip_prefix("refs/heads/")?),
        };
        if branch == "HEAD" || open.contains(branch) || !seen.insert(branch) {
            return None;
        }
        let about = format!("{author} · {}", paths::ago(time.parse().ok()?));
        Some(Row::new(icon, branch).about(about).to(Link::action(open_action(text))))
    });
    let rows = rows.take(BRANCHES).collect::<Vec<_>>();
    (!rows.is_empty()).then(|| Block::rows("Branches without a worktree", rows))
}

/// Open one branch in a worktree, without a form.
pub fn open_action(branch: &str) -> Action {
    let action = Action::new("open", "Open in a worktree", BRANCH);
    action.of(super::ID).rank(60).value("branch", branch)
}

fn distance(ahead: usize, behind: usize, of: &str) -> String {
    match (ahead, behind) {
        (0, 0) => format!("same as {of}"),
        (ahead, 0) => format!("{ahead} ahead of {of}"),
        (0, behind) => format!("{behind} behind {of}"),
        (ahead, behind) => format!("{ahead} ahead, {behind} behind {of}"),
    }
}

/// What `git status` says.
#[derive(Debug, Default, PartialEq)]
struct Status {
    upstream: Option<String>,
    /// Ahead and behind. Missing when the upstream is gone.
    apart: Option<(usize, usize)>,
    /// A letter and a path.
    files: Vec<(char, String)>,
}

impl Status {
    /// The format of `--porcelain=v2 --branch -z --no-renames`.
    fn read(text: &str) -> Self {
        let mut status = Self::default();
        for line in text.split('\0') {
            let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
            // Before the path come this many fields.
            let mut file = |sign: char, fields: usize| {
                let path = rest.splitn(fields + 1, ' ').last().unwrap_or("");
                status.files.push((sign, path.to_string()));
            };
            match (kind, rest.split_once(' ')) {
                ("#", Some(("branch.upstream", name))) => status.upstream = Some(name.to_string()),
                ("#", Some(("branch.ab", counts))) => {
                    status.apart = two_numbers(&counts.replace(['+', '-'], ""), ' ');
                }
                ("1", _) => {
                    // Staged and not staged; the later one is newer.
                    let sign = rest.chars().take(2).filter(|sign| *sign != '.').last();
                    file(sign.unwrap_or('M'), 7);
                }
                ("u", _) => file('U', 9),
                ("?", _) => file('?', 0),
                _ => {}
            }
        }
        status
    }

    fn facts(&self, branch: Option<&str>) -> Vec<Fact> {
        let mut facts = match (&self.upstream, self.apart) {
            (Some(name), Some((ahead, behind))) => {
                vec![Fact::new(APART, distance(ahead, behind, name))]
            }
            (Some(name), None) => vec![Fact::new(REMOTE, format!("{name} is gone"))],
            (None, _) if branch.is_some() => vec![Fact::new(REMOTE, "follows no remote branch")],
            _ => Vec::new(),
        };
        let (mut conflicts, mut changed, mut new) = (0, 0, 0);
        for (sign, _) in &self.files {
            match sign {
                'U' => conflicts += 1,
                '?' => new += 1,
                _ => changed += 1,
            }
        }
        let parts = [(conflicts, "in conflict"), (changed, "changed"), (new, "new")];
        let parts = parts.iter().filter(|(count, _)| *count > 0);
        let parts = parts.map(|(count, word)| format!("{count} {word}")).collect::<Vec<_>>();
        facts.push(if parts.is_empty() {
            Fact::new("\u{f00c}", "no changes")
        } else {
            Fact::new("\u{f040}", parts.join(", "))
        });
        facts
    }

    fn lines(&self, counts: &HashMap<&str, (&str, &str)>) -> Vec<Vec<Span>> {
        let line = |(sign, file): &(char, String)| {
            let (sign, tone) = match sign {
                'A' => ('A', Tone::Good),
                'D' => ('D', Tone::Bad),
                'U' => ('U', Tone::Red),
                '?' => ('+', Tone::Cyan),
                sign => (*sign, Tone::Wait),
            };
            let mut line = vec![Span::new(format!("{sign} "), tone), Span::new(file, Tone::Plain)];
            if let Some((plus, minus)) = counts.get(file.as_str()) {
                line.push(Span::new(format!("  +{plus}"), Tone::Good));
                line.push(Span::new(format!(" -{minus}"), Tone::Bad));
            }
            line
        };
        let mut lines = self.files.iter().take(CHANGES).map(line).collect::<Vec<_>>();
        if self.files.len() > CHANGES {
            let more = format!("and {} more", self.files.len() - CHANGES);
            lines.push(vec![Span::new(more, Tone::Quiet)]);
        }
        lines
    }
}

/// Lines that came and went, by path. A binary file has none.
fn line_counts(text: &str) -> HashMap<&str, (&str, &str)> {
    let lines = text.split('\0').filter_map(|line| {
        let mut parts = line.splitn(3, '\t');
        let (plus, minus) = (parts.next()?, parts.next()?);
        (plus != "-").then_some((parts.next()?, (plus, minus)))
    });
    lines.collect()
}

#[cfg(test)]
mod tests {
    use super::{super::fixture::Desk, *};
    use navgator_core::plugin::Event;
    use std::{
        fs,
        path::Path,
        sync::{Arc, Mutex},
    };

    fn docs(show: impl FnOnce(&Sink<Doc>) -> Result<(), Problem>) -> Vec<String> {
        let docs = Arc::new(Mutex::new(Vec::new()));
        let put = Arc::clone(&docs);
        let sink = Sink::new(Cancel::default(), move |event| {
            if let Event::Item(doc) = event {
                let text = serde_json::to_string(&doc).expect("JSON");
                put.lock().expect("no panic").push(text);
            }
        });
        show(&sink).expect("a preview");
        let docs = docs.lock().expect("no panic").clone();
        docs
    }

    fn repo(path: &Path) -> Repo {
        Repo::around(path).expect("readable").expect("a repo")
    }

    #[test]
    fn a_checkout_shows_its_state() {
        let desk = Desk::new();
        let path = desk.clone_of("acorn/tidepool");
        desk.commit(&path, "mine");
        fs::write(path.join("file.txt"), "a\nb\n").expect("written");
        fs::write(path.join("ein neuer name.txt"), "").expect("written");
        fs::remove_file(path.join("README.md")).expect("removed");
        desk.git_in(&path, &["worktree", "add", "-q", "-b", "fix", "../fix"]);
        desk.git_in(&path, &["config", "status.showUntrackedFiles", "no"]);
        let repo = repo(&path);
        let own = repo.own().expect("a checkout");
        let docs = docs(|sink| checkout(&repo, Some(&own), true, sink).map(|_| ()));
        assert_eq!(docs.len(), 2, "the files of git first");
        assert!(docs[0].contains("\"main\"") && docs[0].contains("Worktrees"));
        for part in [
            "1 ahead of origin/main",
            "2 changed, 1 new",
            "ein neuer name.txt",
            "+2",
            "not pushed",
            "https://github.com/acorn/tidepool/commit/",
            "Branches without a worktree",
            "origin/feat/reef",
            "/fix\"",
        ] {
            assert!(docs[1].contains(part), "{part}: {}", docs[1]);
        }
    }

    #[test]
    fn a_repo_without_commits_or_worktrees_is_fine() {
        let desk = Desk::new();
        desk.git(".", &["init", "-q", "-b", "main", "empty"]);
        desk.git(".", &["init", "-q", "--bare", "naked.git"]);
        for name in ["empty", "naked.git"] {
            let repo = repo(&desk.path(name));
            let docs = docs(|sink| checkout(&repo, repo.own().as_ref(), true, sink).map(|_| ()));
            assert!(docs[1].contains("No commits yet"), "{}", docs[1]);
        }
    }

    #[test]
    fn a_branch_shows_how_far_it_is() {
        let desk = Desk::new();
        let repo = repo(&desk.container_of("acorn/lantern"));
        let docs = docs(|sink| {
            branch(&repo, "feat/reef", Some("origin"), sink);
            Ok(())
        });
        assert!(docs[1].contains("1 ahead of origin/main"), "{}", docs[1]);
        assert!(docs[1].contains("reef"));
    }

    #[test]
    fn status_lines_keep_odd_names() {
        let text = "# branch.oid 1f\0# branch.head main\0# branch.upstream origin/main\0\
                    # branch.ab +2 -3\0\
                    1 .M N... 100644 100644 100644 1f 1f a b  c.txt\0\
                    1 A. N... 000000 100644 100644 00 1f new\0\
                    u UU N... 100644 100644 100644 100644 1f 2f 3f both ways\0? x y\0";
        let status = Status::read(text);
        assert_eq!(status.apart, Some((2, 3)));
        let files = [('M', "a b  c.txt"), ('A', "new"), ('U', "both ways"), ('?', "x y")];
        assert_eq!(status.files, files.map(|(sign, name)| (sign, name.to_string())));
    }
}
