//! Gets commits from the remotes, and never at the price of those here.

use super::{read::Repo, run::Failed, run::Git};
use navgator_core::{plugin::Cancel, problem::Problem};
use std::collections::BTreeMap;

const HEADS: &str = "refs/heads/";
/// Names in one command, and the most ids in one. macOS allows 1 MB.
const PART: usize = 500;
const MOST: usize = 15_000;

/// Fetch only `what`. Without `--refmap`, git also does what the config says,
/// and in a mirror that writes over the branch here.
pub fn one(git: &Git, remote: &str, what: &str, say: &dyn Fn(&str)) -> Result<(), Failed> {
    git.work(&["fetch", "--progress", "--refmap=", remote, what], say)
        .map(|_| ())
}

/// Fetch what the config says, from all remotes.
pub fn all(repo: &Repo, cancel: &Cancel, say: &dyn Fn(&str)) -> Result<(), Problem> {
    let git = Git::at(&repo.common).until(cancel);
    let title = || format!("Cannot fetch {}", repo.name());
    let remotes = git.read(&["remote"]).map_err(|failed| failed.so(title()))?;
    if remotes.trim().is_empty() {
        let cause = format!("{} has no remote", repo.name());
        return Err(Problem::new("Nothing to fetch").because(cause));
    }
    let lost = overwritten(&git, say).map_err(|failed| failed.so(title()))?;
    if !lost.is_empty() {
        let cause = format!(
            "This repo copies the branches of its remote over its own, and these have commits \
             that the remote does not have: {}. Push them first.",
            lost.join(", ")
        );
        return Err(Problem::new(title()).because(cause));
    }
    git.work(&["fetch", "--all", "--progress"], say)
        .map(|_| ())
        .map_err(|failed| failed.so(title()))
}

/// `+refs/heads/*:refs/remotes/origin/*`
struct Rule {
    remote: String,
    force: bool,
    from: String,
    to: String,
}

impl Rule {
    fn read(key: &str, text: &str) -> Option<Self> {
        let remote = key.strip_prefix("remote.")?.strip_suffix(".fetch")?;
        let (from, to) = text.trim_start_matches('+').split_once(':')?;
        let to = if to.starts_with("refs/") {
            to.to_string()
        } else {
            format!("{HEADS}{to}")
        };
        Some(Self {
            remote: remote.to_string(),
            force: text.starts_with('+'),
            from: from.to_string(),
            to,
        })
    }

    /// Whether it writes to branches of this repo itself.
    fn is_mirror(&self) -> bool {
        let start = self.to.split('*').next().unwrap_or_default();
        start.starts_with(HEADS) || self.to.contains('*') && HEADS.starts_with(start)
    }

    /// What the remote calls the thing that goes to `name` here.
    fn source(&self, name: &str) -> Option<String> {
        let Some((start, end)) = self.to.split_once('*') else {
            return (self.to == name).then(|| self.from.clone());
        };
        let middle = name.strip_prefix(start)?.strip_suffix(end)?;
        Some(self.from.replacen('*', middle, 1))
    }
}

/// The branches that a fetch would move or delete although they have commits
/// that their remote does not have.
fn overwritten(git: &Git, say: &dyn Fn(&str)) -> Result<Vec<String>, Failed> {
    let find = ["config", "-z", "--get-regexp", r"^remote\..*\.fetch$"];
    // Without a rule, git ends with a failure.
    let rules = git.read(&find).unwrap_or_default();
    let rules = rules
        .split('\0')
        .filter_map(|line| line.split_once('\n'))
        .filter_map(|(key, text)| Rule::read(key, text));
    let rules = rules.filter(Rule::is_mirror).collect::<Vec<_>>();
    if rules.is_empty() {
        return Ok(Vec::new());
    }
    let list = git.read(&["for-each-ref", "--format=%(objectname) %(refname)"])?;
    let here = list.lines().filter_map(|line| line.split_once(' '));
    // What navgator fetched itself is no work of anyone here.
    let theirs = [
        "refs/remotes/",
        "refs/navgator/pull/",
        "refs/navgator/followed/",
    ];
    let here = here.filter(|(_, name)| !theirs.iter().any(|start| name.starts_with(start)));
    let here = here.collect::<Vec<_>>();

    let mut lost = Vec::new();
    for rule in &rules {
        let remote = rule.remote.as_str();
        say(&format!("Asking {remote} for its branches"));
        let list = git.read(&["ls-remote", remote])?;
        let there = list.lines().filter_map(|line| line.split_once('\t'));
        let there = there
            .map(|(id, name)| (name, id))
            .collect::<BTreeMap<_, _>>();
        let prunes = [format!("remote.{remote}.prune"), "fetch.prune".to_string()]
            .iter()
            .find_map(|key| git.read(&["config", "--type=bool", "--get", key]).ok())
            .is_some_and(|value| value.trim() == "true");
        let (mut risky, mut get) = (Vec::new(), Vec::new());
        for (id, name) in &here {
            let Some(source) = rule.source(name) else {
                continue;
            };
            match there.get(source.as_str()) {
                Some(new) if new == id => {}
                Some(_) if rule.force => {
                    risky.push(*name);
                    get.push(source);
                }
                None if prunes => risky.push(*name),
                _ => {}
            }
        }
        // Get the commits to compare with, and move nothing.
        for part in get.chunks(PART) {
            let mut args = vec![
                "fetch",
                "--progress",
                "--refmap=",
                "--no-tags",
                "--no-prune",
                "--no-write-fetch-head",
                remote,
            ];
            args.extend(part.iter().map(String::as_str));
            git.work(&args, say)?;
        }
        let wanted = get.iter().filter_map(|name| there.get(name.as_str()));
        let ids = wanted.chain(there.values()).take(MOST).copied();
        let ids = ids.collect::<Vec<_>>();
        let own = |names: &[&str]| {
            let mut args = vec!["rev-list", "--count", "--ignore-missing"];
            args.extend(names);
            args.push("--not");
            args.extend(&ids);
            git.read(&args).map(|count| count.trim() != "0")
        };
        for part in risky.chunks(PART) {
            if !own(part)? {
                continue;
            }
            for name in part {
                if own(&[name])? {
                    lost.push(name.strip_prefix(HEADS).unwrap_or(name).to_string());
                }
            }
        }
    }
    lost.sort();
    lost.dedup();
    Ok(lost)
}
