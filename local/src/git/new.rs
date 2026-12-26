//! Repos that are new on this disk.

use super::{
    place::{NewLayout, Settings},
    read::Repo,
    remote::Remote,
    run::{Failed, Git},
    worktree::done,
};
use crate::files::paths;
use navgator_core::{
    item::Item,
    plugin::{Cancel, Outcome, Values},
    problem::Problem,
};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// The address that git gets, and the owner and name in it.
struct Address {
    url: String,
    owner: Option<String>,
    name: String,
}

impl Address {
    /// `acorn/tidepool` is on GitHub; everything else is what git takes.
    fn read(text: &str) -> Result<Self, String> {
        let text = text.trim().trim_end_matches('/');
        if text.is_empty() {
            return Err("Give an address, or owner/name on GitHub".to_string());
        }
        if text.starts_with('-') {
            return Err("An address cannot start with a dash".to_string());
        }
        let is_name = |part: &str| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "-_.".contains(ch))
        };
        let short = text
            .split_once('/')
            .filter(|(owner, name)| is_name(owner) && is_name(name) && !owner.starts_with('.'));
        let url = match short {
            Some((owner, name)) => format!("https://github.com/{owner}/{name}"),
            None => match paths::full(text) {
                Some(path) => path.to_string_lossy().into_owned(),
                None => text.to_string(),
            },
        };
        if let Some(remote) = Remote::parse(&url) {
            // The page of a file or a pull request leads to its repo.
            let mut parts = remote.path.split('/');
            let (owner, name) = (parts.next(), parts.next());
            if let (true, Some(owner), Some(name)) = (remote.host == "github.com", owner, name) {
                let deeper = parts.next().is_some();
                return Ok(Self {
                    url: if deeper {
                        format!("https://github.com/{owner}/{name}")
                    } else {
                        url
                    },
                    owner: Some(owner.to_string()),
                    name: name.to_string(),
                });
            }
            return Ok(Self {
                owner: remote.owner().map(str::to_string),
                name: remote.name().to_string(),
                url,
            });
        }
        let name = url.rsplit('/').next().unwrap_or_default();
        let name = name.trim_end_matches(".git").to_string();
        if !url.starts_with('/') && !url.starts_with("file://") || name.is_empty() {
            return Err("This is no address of a repo".to_string());
        }
        Ok(Self {
            url,
            owner: None,
            name,
        })
    }
}

/// The folder that a form leads to. An error names its field.
pub fn target(
    settings: &Settings,
    near: Option<&Item>,
    action: &str,
    values: &Values,
) -> Result<PathBuf, (&'static str, String)> {
    let text = |key: &str| values.get(key).map_or("", |value| value.trim());
    let (owner, name) = if action == "clone" {
        let address = Address::read(text("url")).map_err(|wrong| ("url", wrong))?;
        (address.owner, address.name)
    } else {
        let name = text("name");
        if name.is_empty() {
            return Err(("name", "Give it a name".to_string()));
        }
        if name.contains(['/', ':']) || name.starts_with('.') && name != ".github" {
            return Err((
                "name",
                "A name has no slash and starts with no dot".to_string(),
            ));
        }
        (None, name.to_string())
    };
    let path = match text("inside") {
        "" => settings.repo(near, owner.as_deref(), &name),
        inside => Some(
            paths::full(inside)
                .ok_or(("inside", "Start with / or ~/".to_string()))?
                .join(&name),
        ),
    };
    let path = path.ok_or(("inside", "Say which folder it goes into".to_string()))?;
    if path.symlink_metadata().is_ok() {
        let wrong = format!("{} is already there", paths::show(&path));
        return Err((if action == "clone" { "url" } else { "name" }, wrong));
    }
    Ok(path)
}

fn layout(settings: &Settings, values: &Values) -> NewLayout {
    match values.get("layout").map(String::as_str) {
        Some("bare") => NewLayout::Bare,
        Some("clone") => NewLayout::Clone,
        _ => settings.layout,
    }
}

