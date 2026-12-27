//! What the text in the branch field means.

use super::{read::Repo, remote::Remote, run::Git};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    /// It exists here.
    Local(String),
    /// It exists on a remote.
    Remote { remote: String, branch: String },
    /// A pull request, by its number.
    Pull { remote: String, number: u64 },
    /// Nobody has it yet.
    New(String),
}

impl Want {
    /// Reads only files, so it can run for each key press. The error is for
    /// the field.
    pub fn read(repo: &Repo, text: &str) -> Result<Self, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Name a branch, or a pull request such as #12".to_string());
        }
        let remote = || repo.remote_name().map(str::to_string);
        // Someone can call a branch `pr/12` too.
        let is_branch = || {
            repo.has_ref(&format!("refs/heads/{text}"))
                || repo
                    .remote_names()
                    .any(|remote| repo.has_ref(&format!("refs/remotes/{remote}/{text}")))
        };
        let number = pull_number(text).filter(|_| !text.starts_with("pr/") || !is_branch());
        if let Some(number) = number {
            let remote = remote().ok_or("This repo has no remote, so it has no pull requests")?;
            if let Some((theirs, ours)) = Remote::parse(text).zip(repo.remote()) {
                let theirs = theirs.same_as();
                if !theirs.starts_with(&format!("{}/", ours.same_as())) {
                    return Err(format!("That pull request is not of {}", ours.path));
                }
            }
            return Ok(Self::Pull { remote, number });
        }
        // The page of a branch.
        let text = match (text.starts_with("https://"), text.split_once("/tree/")) {
            (true, Some((_, branch))) => branch,
            _ => text,
        };
        // People write a title, git wants a name.
        let branch = text.split_whitespace().collect::<Vec<_>>().join("-");
        check(&branch)?;
        let here = |branch: &str| repo.find_branch("refs/heads/", branch);
        let there = |remote: &str, branch: &str| {
            repo.find_branch(&format!("refs/remotes/{remote}/"), branch)
        };
        if let Some(branch) = here(&branch) {
            return Ok(Self::Local(branch));
        }
        if let Some((remote, rest)) = branch.split_once('/') {
            if repo.remote_names().any(|name| name == remote) {
                // `origin/x` always means the one there.
                return Ok(match here(rest) {
                    Some(branch) => Self::Local(branch),
                    None => Self::Remote {
                        remote: remote.to_string(),
                        branch: there(remote, rest).unwrap_or_else(|| rest.to_string()),
                    },
                });
            }
        }
        let mut names = Vec::from_iter(repo.remote_name());
        names.extend(repo.remote_names());
        let found = names
            .iter()
            .find_map(|remote| Some((remote.to_string(), there(remote, &branch)?)));
        Ok(match found {
            Some((remote, branch)) => Self::Remote { remote, branch },
            None => Self::New(branch),
        })
    }

    /// The branch here.
    pub fn branch(&self) -> String {
        match self {
            Self::Local(branch) | Self::New(branch) | Self::Remote { branch, .. } => branch.clone(),
            Self::Pull { number, .. } => format!("pr-{number}"),
        }
    }

    /// A new name can be a branch that someone pushed a minute ago. Making
    /// another one with the same name would end in a mess at the first push.
    pub fn ask_the_remote(self, repo: &Repo, git: &Git) -> Self {
        let Self::New(branch) = &self else {
            return self;
        };
        let Some(remote) = repo.remote_name() else {
            return self;
        };
        let name = format!("refs/heads/{branch}");
        match git.read(&["ls-remote", "--heads", remote, &name]) {
            Ok(found) if found.contains(&name) => Self::Remote {
                remote: remote.to_string(),
                branch: branch.clone(),
            },
            // Without a network, what this disk knows has to do.
            _ => self,
        }
    }
}

/// `#12`, `pr/12`, or the page of a pull or merge request.
fn pull_number(text: &str) -> Option<u64> {
    let number = |text: &str| text.parse().ok();
    if let Some(rest) = text.strip_prefix('#').or_else(|| text.strip_prefix("pr/")) {
        return number(rest);
    }
    if !text.starts_with("https://") {
        return None;
    }
    let (_, rest) = text
        .split_once("/pull/")
        .or_else(|| text.split_once("/merge_requests/"))?;
    number(rest.split(['/', '?', '#']).next()?)
}

/// The rules of `git check-ref-format`.
fn check(branch: &str) -> Result<(), String> {
    let bad = |what: &str| Err(format!("A branch name cannot {what}"));
    if let Some(ch) = branch
        .chars()
        .find(|ch| ch.is_control() || "~^:?*[\\".contains(*ch))
    {
        return bad(&format!("have {ch:?}"));
    }
    if branch.starts_with('-') {
        return bad("start with a dash");
    }
    if branch.contains("..") || branch.contains("@{") || branch == "@" {
        return bad("have \"..\" or \"@{\"");
    }
    if branch.ends_with('.') || branch.ends_with('/') {
        return bad("end with a dot or a slash");
    }
    for part in branch.split('/') {
        if part.is_empty()
            || part.starts_with('.')
            || Path::new(part).extension() == Some("lock".as_ref())
        {
            return bad("have an empty part, a part that starts with a dot, or \".lock\"");
        }
    }
    if branch == "HEAD" {
        return bad("be HEAD");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{super::fixture::Desk, *};

    #[test]
    fn a_text_means_what_a_person_means() {
        let desk = Desk::new();
        for path in [
            desk.clone_of("acorn/tidepool"),
            desk.container_of("acorn/lantern"),
        ] {
            let repo = Repo::around(&path).expect("readable").expect("a repo");
            let page = repo.remote().expect("a remote").page().expect("a page");
            let read = |text: &str| Want::read(&repo, text);
            let reef = Want::Remote {
                remote: "origin".to_string(),
                branch: "feat/reef".to_string(),
            };
            assert_eq!(read(" main "), Ok(Want::Local("main".to_string())));
            assert_eq!(read("origin/main"), Ok(Want::Local("main".to_string())));
            assert_eq!(read("feat/reef").as_ref(), Ok(&reef));
            assert_eq!(read("origin/feat/reef").as_ref(), Ok(&reef));
            assert_eq!(read(&format!("{page}/tree/feat/reef")), Ok(reef));
            assert_eq!(
                read("fix the tide"),
                Ok(Want::New("fix-the-tide".to_string()))
            );
            for text in ["#7", "pr/7", &format!("{page}/pull/7/files")] {
                assert_eq!(read(text).expect(text).branch(), "pr-7");
            }
            let other = read("https://github.com/ferry/islands/pull/7");
            assert!(other.expect_err("not here").contains("is not of acorn/"));
            for text in [
                "", "a..b", "-x", "a/", "a//b", "x.lock", "a:b", ".a", "HEAD",
            ] {
                assert!(read(text).is_err(), "{text}");
            }
        }
    }

    #[test]
    fn a_new_name_can_be_there_already() {
        let desk = Desk::new();
        let clone = desk.clone_of("acorn/tidepool");
        let origin = desk.origin("acorn/tidepool");
        desk.git_in(&origin, &["branch", "fresh", "main"]);
        let repo = Repo::around(&clone).expect("readable").expect("a repo");
        let git = Git::at(&repo.common);
        let want = Want::read(&repo, "fresh").expect("valid");
        assert_eq!(want, Want::New("fresh".to_string()));
        let want = want.ask_the_remote(&repo, &git);
        assert!(matches!(want, Want::Remote { .. }), "{want:?}");
        let new = Want::New("fres".to_string());
        assert_eq!(new.clone().ask_the_remote(&repo, &git), new);
    }
}
