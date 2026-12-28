//! Gets commits from the remotes, and never at the price of those here.

use super::{
    read::Repo,
    run::{Failed, Git, PART},
};
use navgator_core::{plugin::Cancel, problem::Problem};
use std::collections::{BTreeMap, BTreeSet};

const HEADS: &str = "refs/heads/";
/// The most ids in one command. macOS allows 1 MB.
const MOST: usize = 15_000;

/// Fetch only `what`. Without `--refmap`, git also does what the config says,
/// and in a mirror that writes over the branch here.
pub fn one(git: &Git, remote: &str, what: &str, say: &dyn Fn(&str)) -> Result<(), Failed> {
    git.work(&["fetch", "--progress", "--refmap=", remote, what], say)
}

/// Fetch what the config says, from all remotes.
pub fn all(repo: &Repo, cancel: &Cancel, say: &dyn Fn(&str)) -> Result<(), Problem> {
    let git = Git::at(&repo.common).until(cancel);
    let cannot = |failed: Failed| failed.so(format!("Cannot fetch {}", repo.name()));
    if git.line(&["remote"]).map_err(cannot)?.is_empty() {
        let cause = format!("{} has no remote", repo.name());
        return Err(Problem::new("Nothing to fetch").because(cause));
    }
    let lost = overwritten(&git, say).map_err(cannot)?;
    if !lost.is_empty() {
        let lost = Vec::from_iter(lost).join(", ");
        return Err(cannot(Failed::from(format!(
            "This repo copies the branches of its remote over its own, and these have commits \
             that the remote does not have: {lost}. Push them first."
        ))));
    }
    git.work(&["fetch", "--all", "--progress"], say).map_err(cannot)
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
        let remote = key.strip_prefix("remote.")?.strip_suffix(".fetch")?.to_string();
        let (from, to) = text.trim_start_matches('+').split_once(':')?;
        let to = if to.starts_with("refs/") { to.to_string() } else { format!("{HEADS}{to}") };
        Some(Self { remote, force: text.starts_with('+'), from: from.to_string(), to })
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
fn overwritten(git: &Git, say: &dyn Fn(&str)) -> Result<BTreeSet<String>, Failed> {
    let find = ["config", "-z", "--get-regexp", r"^remote\..*\.fetch$"];
    // Without a rule, git ends with a failure.
    let rules = git.names(&find).unwrap_or_default();
    let rules = rules.iter().filter_map(|line| line.split_once('\n'));
    let mut rules = rules.filter_map(|(key, text)| Rule::read(key, text)).collect::<Vec<_>>();
    rules.retain(Rule::is_mirror);
    let mut lost = BTreeSet::new();
    if rules.is_empty() {
        return Ok(lost);
    }
    let list = git.read(&["for-each-ref", "--format=%(objectname) %(refname)"])?;
    let mut here = list.lines().filter_map(|line| line.split_once(' ')).collect::<Vec<_>>();
    // What navgator fetched itself is no work of anyone here.
    let theirs = ["refs/remotes/", "refs/navgator/pull/", "refs/navgator/followed/"];
    here.retain(|(_, name)| !theirs.iter().any(|start| name.starts_with(start)));

    for rule in &rules {
        let remote = rule.remote.as_str();
        say(&format!("Asking {remote} for its branches"));
        let list = git.read(&["ls-remote", remote])?;
        let there = list.lines().filter_map(|line| line.split_once('\t'));
        let there = there.map(|(id, name)| (name, id)).collect::<BTreeMap<_, _>>();
        let prunes = [format!("remote.{remote}.prune"), "fetch.prune".to_string()]
            .iter()
            .find_map(|key| git.line(&["config", "--type=bool", "--get", key]).ok())
            .is_some_and(|value| value == "true");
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
            let mut args = vec!["fetch", "--progress", "--refmap=", "--no-tags", "--no-prune"];
            args.extend(["--no-write-fetch-head", remote]);
            args.extend(part.iter().map(String::as_str));
            git.work(&args, say)?;
        }
        let wanted = get.iter().filter_map(|name| there.get(name.as_str()));
        let ids = wanted.chain(there.values()).take(MOST).copied().collect::<Vec<_>>();
        let has_own = |names: &[&str]| {
            let count = git.count(&[&["--ignore-missing"], names, &["--not"], &ids].concat());
            count.map(|count| count > 0)
        };
        for part in risky.chunks(PART) {
            // One question for all of them is enough most of the time.
            if has_own(part)? {
                for name in part {
                    if has_own(&[name])? {
                        lost.insert(name.strip_prefix(HEADS).unwrap_or(name).to_string());
                    }
                }
            }
        }
    }
    Ok(lost)
}