/// Make the folder of a new repo and fill it. When that fails, the folder
/// goes again: it was not there before, so nothing else is in it.
fn fill(
    path: &Path,
    title: &str,
    work: impl FnOnce() -> Result<(), Failed>,
) -> Result<PathBuf, Problem> {
    let no = |cause: String| Problem::new(title).because(cause);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| no(error.to_string()))?;
    }
    fs::create_dir(path).map_err(|error| {
        no(if error.kind() == ErrorKind::AlreadyExists {
            format!("{} is already there", paths::show(path))
        } else {
            error.to_string()
        })
    })?;
    let path = paths::real(path);
    match work() {
        Ok(()) => Ok(path),
        Err(failed) => {
            let problem = failed.so(title);
            Err(match fs::remove_dir_all(&path) {
                Ok(()) => problem,
                Err(error) => {
                    let cause = problem.cause.clone().unwrap_or_default();
                    let left = paths::show(&path);
                    problem.because(format!("{cause}\nWhat is left is in {left}: {error}"))
                }
            })
        }
    }
}

pub fn clone(
    settings: &Settings,
    near: Option<&Item>,
    values: &Values,
    cancel: &Cancel,
    say: &dyn Fn(&str),
) -> Result<Outcome, Problem> {
    let no = |(_, wrong): (&str, String)| Problem::new("Nothing cloned").because(wrong);
    let path = target(settings, near, "clone", values).map_err(no)?;
    let url = values.get("url").map_or("", String::as_str);
    let address = Address::read(url).map_err(|wrong| no(("url", wrong)))?;
    let title = format!("Cannot clone {}", address.name);
    say(&format!("Cloning into {}", paths::show(&path)));
    let url = address.url.as_str();
    let made = fill(&path, &title, || {
        let git = Git::at(&path).until(cancel);
        if layout(settings, values) == NewLayout::Clone {
            return git
                .work(&["clone", "--progress", "--", url, "."], say)
                .map(|_| ());
        }
        git.read(&["init", "--bare", ".bare"])?;
        let bare = path.join(".bare");
        let git = Git::at(&bare).until(cancel);
        git.read(&["remote", "add", "--", "origin", url])?;
        git.work(&["fetch", "--progress", "origin"], say)?;
        // Asks the remote for its default branch. An empty repo has none.
        let known = git
            .read(&["remote", "set-head", "origin", "--auto"])
            .is_ok();
        let head = git.read(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]);
        let Some(branch) = head
            .ok()
            .filter(|_| known)
            .and_then(|name| Some(name.trim().strip_prefix("origin/")?.to_string()))
        else {
            return first_worktree(&git, &first_branch(&git), say);
        };
        git.read(&["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")])?;
        let folder = format!("../{}", branch.replace('/', "-"));
        let start = format!("origin/{branch}");
        let args = [
            "worktree", "add", "--track", "-b", &branch, "--", &folder, &start,
        ];
        git.work(&args, say).map(|_| ())
    })?;
    finish(&made, format!("Cloned into {}", paths::show(&made)))
}

pub fn create(
    settings: &Settings,
    near: Option<&Item>,
    values: &Values,
    say: &dyn Fn(&str),
) -> Result<Outcome, Problem> {
    let no = |(_, wrong): (&str, String)| Problem::new("No new repo").because(wrong);
    let path = target(settings, near, "new", values).map_err(no)?;
    say(&format!("Making {}", paths::show(&path)));
    let made = fill(&path, "Cannot make the repo", || {
        let git = Git::at(&path);
        let branch = first_branch(&git);
        if layout(settings, values) == NewLayout::Clone {
            return git.read(&["init", "-b", &branch]).map(|_| ());
        }
        git.read(&["init", "--bare", "-b", &branch, ".bare"])?;
        let bare = path.join(".bare");
        first_worktree(&Git::at(&bare), &branch, say)
    })?;
    finish(&made, format!("Made {}", paths::show(&made)))
}

/// What the user calls the first branch.
fn first_branch(git: &Git) -> String {
    let name = git
        .read(&["config", "init.defaultBranch"])
        .unwrap_or_default();
    match name.trim() {
        "" => "main".to_string(),
        name => name.to_string(),
    }
}

/// A worktree without a commit, so that work can start.
fn first_worktree(git: &Git, branch: &str, say: &dyn Fn(&str)) -> Result<(), Failed> {
    git.read(&["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")])?;
    let folder = format!("../{}", branch.replace('/', "-"));
    let args = ["worktree", "add", "--orphan", "-b", branch, "--", &folder];
    git.work(&args, say).map(|_| ())
}

