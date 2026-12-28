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
    sync::atomic::{AtomicU64, Ordering},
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

/// In the name of a folder that is not finished. The list leaves them out.
pub const UNFINISHED: &str = ".navgator-new-";

/// Fill a hidden folder beside `path`, and give it its name at the end. So
/// there is a whole repo or none, also when the Mac loses its power.
fn fill(
    path: &Path,
    title: &str,
    work: impl FnOnce(&Path) -> Result<(), Failed>,
) -> Result<PathBuf, Problem> {
    let no = |cause: String| Problem::new(title).because(cause);
    let taken = || no(format!("{} is already there", paths::show(path)));
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(no(format!("{} is no name for it", paths::show(path))));
    };
    fs::create_dir_all(parent).map_err(|error| no(error.to_string()))?;
    let parent = paths::real(parent);
    clean_up(&parent);
    let path = parent.join(name);
    let new = Unfinished::beside(&path).map_err(|error| no(error.to_string()))?;
    work(&new.0).map_err(|failed| failed.so(title))?;
    if path.symlink_metadata().is_ok() {
        return Err(taken());
    }
    fs::rename(&new.0, &path).map_err(|error| match error.kind() {
        ErrorKind::DirectoryNotEmpty | ErrorKind::NotADirectory => taken(),
        _ => no(error.to_string()),
    })?;
    Ok(path)
}

/// A folder that goes with this value, unless it got another name.
struct Unfinished(PathBuf);

