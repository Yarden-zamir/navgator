//! The git preview. What the files say comes first; what git has to work out
//! follows.

use super::{
    read::{Checkout, Head, Repo},
    run::Git,
    worktree::prune_action,
};
use crate::files::paths;
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Span, Tone},
    item::{Icon, ItemId},
    plugin::{Action, Cancel, Sink, Values},
    problem::Problem,
};
use std::{
    collections::{HashMap, HashSet},
    thread,
};

const COMMITS: usize = 15;
const CHANGES: usize = 40;
const TREES: usize = 20;
const BRANCHES: usize = 15;

const BRANCH: &str = "\u{e725}";
const COMMIT: &str = "\u{f417}";
const REMOTE: &str = "\u{f0c2}";

fn fact(icon: &str, text: impl Into<String>) -> Fact {
    Fact {
        icon: Some(Icon::Glyph(icon.to_string())),
        text: text.into(),
    }
}

/// A repo or a worktree. `whole` also shows what belongs to the repo. The
/// result says whether the checkout has changes.
pub fn checkout(
    repo: &Repo,
    checkout: Option<&Checkout>,
    whole: bool,
    sink: &Sink<Doc>,
) -> Result<Option<bool>, Problem> {
    let facts = match checkout.map(|one| &one.head) {
        Some(Head::Branch(branch)) => vec![fact(BRANCH, branch)],
        Some(Head::Detached(id)) => {
            vec![fact(
                COMMIT,
                format!("no branch, at {}", &id[..id.len().min(8)]),
            )]
        }
        None => vec![fact(BRANCH, "no worktree yet")],
    };
    let mut page = Page {
        facts,
        ..Page::default()
    };
    if let Some(busy) = checkout.and_then(unfinished) {
        page.facts.push(fact("\u{f071}", busy));
    }
    let mut linked = Vec::new();
    if whole {
        let all = repo.linked();
        let lost;
        (linked, lost) =
            all.map_err(|error| Problem::new("Cannot read the worktrees").because(error))?;
        page.worktrees = worktrees(&linked, lost.len());
    }
    sink.put(page.doc());

    let folder = checkout.map_or(&repo.common, |one| &one.path);
    let git = Git::at(folder).until(&sink.cancel);
    // Each start of git takes a while on a busy Mac, so they run together.
    let (status, sizes, commits, branches) = thread::scope(|scope| {
        let status = scope.spawn(|| {
            let args = [
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--no-renames",
                "--untracked-files=normal",
            ];
            checkout.map(|_| git.read(&args))
        });
        let sizes = scope.spawn(|| {
            let args = ["diff", "--numstat", "-z", "--no-renames", "HEAD"];
            checkout.and_then(|_| git.read(&args).ok())
        });
        let branches = scope.spawn(|| whole.then(|| branches(repo, &linked, &sink.cancel)));
        let commits = commits(repo, &git, "HEAD");
        (
            status.join().expect("no look panics"),
            sizes.join().expect("no look panics"),
            commits,
            branches.join().expect("no look panics"),
        )
    });
    page.commits = Some(commits);
    page.branches = branches.flatten();
    // Everything else is good even when the status is not.
    let status = status
        .transpose()
        .map_err(|failed| failed.so("Cannot say what changed here"));
    let mut dirty = None;
    if let Ok(Some(status)) = &status {
        let status = Status::read(status);
        dirty = Some(!status.files.is_empty());
        page.facts
            .extend(status.facts(checkout.and_then(Checkout::branch)));
        page.changes = status.lines(&line_counts(sizes.as_deref().unwrap_or_default()));
    }
    sink.put(page.doc());
    status.map(|_| dirty)
}