fn finish(path: &Path, say: String) -> Result<Outcome, Problem> {
    let repo = Repo::around(path).ok().flatten();
    let repo = repo.ok_or_else(|| {
        Problem::new("Git said yes, but there is no repo").because(paths::show(path))
    })?;
    Ok(done(&repo, path, say))
}

#[cfg(test)]
mod tests {
    use super::{super::fixture::Desk, *};

    fn values(pairs: &[(&str, &str)]) -> Values {
        let pairs = pairs.iter();
        pairs
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn an_address_can_be_short_or_a_page() {
        for (text, url, owner) in [
            (
                "acorn/tidepool",
                "https://github.com/acorn/tidepool",
                Some("acorn"),
            ),
            (
                "https://github.com/acorn/tidepool/pull/7",
                "https://github.com/acorn/tidepool",
                Some("acorn"),
            ),
            (
                "git@github.com:acorn/tidepool.git",
                "git@github.com:acorn/tidepool.git",
                Some("acorn"),
            ),
            ("/srv/tidepool.git", "/srv/tidepool.git", None),
            (
                "https://gitlab.com/a/b/tidepool",
                "https://gitlab.com/a/b/tidepool",
                Some("a/b"),
            ),
        ] {
            let address = Address::read(text).expect(text);
            assert_eq!(
                (address.url.as_str(), address.owner.as_deref()),
                (url, owner)
            );
            assert_eq!(address.name, "tidepool", "{text}");
        }
        for text in ["", "tidepool", "--upload-pack=x", "a b"] {
            assert!(Address::read(text).is_err(), "{text}");
        }
    }

    #[test]
    fn clones_come_in_both_layouts() {
        let desk = Desk::new();
        let origin = desk.origin("acorn/tidepool");
        let inside = desk.path("code");
        for (layout, checkout) in [("clone", "."), ("bare", "main")] {
            let inside = inside.join(layout);
            let values = values(&[
                ("url", origin.to_str().expect("text")),
                ("inside", inside.to_str().expect("text")),
                ("layout", layout),
            ]);
            let settings = Settings::default();
            let cancel = Cancel::default();
            let outcome = clone(&settings, None, &values, &cancel, &|_| {}).expect("a clone");
            let path = inside.join("tidepool");
            assert_eq!(outcome.changed, [path.to_string_lossy()]);
            let files = path.join(checkout);
            assert!(files.join("README.md").is_file(), "{layout}");
            let repo = Repo::around(&path).expect("readable").expect("a repo");
            assert_eq!(repo.default_branch().as_deref(), Some("main"));
            assert_eq!(repo.upstream("main"), Some(("origin", "main")));
            assert_eq!(repo.refs("refs/heads/"), ["refs/heads/main"]);
            assert!(repo.has_ref("refs/remotes/origin/feat/reef"));
            let again = clone(&settings, None, &values, &cancel, &|_| {});
            assert!(again
                .expect_err("it is there")
                .to_string()
                .contains("already"));
            assert!(files.join("README.md").is_file(), "it is untouched");
        }
    }

    #[test]
    fn a_failed_clone_leaves_nothing() {
        let desk = Desk::new();
        let missing = desk.path("missing");
        let inside = desk.path("code");
        for layout in ["clone", "bare"] {
            let values = values(&[
                ("url", missing.to_str().expect("text")),
                ("inside", inside.to_str().expect("text")),
                ("layout", layout),
            ]);
            let result = clone(
                &Settings::default(),
                None,
                &values,
                &Cancel::default(),
                &|_| {},
            );
            assert!(result.expect_err("no repo").cause.is_some());
            assert!(!inside.join("missing").exists(), "{layout}");
        }
    }

    #[test]
    fn a_new_repo_is_ready_for_the_first_commit() {
        let desk = Desk::new();
        for (layout, checkout) in [("clone", "."), ("bare", "main")] {
            let inside = desk.path(layout);
            let values = values(&[
                ("name", "kettle"),
                ("inside", inside.to_str().expect("text")),
                ("layout", layout),
            ]);
            create(&Settings::default(), None, &values, &|_| {}).expect("a repo");
            let files = inside.join("kettle").join(checkout);
            desk.commit(&files, "first");
            assert_eq!(desk.git_in(&files, &["branch", "--show-current"]), "main");
        }
        let nowhere = create(
            &Settings::default(),
            None,
            &values(&[("name", "x")]),
            &|_| {},
        );
        assert!(nowhere.is_err());
    }
}
