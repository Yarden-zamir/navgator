//! Gets commits from the remotes, and never at the price of those here.

use super::{
    read::Repo,
    run::{Failed, Git},
};
use navgator_core::{plugin::Cancel, problem::Problem};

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
        let lost = lost.join(", ");
        return Err(cannot(Failed::from(format!(
            "This repo copies the branches of its remote over its own, and these have commits \
             that the remote does not have: {lost}. Push them first."
        ))));
    }
    git.work(&["fetch", "--all", "--progress"], say).map_err(cannot)
}

/// The branches that a fetch would move or delete although they have commits
/// that the remotes do not have.
fn overwritten(git: &Git, say: &dyn Fn(&str)) -> Result<Vec<String>, Failed> {
    // Without a rule, git ends with a failure.
    let rules = git.read(&["config", "--get-regexp", r"^remote\..*\.fetch$"]).unwrap_or_default();
    // Such as `+refs/heads/*:refs/remotes/origin/*`. Only a mirror has others.
    let usual = ["refs/remotes/", "refs/tags/"];
    let is_usual = |to: &str| usual.iter().any(|start| to.starts_with(start));
    if rules.lines().all(|rule| rule.rsplit_once(':').is_none_or(|(_, to)| is_usual(to))) {
        return Ok(Vec::new());
    }
    // It gets the commits to compare with, and moves nothing.
    let news = ["fetch", "--all", "--progress", "--dry-run", "--porcelain", "--verbose"];
    let news = git.long(&news, say)?;
    // A sign, the commit here, the one there, and the name here.
    let news = news.lines().filter_map(|line| {
        let (sign, rest) = line.split_at_checked(2)?;
        let (here, rest) = rest.split_once(' ')?;
        Some((sign, here, rest.split_once(' ')?))
    });
    let news = news.collect::<Vec<_>>();
    let there = news.iter().filter(|(sign, ..)| *sign != "- ");
    let there = there.map(|(_, _, (id, _))| format!("\n^{id}")).collect::<String>();
    // What navgator fetched itself is no work of anyone here.
    let theirs = ["refs/remotes/", "refs/navgator/pull/", "refs/navgator/followed/"];
    let mut lost = Vec::new();
    for (sign, here, (_, name)) in news {
        let goes = ["+ ", "- ", "t "].contains(&sign);
        if goes && !theirs.iter().any(|start| name.starts_with(start)) {
            let own = ["rev-list", "--max-count=1", "--ignore-missing", "--stdin"];
            if !git.given(&format!("{here}{there}")).read(&own)?.is_empty() {
                lost.push(name.strip_prefix("refs/heads/").unwrap_or(name).to_string());
            }
        }
    }
    Ok(lost)
}