/// A branch without a checkout.
pub fn branch(
    repo: &Repo,
    name: &str,
    remote: Option<&str>,
    sink: &Sink<Doc>,
) -> Result<(), Problem> {
    let mut page = Page {
        facts: vec![fact(BRANCH, name)],
        ..Page::default()
    };
    page.facts.push(match remote {
        Some(remote) => fact(REMOTE, format!("on {remote}")),
        None => fact("\u{f108}", "only on this Mac, without a worktree"),
    });
    sink.put(page.doc());
    let git = Git::at(&repo.common).until(&sink.cancel);
    let full = match remote {
        Some(remote) => format!("refs/remotes/{remote}/{name}"),
        None => format!("refs/heads/{name}"),
    };
    if let Some(base) = super::worktree::default_base(repo) {
        let range = format!("{base}...{full}");
        // Two branches without a common past have no distance.
        if let Ok(counts) = git.read(&["rev-list", "--left-right", "--count", &range]) {
            let mut counts = counts
                .split_whitespace()
                .filter_map(|text| text.parse().ok());
            let (behind, ahead) = (counts.next().unwrap_or(0), counts.next().unwrap_or(0));
            page.facts
                .push(fact("\u{f0ec}", distance(ahead, behind, &base)));
        }
    }
    page.commits = Some(commits(repo, &git, &full));
    sink.put(page.doc());
    Ok(())
}

/// The parts that are there so far.
#[derive(Default)]
struct Page {
    facts: Vec<Fact>,
    changes: Vec<Vec<Span>>,
    worktrees: Option<Block>,
    commits: Option<Block>,
    branches: Option<Block>,
}

impl Page {
    fn doc(&self) -> Doc {
        let mut blocks = vec![Block::Facts {
            facts: self.facts.clone(),
        }];
        if !self.changes.is_empty() {
            blocks.push(Block::Lines {
                lines: self.changes.clone(),
            });
        }
        let parts = [&self.commits, &self.worktrees, &self.branches];
        blocks.extend(parts.into_iter().flatten().cloned());
        Doc::of(blocks)
    }
}

/// A merge or a rebase that waits for the user.
fn unfinished(checkout: &Checkout) -> Option<&'static str> {
    [
        ("rebase-merge", "in the middle of a rebase"),
        ("rebase-apply", "in the middle of a rebase"),
        ("MERGE_HEAD", "in the middle of a merge"),
        ("CHERRY_PICK_HEAD", "in the middle of a cherry-pick"),
        ("REVERT_HEAD", "in the middle of a revert"),
        ("BISECT_LOG", "in the middle of a bisect"),
    ]
    .into_iter()
    .find(|(file, _)| checkout.gitdir.join(file).exists())
    .map(|(_, text)| text)
}

fn worktrees(linked: &[Checkout], lost: usize) -> Option<Block> {
    let mut linked = linked
        .iter()
        .map(|one| (one.changed(), one))
        .collect::<Vec<_>>();
    linked.sort_by_key(|(changed, _)| std::cmp::Reverse(*changed));
    let more = linked.len().saturating_sub(TREES);
    let mut rows = linked
        .iter()
        .take(TREES)
        .map(|(changed, one)| {
            let name = super::read::name(&one.path);
            let branch = one.branch().unwrap_or("no branch");
            // The name of the folder is often the end of the branch.
            let mut about = Vec::from_iter((branch != name).then(|| branch.to_string()));
            about.extend(changed.map(paths::ago));
            Row {
                icon: Some(Icon::Glyph(BRANCH.to_string())),
                text: name,
                about: Some(about.join(" · ")).filter(|about| !about.is_empty()),
                tone: Tone::Plain,
                to: Some(Link::Item(ItemId::path(&one.path.to_string_lossy()))),
            }
        })
        .collect::<Vec<_>>();
    if more > 0 {
        rows.push(quiet(format!("and {more} more")));
    }
    if lost > 0 {
        let action = prune_action(lost);
        let lost = paths::count(lost, "worktree");
        rows.push(Row {
            to: Some(Link::Action(Box::new(action))),
            ..quiet(format!("{lost} lost their folder. Forget them"))
        });
    }
    (!rows.is_empty()).then(|| Block::Rows {
        title: Some("Worktrees".to_string()),
        rows,
    })
}

fn quiet(text: String) -> Row {
    Row {
        icon: None,
        text,
        about: None,
        tone: Tone::Quiet,
        to: None,
    }
}