impl Unfinished {
    fn beside(path: &Path) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let (number, maker) = (NEXT.fetch_add(1, Ordering::Relaxed), std::process::id());
        let name = super::read::name(path);
        let new = path.with_file_name(format!(".{name}{UNFINISHED}{maker}-{number}"));
        fs::create_dir(&new)?;
        Ok(Self(new))
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        // What stays is hidden, and `clean_up` tries again.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Throw away what an earlier run could not finish. Only a folder with our
/// name counts, and only when the program that made it is gone.
fn clean_up(parent: &Path) {
    for entry in fs::read_dir(parent).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let maker = name.split_once(UNFINISHED);
        let maker = maker.and_then(|(_, rest)| rest.split_once('-')?.0.parse::<i32>().ok());
        let Some(maker) = maker.filter(|maker| *maker > 0 && name.starts_with('.')) else {
            continue;
        };
        // SAFETY: signal 0 only asks whether the process is there.
        let gone = unsafe { libc::kill(maker, 0) } != 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if gone {
            // What stays is hidden, and the next run tries again.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Git writes full paths between a repo and its worktrees. Correct them after
/// the folder got its name.
fn reconnect(path: &Path) -> Result<(), Problem> {
    let bare = path.join(".bare");
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    let trees = entries
        .map(|entry| entry.path())
        .filter(|path| path.join(".git").is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    if !bare.is_dir() || trees.is_empty() {
        return Ok(());
    }
    let mut args = vec!["worktree", "repair"];
    args.extend(trees.iter().map(String::as_str));
    let title = format!("The worktrees in {} need a repair", paths::show(path));
    let fixed = Git::at(&bare).read(&args);
    fixed.map(|_| ()).map_err(|failed| failed.so(title))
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
    let made = fill(&path, &title, |path| {
        let git = Git::at(path).until(cancel);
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
        let Some(branch) = default_branch(&git)? else {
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
    reconnect(&made)?;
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
    let made = fill(&path, "Cannot make the repo", |path| {
        let git = Git::at(path);
        let branch = first_branch(&git);
        if layout(settings, values) == NewLayout::Clone {
            return git.read(&["init", "-b", &branch]).map(|_| ());
        }
        git.read(&["init", "--bare", "-b", &branch, ".bare"])?;
        let bare = path.join(".bare");
        first_worktree(&Git::at(&bare), &branch, say)
    })?;
    reconnect(&made)?;
    finish(&made, format!("Made {}", paths::show(&made)))
}

/// The branch to start with after a fetch. An empty repo has none.
fn default_branch(git: &Git) -> Result<Option<String>, Failed> {
    let list = git.read(&[
        "for-each-ref",
        "--format=%(refname)",
        "refs/remotes/origin/",
    ])?;
    let names = list
        .lines()
        .filter_map(|name| name.strip_prefix("refs/remotes/origin/"))
        .filter(|name| *name != "HEAD")
        .collect::<Vec<_>>();
    if names.is_empty() {
        return Ok(None);
    }
    let asked = git.read(&["remote", "set-head", "origin", "--auto"]);
    let failed = asked.err();
    if let Some(failed) = failed.clone().filter(|failed| failed.cancelled) {
        return Err(failed);
    }
    // Without an answer, the fetch can have said it already.
    let head = git.read(&["symbolic-ref", "refs/remotes/origin/HEAD"]);
    let head = head.unwrap_or_default();
    let head = head.trim().strip_prefix("refs/remotes/origin/");
    let usual = [head, Some("main"), Some("master")];
    let found = usual
        .into_iter()
        .flatten()
        .find(|name| names.contains(name));
    match (found, failed) {
        (Some(name), _) => Ok(Some(name.to_string())),
        // The remote answered, and it has no default branch.
        (None, Some(failed))
            if names.len() > 1 && !failed.cause.contains("determine remote HEAD") =>
        {
            Err(failed)
        }
        (None, _) => Ok(Some(names[0].to_string())),
    }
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
            assert_eq!(desk.git_in(&files, &["status", "--porcelain"]), "");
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
    fn a_connection_that_breaks_after_the_download_makes_no_empty_clone() {
        let desk = Desk::new();
        let origin = desk.origin("acorn/tidepool");
        let from = origin.to_str().expect("text");
        let bare = desk.path("bare");
        desk.git(".", &["init", "-q", "--bare", "bare"]);
        desk.git_in(&bare, &["remote", "add", "origin", from]);
        let git = Git::at(&bare);
        assert_eq!(default_branch(&git), Ok(None), "nothing is there");
        desk.git_in(&bare, &["fetch", "-q", "origin"]);
        let main = Ok(Some("main".to_string()));
        assert_eq!(default_branch(&git), main);
        fs::remove_dir_all(&origin).expect("offline");
        assert_eq!(default_branch(&git), main, "the fetch said it");
        desk.git_in(&bare, &["remote", "set-head", "origin", "--delete"]);
        assert_eq!(default_branch(&git), main, "the usual name");
        let drop = |name: &str| {
            let name = format!("refs/remotes/origin/{name}");
            desk.git_in(&bare, &["update-ref", "-d", &name]);
        };
        let copy = [
            "update-ref",
            "refs/remotes/origin/tide",
            "refs/remotes/origin/main",
        ];
        desk.git_in(&bare, &copy);
        drop("main");
        assert!(default_branch(&git).is_err(), "nobody can say which");
        drop("feat/reef");
        assert_eq!(default_branch(&git), Ok(Some("tide".to_string())));
    }

    /// The server works, but its HEAD names a branch that is not there.
    #[test]
    fn a_remote_without_a_default_branch_can_be_cloned() {
        let desk = Desk::new();
        let origin = desk.origin("acorn/tidepool");
        desk.git_in(&origin, &["branch", "-m", "main", "tide"]);
        desk.git_in(&origin, &["symbolic-ref", "HEAD", "refs/heads/nowhere"]);
        let values = values(&[
            ("url", origin.to_str().expect("text")),
            ("inside", desk.path("code").to_str().expect("text")),
            ("layout", "bare"),
        ]);
        let usual = Settings::default();
        clone(&usual, None, &values, &Cancel::default(), &|_| {}).expect("a clone");
        assert!(desk.path("code/tidepool/feat-reef/README.md").exists());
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
            let left = fs::read_dir(&inside).expect("a folder").count();
            assert_eq!(left, 0, "{layout}");
        }
    }

    #[test]
    fn what_an_earlier_run_left_goes_and_a_running_one_stays() {
        let desk = Desk::new();
        let origin = desk.origin("acorn/tidepool");
        let inside = desk.path("code");
        // A process that ended.
        let mut child = std::process::Command::new("true").spawn().expect("it runs");
        child.wait().expect("it ended");
        let left = |pid: u32| inside.join(format!(".tidepool{UNFINISHED}{pid}-x"));
        let (old, busy) = (left(child.id()), left(std::process::id()));
        let other = inside.join(".tidepool-1-x");
        for folder in [&old, &busy, &other] {
            fs::create_dir_all(folder.join(".git")).expect("a folder");
        }
        let values = values(&[
            ("url", origin.to_str().expect("text")),
            ("inside", inside.to_str().expect("text")),
        ]);
        let heard = std::cell::RefCell::new(Vec::new());
        let say = |_: &str| {
            // While it works, nothing has the name yet.
            heard.borrow_mut().push(inside.join("tidepool").exists());
        };
        let usual = Settings::default();
        clone(&usual, None, &values, &Cancel::default(), &say).expect("a clone");
        assert!(heard.borrow().iter().all(|there| !there));
        assert!(inside.join("tidepool/README.md").exists());
        assert!(!old.exists() && busy.exists() && other.exists());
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