/// The last commits, and which of them no remote has.
fn commits(repo: &Repo, git: &Git, at: &str) -> Block {
    let title = Some("Commits".to_string());
    let count = format!("-{COMMITS}");
    let (log, here) = thread::scope(|scope| {
        let here = scope.spawn(|| {
            let args = ["rev-list", &count, at, "--not", "--remotes"];
            git.read(&args).unwrap_or_default()
        });
        let log = git.read(&[
            "log",
            &count,
            "-z",
            "--format=%H%x1f%s%x1f%ct%x1f%an",
            at,
            "--",
        ]);
        (log, here.join().expect("no look panics"))
    });
    let log = match log {
        Ok(log) => log,
        // A repo without a commit is fine. Anything else says why.
        Err(failed) => {
            let none = repo.refs("refs/heads/").is_empty();
            let text = if none {
                "No commits yet".to_string()
            } else {
                failed.cause
            };
            return Block::Note { text };
        }
    };
    let here = here.lines().collect::<HashSet<_>>();
    let remote = repo.remote();
    let rows = log.split('\0').filter_map(|line| {
        let mut parts = line.split('\u{1f}');
        let (id, subject) = (parts.next()?, parts.next()?);
        let time = parts.next()?.parse().ok()?;
        let author = parts.next()?;
        let new = here.contains(id) && remote.is_some();
        let page = remote
            .as_ref()
            .filter(|_| !new)
            .and_then(|one| one.commit_page(id));
        let mut about = format!("{author} · {}", paths::ago(time));
        if new {
            about.push_str(" · not pushed");
        }
        Some(Row {
            icon: Some(Icon::Glyph(COMMIT.to_string())),
            text: subject.to_string(),
            about: Some(about),
            tone: if new { Tone::Accent } else { Tone::Plain },
            to: page.map(Link::Url),
        })
    });
    Block::Rows {
        title,
        rows: rows.collect(),
    }
}

/// The last branches that have no checkout. Each opens in a worktree.
fn branches(repo: &Repo, linked: &[Checkout], cancel: &Cancel) -> Option<Block> {
    let own = repo.own();
    let open = linked
        .iter()
        .chain(own.as_ref())
        .filter_map(Checkout::branch);
    let open = open.collect::<HashSet<_>>();
    // Ask for more, because some have a checkout.
    let count = format!("--count={}", BRANCHES + 2 * open.len() + 1);
    let list = Git::at(&repo.common).until(cancel).read(&[
        "for-each-ref",
        "--sort=-committerdate",
        &count,
        "--format=%(refname)%1f%(committerdate:unix)%1f%(authorname)",
        "refs/heads",
        "refs/remotes",
    ]);
    let list = list.ok()?;
    let mut seen = HashSet::new();
    let rows = list.lines().filter_map(|line| {
        let mut parts = line.split('\u{1f}');
        let name = parts.next()?;
        let (remote, branch) = match name.strip_prefix("refs/remotes/") {
            Some(name) => name
                .split_once('/')
                .map(|(remote, branch)| (Some(remote), branch))?,
            None => (None, name.strip_prefix("refs/heads/")?),
        };
        if branch == "HEAD" || open.contains(branch) || !seen.insert(branch) {
            return None;
        }
        let time = parts.next()?.parse().ok()?;
        let about = format!("{} · {}", parts.next()?, paths::ago(time));
        let text = remote.map_or_else(|| branch.to_string(), |remote| format!("{remote}/{branch}"));
        let icon = if remote.is_some() { REMOTE } else { BRANCH };
        Some(Row {
            icon: Some(Icon::Glyph(icon.to_string())),
            to: Some(Link::Action(Box::new(open_action(&text)))),
            text: branch.to_string(),
            about: Some(about),
            tone: Tone::Plain,
        })
    });
    let rows = rows.take(BRANCHES).collect::<Vec<_>>();
    (!rows.is_empty()).then(|| Block::Rows {
        title: Some("Branches without a worktree".to_string()),
        rows,
    })
}

/// Open one branch in a worktree, without a form.
pub fn open_action(branch: &str) -> Action {
    Action {
        plugin: super::ID.to_string(),
        rank: 60,
        values: Values::from([("branch".to_string(), branch.to_string())]),
        ..Action::new("open", "Open in a worktree", BRANCH)
    }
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
            let after = |fields: usize| rest.splitn(fields + 1, ' ').last().unwrap_or("");
            match kind {
                "#" => match rest.split_once(' ') {
                    Some(("branch.upstream", name)) => status.upstream = Some(name.to_string()),
                    Some(("branch.ab", counts)) => {
                        let mut counts = counts
                            .split(' ')
                            .filter_map(|count| count.trim_start_matches(['+', '-']).parse().ok());
                        status.apart = counts.next().zip(counts.next());
                    }
                    _ => {}
                },
                "1" => {
                    let signs = rest.as_bytes();
                    // Staged and not staged; the later one is newer.
                    let sign = signs.get(1).filter(|sign| **sign != b'.');
                    let sign = sign.or(signs.first()).copied().unwrap_or(b'M');
                    status.files.push((char::from(sign), after(7).to_string()));
                }
                "u" => status.files.push(('U', after(9).to_string())),
                "?" => status.files.push(('?', rest.to_string())),
                _ => {}
            }
        }
        status
    }

    fn facts(&self, branch: Option<&str>) -> Vec<Fact> {
        let mut facts = Vec::new();
        match (&self.upstream, self.apart) {
            (Some(name), Some((ahead, behind))) => {
                facts.push(fact("\u{f0ec}", distance(ahead, behind, name)));
            }
            (Some(name), None) => facts.push(fact(REMOTE, format!("{name} is gone"))),
            (None, _) if branch.is_some() => facts.push(fact(REMOTE, "follows no remote branch")),
            _ => {}
        }
        let count =
            |signs: fn(char) -> bool| self.files.iter().filter(|(sign, _)| signs(*sign)).count();
        let parts = [
            (count(|sign| sign == 'U'), "in conflict"),
            (count(|sign| !"U?".contains(sign)), "changed"),
            (count(|sign| sign == '?'), "new"),
        ];
        let parts = parts
            .iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, word)| format!("{count} {word}"))
            .collect::<Vec<_>>();
        facts.push(if parts.is_empty() {
            fact("\u{f00c}", "no changes")
        } else {
            fact("\u{f040}", parts.join(", "))
        });
        facts
    }

    fn lines(&self, counts: &HashMap<&str, (&str, &str)>) -> Vec<Vec<Span>> {
        let span = |text: String, tone| Span {
            text,
            tone,
            bold: false,
        };
        let mut lines = self
            .files
            .iter()
            .take(CHANGES)
            .map(|(sign, file)| {
                let tone = match sign {
                    'A' => Tone::Good,
                    'D' => Tone::Bad,
                    'U' => Tone::Red,
                    '?' => Tone::Cyan,
                    _ => Tone::Wait,
                };
                let sign = if *sign == '?' { '+' } else { *sign };
                let mut line = vec![
                    span(format!("{sign} "), tone),
                    span(file.clone(), Tone::Plain),
                ];
                if let Some((plus, minus)) = counts.get(file.as_str()) {
                    line.push(span(format!("  +{plus}"), Tone::Good));
                    line.push(span(format!(" -{minus}"), Tone::Bad));
                }
                line
            })
            .collect::<Vec<_>>();
        if let Some(more @ 1..) = self.files.len().checked_sub(CHANGES) {
            lines.push(vec![span(format!("and {more} more"), Tone::Quiet)]);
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
        let docs = docs(|sink| branch(&repo, "feat/reef", Some("origin"), sink));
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
        let files = [
            ('M', "a b  c.txt"),
            ('A', "new"),
            ('U', "both ways"),
            ('?', "x y"),
        ];
        assert_eq!(
            status.files,
            files.map(|(sign, name)| (sign, name.to_string()))
        );
    }
}
