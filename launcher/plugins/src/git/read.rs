//! What the files of git say about a repo.
//!
//! Starting a program takes longer than reading ten files, so a scan reads.
//! Only a repo with the "reftable" storage, which has no such files, asks git.

use super::{remote::Remote, run::Git};
use crate::paths;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

/// A file that names something, such as HEAD. A stranger can have made it, and an
/// unpacked archive can have a pipe in its place.
const SMALL: u64 = 1 << 20;
/// One that grows with the repo: its config, its refs and the log of a branch.
pub(super) const LARGE: u64 = 256 << 20;

/// What people call the default branch.
const USUAL: [&str; 3] = ["main", "master", "trunk"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// A folder with files and a `.git`.
    Clone,
    /// A folder with `.bare` and a folder for each worktree.
    Container,
    /// The git folder itself, without files of its own.
    Bare,
}

#[derive(Clone, Debug)]
pub struct Repo {
    /// The folder that people mean when they name the repo.
    pub root: PathBuf,
    /// The git folder that all worktrees share.
    pub common: PathBuf,
    pub layout: Layout,
    config: Config,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    Branch(String),
    Detached(String),
}

impl Head {
    /// `false` when nobody could read it.
    pub fn is_known(&self) -> bool {
        match self {
            Self::Branch(_) => true,
            // Zeros stand for no commit.
            Self::Detached(id) => {
                id.len() >= 40
                    && id.chars().all(|ch| ch.is_ascii_hexdigit())
                    && id.chars().any(|ch| ch != '0')
            }
        }
    }

    pub fn branch(&self) -> Option<&str> {
        match self {
            Self::Branch(branch) => Some(branch),
            Self::Detached(_) => None,
        }
    }
}

/// A folder with files of a repo.
#[derive(Clone, Debug)]
pub struct Checkout {
    pub path: PathBuf,
    /// The git folder of this checkout alone.
    pub gitdir: PathBuf,
    /// Made by `git worktree add`; the others belong to the repo itself.
    pub linked: bool,
    pub head: Head,
    /// Why nobody may remove it. Can be empty.
    pub locked: Option<String>,
}

/// A worktree whose folder was deleted. Git still has its HEAD, its log and
/// what was staged.
#[derive(Debug)]
pub struct Lost {
    pub folder: PathBuf,
    pub gitdir: PathBuf,
}

#[derive(Debug)]
pub enum Found {
    Repo(Repo),
    /// A worktree, and the repo that it belongs to.
    Worktree(Repo),
    Nothing,
}

/// What `folder` itself is. A folder inside a checkout is nothing.
pub fn look(folder: &Path) -> io::Result<Found> {
    let dot = folder.join(".git");
    match paths::text(&dot, SMALL) {
        Ok(text) => {
            if let Some(found) = follow(folder, &text)? {
                return Ok(found);
            }
        }
        Err(error) if error.kind() == ErrorKind::IsADirectory => {
            if dot.join("HEAD").exists() {
                return Repo::open(folder.to_path_buf(), dot, Layout::Clone).map(Found::Repo);
            }
        }
        Err(error) if error.kind() == ErrorKind::PermissionDenied => return Err(error),
        // Not there, or not text.
        Err(_) => {}
    }
    let bare = folder.join(".bare");
    if is_git_folder(&bare) {
        return Repo::open(folder.to_path_buf(), bare, Layout::Container).map(Found::Repo);
    }
    if is_git_folder(folder) {
        let folder = folder.to_path_buf();
        return Repo::open(folder.clone(), folder, Layout::Bare).map(Found::Repo);
    }
    Ok(Found::Nothing)
}

/// `.git` is a file that names the real git folder.
fn follow(folder: &Path, text: &str) -> io::Result<Option<Found>> {
    let Some(target) = pointer(folder, text) else {
        return Ok(None);
    };
    if let Ok(common) = paths::text(&target.join("commondir"), SMALL) {
        let Ok(common) = target.join(common.trim_end()).canonicalize() else {
            return Ok(None);
        };
        return Repo::of(&common).map(|repo| Some(Found::Worktree(repo)));
    }
    if !is_git_folder(&target) {
        // The repo is gone or somewhere else.
        return Ok(None);
    }
    // A submodule, or a git folder kept apart, is a clone like any other.
    let layout = if target == folder.join(".bare") { Layout::Container } else { Layout::Clone };
    Repo::open(folder.to_path_buf(), target, layout).map(|repo| Some(Found::Repo(repo)))
}

fn pointer(folder: &Path, text: &str) -> Option<PathBuf> {
    let target = folder.join(text.strip_prefix("gitdir:")?.trim());
    target.canonicalize().ok()
}

fn is_git_folder(path: &Path) -> bool {
    path.join("HEAD").is_file() && path.join("objects").is_dir()
}

impl Repo {
    fn open(root: PathBuf, common: PathBuf, layout: Layout) -> io::Result<Self> {
        let config = match paths::read(&common.join("config"), LARGE) {
            Ok(text) => Config::parse(&String::from_utf8_lossy(&text)),
            Err(error) if error.kind() == ErrorKind::NotFound => Config::default(),
            Err(error) => return Err(error),
        };
        Ok(Self { root, common, layout, config })
    }

    /// The repo with this shared git folder.
    pub fn of(common: &Path) -> io::Result<Self> {
        let parent = common.parent().unwrap_or(common);
        let (root, layout) = match common.file_name().and_then(|name| name.to_str()) {
            Some(".git") => (parent, Layout::Clone),
            Some(".bare") => (parent, Layout::Container),
            _ => (common, Layout::Bare),
        };
        let mut repo = Self::open(root.to_path_buf(), common.to_path_buf(), layout)?;
        // A submodule says where its files are.
        if let Some(files) = repo.config.get("core", "", "worktree") {
            if let Ok(files) = common.join(files).canonicalize() {
                (repo.root, repo.layout) = (files, Layout::Clone);
            }
        }
        Ok(repo)
    }

    /// The repo that has `path` as its folder, its git folder or a worktree,
    /// or that has `path` somewhere inside.
    pub fn around(path: &Path) -> io::Result<Option<Self>> {
        for folder in path.ancestors() {
            if let Found::Repo(repo) | Found::Worktree(repo) = look(folder)? {
                // `x/.bare` is a git folder too, but `x` is the repo.
                return if repo.layout == Layout::Bare {
                    Self::of(&repo.common).map(Some)
                } else {
                    Ok(Some(repo))
                };
            }
        }
        Ok(None)
    }

    pub fn name(&self) -> String {
        name(&self.root).trim_end_matches(".git").to_string()
    }

    // ---------------------------------------------------------- checkouts

    /// The checkout in the folder of the repo itself.
    pub fn own(&self) -> Option<Checkout> {
        (self.layout == Layout::Clone).then(|| Checkout {
            path: self.root.clone(),
            gitdir: self.common.clone(),
            linked: false,
            head: self.head(&self.common, &self.root),
            locked: None,
        })
    }

    /// The worktrees, wherever they are on this disk, and those that can be
    /// forgotten. One whose disk is away, that someone locked, that nobody lets
    /// us read, or whose HEAD says nothing is in neither: it can come back, or
    /// would take commits with it.
    pub fn linked(&self) -> io::Result<(Vec<Checkout>, Vec<Lost>)> {
        let (mut found, mut lost) = (Vec::new(), Vec::new());
        for (gitdir, dot) in self.trees()? {
            let Some(folder) = dot.parent() else {
                continue;
            };
            // Another worktree can have taken the folder since.
            let points_back = match paths::text(&dot, SMALL) {
                Ok(text) => {
                    let target = text.strip_prefix("gitdir:").map(str::trim);
                    target.is_some_and(|target| {
                        Path::new(target) == gitdir
                            || pointer(folder, &text) == gitdir.canonicalize().ok()
                    })
                }
                Err(error) if error.kind() == ErrorKind::PermissionDenied => continue,
                Err(_) => false,
            };
            let locked = gitdir.join("locked");
            if let (true, Ok(path)) = (points_back, folder.canonicalize()) {
                let locked = match paths::text(&locked, SMALL) {
                    Err(error) if error.kind() == ErrorKind::NotFound => None,
                    // Locked, for a reason that nobody can read.
                    reason => Some(reason.unwrap_or_default()),
                };
                let head = self.head(&gitdir, &path);
                found.push(Checkout { path, gitdir, linked: true, head, locked });
            } else if !locked.exists()
                && folder.parent().is_some_and(Path::exists)
                // What it was on can be nowhere else.
                && self.head(&gitdir, &gitdir).is_known()
            {
                lost.push(Lost { folder: folder.to_path_buf(), gitdir });
            }
        }
        found.sort_by(|left, right| left.path.cmp(&right.path));
        Ok((found, lost))
    }

    /// The git folder of each worktree, and the `.git` file that it names.
    fn trees(&self) -> io::Result<Vec<(PathBuf, PathBuf)>> {
        let named = |gitdir: PathBuf| {
            // Without this file, git knows no worktree here either.
            let text = paths::text(&gitdir.join("gitdir"), SMALL).ok()?;
            let dot = gitdir.join(text.trim_end_matches('\n'));
            Some((gitdir, dot))
        };
        Ok(entries(&self.common.join("worktrees"))?.into_iter().filter_map(named).collect())
    }

    /// The folder of a checkout that has the branch, or goes back to it after
    /// a rebase or a bisect. It can be away with its disk: what git keeps about
    /// it here still counts on the branch as it is.
    pub fn holder(&self, branch: &str) -> io::Result<Option<PathBuf>> {
        let mut all = Vec::from_iter(self.own().map(|own| (own.gitdir, own.path)));
        all.extend(self.trees()?.into_iter().map(|(gitdir, dot)| {
            let folder = dot.parent().unwrap_or(&dot).to_path_buf();
            (gitdir, folder)
        }));
        for (gitdir, folder) in all {
            let head = self.head(&gitdir, &gitdir);
            if !head.is_known() {
                let cause = format!("Cannot read which branch {} has", folder.display());
                return Err(io::Error::other(cause));
            }
            if self.holds(&gitdir, &head, branch) {
                return Ok(Some(folder));
            }
        }
        Ok(None)
    }

    /// Git gives a branch to nobody else in the middle of a rebase either.
    pub fn holds(&self, gitdir: &Path, head: &Head, branch: &str) -> bool {
        head.branch().is_some_and(|on| self.is_same(on, branch))
            || waiting(gitdir).iter().any(|on| self.is_same(on, branch))
    }

    pub fn checkouts(&self) -> io::Result<Vec<Checkout>> {
        let mut all = Vec::from_iter(self.own());
        all.extend(self.linked()?.0);
        Ok(all)
    }

    /// The checkout to use for the repo as a whole: the one on the default
    /// branch, else the first.
    pub fn best<'a>(&self, checkouts: &'a [Checkout]) -> Option<&'a Checkout> {
        let on = |branch: &str| checkouts.iter().find(|one| one.branch() == Some(branch));
        let own = checkouts.iter().find(|one| !one.linked);
        own.or_else(|| on(&self.default_branch()?))
            .or_else(|| USUAL.into_iter().find_map(on))
            .or_else(|| checkouts.first())
    }

    pub(super) fn head(&self, gitdir: &Path, folder: &Path) -> Head {
        let text = paths::text(&gitdir.join("HEAD"), SMALL).unwrap_or_default();
        let text = text.trim();
        match text.strip_prefix("ref:").map(str::trim) {
            Some("refs/heads/.invalid") => {
                let git = Git::at(folder);
                let id = || git.line(&["rev-parse", "--verify", "HEAD"]).unwrap_or_default();
                let branch = git.line(&["symbolic-ref", "--short", "HEAD"]);
                branch.map_or_else(|_| Head::Detached(id()), Head::Branch)
            }
            Some(name) => Head::Branch(short(name).to_string()),
            None => Head::Detached(text.to_string()),
        }
    }

    // ------------------------------------------------------------ remotes

    /// `origin`, else the first one.
    pub fn remote_name(&self) -> Option<&str> {
        let origin = self.remote_names().find(|name| *name == "origin");
        origin.or_else(|| self.remote_names().next())
    }

    pub fn remote_names(&self) -> impl Iterator<Item = &str> {
        self.config.having("remote", "url")
    }

    pub fn remote(&self) -> Option<Remote> {
        let url = self.config.get("remote", self.remote_name()?, "url")?;
        Remote::parse(url)
    }

    /// Where the remote keeps the commits of a pull request.
    pub fn pull_ref(&self, number: u64) -> String {
        match self.remote() {
            Some(remote) => remote.pull_ref(number),
            None => format!("refs/pull/{number}/head"),
        }
    }

    /// The remote and the branch there that `branch` follows.
    pub fn upstream(&self, branch: &str) -> Option<(&str, &str)> {
        let remote = self.config.get("branch", branch, "remote")?;
        let merge = self.config.get("branch", branch, "merge")?;
        Some((remote, short(merge)))
    }

    // --------------------------------------------------------------- refs

    /// The default branch as the remote says it. The files can be missing.
    fn remote_default(&self) -> Option<String> {
        let remote = self.remote_name()?;
        let file = self.common.join(format!("refs/remotes/{remote}/HEAD"));
        let text = paths::text(&file, SMALL).ok()?;
        let name = text.trim().strip_prefix("ref:")?.trim();
        let branch = name.strip_prefix(&format!("refs/remotes/{remote}/"))?;
        Some(branch.to_string())
    }

    /// `branch` is the default branch for sure, and not only the best guess:
    /// what is in it, the owner of the repo let in.
    pub fn is_default(&self, branch: &str) -> bool {
        let known = match self.remote_default() {
            Some(default) => default == branch,
            // HEAD of a clone is what someone works on, such as a pull request.
            None if self.layout == Layout::Clone => USUAL.contains(&branch),
            None => self.default_branch().as_deref() == Some(branch),
        };
        // The branch of a stranger can have the same name.
        let followed = self.upstream(branch);
        known && followed.is_none_or(|it| Some(it) == self.remote_name().zip(Some(branch)))
    }

    pub fn default_branch(&self) -> Option<String> {
        if let Some(branch) = self.remote_default() {
            return Some(branch);
        }
        // HEAD of a repo without files of its own says what a clone checks
        // out. In a clone it is only what the user works on now.
        let head = self.head(&self.common, &self.common);
        let head = head.branch().map(str::to_string);
        let usual = || USUAL.into_iter().find(|name| self.has_branch(name)).map(str::to_string);
        if self.layout == Layout::Clone {
            return usual().or(head);
        }
        head.clone().filter(|branch| self.has_branch(branch)).or_else(usual).or(head)
    }

    pub fn has_branch(&self, branch: &str) -> bool {
        self.has_ref(&branch_ref(branch))
    }

    pub fn has_ref(&self, name: &str) -> bool {
        if self.uses_reftable() {
            return self.refs(name).iter().any(|have| have == name);
        }
        self.common.join(name).is_file() || self.packed().iter().any(|have| have == name)
    }

    /// Two names that git keeps in one file are one branch. Then a commit in
    /// one checkout would change what the other one is on.
    pub fn is_same(&self, one: &str, other: &str) -> bool {
        let ignores = self.config.get("core", "", "ignorecase") == Some("true");
        one == other || ignores && one.to_lowercase() == other.to_lowercase()
    }

    /// The branch below `start`, such as `refs/heads/`, as it is written there.
    pub fn find_branch(&self, start: &str, branch: &str) -> Option<String> {
        let names = self.refs(start);
        let mut names = names.iter().filter_map(|name| name.strip_prefix(start));
        let exact = names.clone().find(|name| *name == branch);
        exact.or_else(|| names.find(|name| self.is_same(name, branch))).map(str::to_string)
    }

    /// Every branch, with the remote that has it. Those of this repo come first.
    pub fn branches(&self) -> Vec<(Option<String>, String)> {
        let mut names = self.refs("refs/heads/");
        names.extend(self.refs("refs/remotes/"));
        let branch = |name: &String| match name.strip_prefix("refs/remotes/") {
            Some(name) => {
                let (remote, branch) = name.split_once('/')?;
                Some((Some(remote.to_string()), branch.to_string()))
            }
            None => Some((None, short(name).to_string())),
        };
        names.iter().filter_map(branch).collect()
    }

    /// All refs that start with `start`, sorted, such as `refs/remotes/`.
    pub fn refs(&self, start: &str) -> Vec<String> {
        if self.uses_reftable() {
            let args = ["for-each-ref", "--format=%(refname)", start];
            let names = Git::at(&self.common).read(&args).unwrap_or_default();
            return names.lines().map(str::to_string).collect();
        }
        let mut names = self.packed();
        names.retain(|name| name.starts_with(start));
        loose(&self.common, start.trim_end_matches('/'), &mut names);
        names.retain(|name| !name.ends_with("/HEAD"));
        names.sort();
        names.dedup();
        names
    }

    /// The names of the refs that git put into one file.
    fn packed(&self) -> Vec<String> {
        let text = paths::read(&self.common.join("packed-refs"), LARGE).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let lines = text.lines().filter(|line| !line.starts_with(['#', '^']));
        lines.filter_map(|line| Some(line.split_once(' ')?.1.to_string())).collect()
    }

    pub(super) fn uses_reftable(&self) -> bool {
        let storage = self.config.get("extensions", "", "refstorage");
        storage.is_some_and(|storage| storage.starts_with("reftable"))
    }
}

impl Checkout {
    pub fn branch(&self) -> Option<&str> {
        self.head.branch()
    }

    /// The last time that someone committed, switched, or changed files. Git
    /// writes its index after edits as soon as anything asks for the status.
    pub fn changed(&self) -> Option<i64> {
        let files = [self.gitdir.join("logs/HEAD"), self.gitdir.join("index"), self.path.clone()];
        files.iter().filter_map(|file| modified(file)).max()
    }
}

/// Unix seconds.
pub fn modified(path: &Path) -> Option<i64> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|facts| facts.mtime())
}

/// The last part of a path, as text.
pub fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// What is in a folder. One that is not there has nothing.
pub(super) fn entries(folder: &Path) -> io::Result<Vec<PathBuf>> {
    Ok(paths::entries(folder)?.iter().map(fs::DirEntry::path).collect())
}

/// The branches that a rebase or a bisect goes back to or moves at its end.
/// HEAD does not name them meanwhile.
fn waiting(gitdir: &Path) -> Vec<String> {
    let read = |file: &str| paths::text(&gitdir.join(file), SMALL).unwrap_or_default();
    let files = ["rebase-merge/head-name", "rebase-apply/head-name", "rebase-merge/update-refs"];
    let text = files.map(read).join("\n");
    let mut names = Vec::from_iter(
        text.lines().filter_map(|line| line.strip_prefix("refs/heads/")).map(str::to_string),
    );
    // It has the short name, or the id of a commit.
    let start = read("BISECT_START");
    names.extend(Some(short(start.trim()).to_string()).filter(|name| !name.is_empty()));
    names
}

/// `refs/heads/main`
pub fn branch_ref(branch: &str) -> String {
    format!("refs/heads/{branch}")
}

/// `refs/remotes/origin/main`
pub fn remote_ref(remote: &str, branch: &str) -> String {
    format!("refs/remotes/{remote}/{branch}")
}

/// `main` for `refs/heads/main`.
fn short(name: &str) -> &str {
    name.strip_prefix("refs/heads/").unwrap_or(name)
}

fn loose(common: &Path, at: &str, names: &mut Vec<String>) {
    // No such folder means no such refs.
    for entry in fs::read_dir(common.join(at)).into_iter().flatten().flatten() {
        let name = format!("{at}/{}", entry.file_name().to_string_lossy());
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            loose(common, &name, names);
        } else if !name.ends_with(".lock") {
            names.push(name);
        }
    }
}

/// The part of a git config file that matters here. Files that it includes
/// stay out. The keys are a section, its name and a key in it.
#[derive(Clone, Debug, Default)]
struct Config(BTreeMap<(String, String, String), String>);

impl Config {
    fn parse(text: &str) -> Self {
        let mut config = Self::default();
        let mut section = (String::new(), String::new());
        let text = text.replace("\\\n", "");
        for line in text.lines().map(str::trim) {
            if let Some(head) = line.strip_prefix('[') {
                // A name in quotes can have a bracket too.
                let head = head.rsplit_once(']').map_or(head, |(head, _)| head);
                let (kind, name) = head.split_at(head.find('"').unwrap_or(head.len()));
                section = (kind.trim().to_lowercase(), value(name));
            } else if !line.starts_with(['#', ';']) {
                let (key, text) = line.split_once('=').unwrap_or((line, "true"));
                let key = (section.0.clone(), section.1.clone(), key.trim().to_lowercase());
                // The last one wins, except for the address of a remote.
                if key.2 != "url" || !config.0.contains_key(&key) {
                    config.0.insert(key, value(text.trim()));
                }
            }
        }
        config
    }

    fn get(&self, section: &str, name: &str, key: &str) -> Option<&str> {
        let key = (section.to_string(), name.to_string(), key.to_string());
        self.0.get(&key).map(String::as_str)
    }

    /// The names of the sections that have `key`.
    fn having<'a>(&'a self, section: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
        let keys = self.0.keys().filter(move |(kind, _, have)| kind == section && have == key);
        keys.map(|(_, name, _)| name.as_str())
    }
}

/// Without quotes, and without a comment behind it.
fn value(text: &str) -> String {
    let (mut out, mut quoted, mut chars) = (String::new(), false, text.chars());
    while let Some(ch) = chars.next() {
        match ch {
            '"' => quoted = !quoted,
            '\\' => out.extend(chars.next()),
            '#' | ';' if !quoted => break,
            ch => out.push(ch),
        }
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::{super::fixture::*, *};

    // spec: docs/specs/strangers.md#5
    #[test]
    fn a_pipe_in_the_place_of_a_git_file_holds_up_nobody() {
        let desk = Desk::new();
        let reef = desk.folder("code/reef");
        pipe(&reef.join(".git"));
        let clone = desk.clone_of("acorn/tidepool");
        for name in ["HEAD", "packed-refs", "refs/remotes/origin/HEAD", "BISECT_START"] {
            let _ = fs::remove_file(clone.join(".git").join(name));
            pipe(&clone.join(".git").join(name));
        }
        let lost = desk.clone_of("acorn/lost");
        fs::remove_file(lost.join(".git/config")).expect("removed");
        pipe(&lost.join(".git/config"));
        let (send, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let read = |path: &Path| look(path).map(|found| !matches!(found, Found::Nothing));
            let known = [&reef, &lost].map(|path| read(path).ok());
            // One without a HEAD to read is still a repo.
            send.send((
                known,
                read(&clone).ok(),
                Repo::of(&clone.join(".git")).is_ok_and(|repo| {
                    repo.branches();
                    repo.checkouts().is_ok()
                }),
            ))
        });
        let answer = answer.recv_timeout(std::time::Duration::from_secs(20));
        assert_eq!(answer.expect("it does not wait"), ([Some(false), None], Some(true), true));
    }

    #[test]
    fn every_layout_is_a_repo_with_the_same_facts() {
        let desk = Desk::new();
        let clone = desk.clone_of("acorn/tidepool");
        let container = desk.container_of("acorn/lantern");
        desk.git(".", "init -q --bare naked.git");
        let naked = desk.path("naked.git");
        for (path, layout, name) in [
            (&clone, Layout::Clone, "tidepool"),
            (&container, Layout::Container, "lantern"),
            (&naked, Layout::Bare, "naked"),
        ] {
            let repo = repo(path);
            assert_eq!((repo.layout, &repo.root, &*repo.name()), (layout, path, name));
        }
        for path in [&clone, &container] {
            let repo = repo(path);
            assert_eq!(repo.default_branch().as_deref(), Some("main"));
            assert_eq!(repo.upstream("main"), Some(("origin", "main")));
            let remote = repo.refs("refs/remotes/");
            for _ in ["files", "packed"] {
                assert_eq!(repo.refs("refs/remotes/"), remote);
                assert!(remote.contains(&remote_ref("origin", "feat/reef")));
                assert!(repo.has_ref(&remote_ref("origin", "feat/reef")));
                assert!(!repo.has_ref(&remote_ref("origin", "feat")));
                desk.git(path, "pack-refs --all");
            }
        }
    }

    // spec: docs/specs/checkouts.md#11
    #[test]
    fn worktrees_are_found_wherever_they_are() {
        let at = Project::new();
        let far = at.desk.folder("some where").join("else");
        at.git("worktree add -q -b far ../far");
        // Git finds it again by itself.
        at.desk.rename("code/acorn/far", &far);
        at.desk.git(&far, "worktree repair");
        at.git("worktree add -q -b feat/near ../near");
        let near = at.desk.path("code/acorn/near");
        at.desk.git(&far, "checkout -q --detach");
        at.git("worktree lock --reason mine else");
        let repo = at.repo();
        let (found, lost) = repo.linked().expect("readable");
        assert!(lost.is_empty());
        let [first, second] = &found[..] else { panic!("two: {found:?}") };
        assert_eq!((&first.path, &second.path), (&near, &far));
        assert_eq!((first.branch(), second.branch()), (Some("feat/near"), None));
        assert_eq!(second.locked.as_deref().map(str::trim), Some("mine"));
        assert!(first.changed().is_some());
        assert!(matches!(look(&near), Ok(Found::Worktree(owner)) if owner.root == at.path));
        assert_eq!(super::super::fixture::repo(&at.desk.folder(near.join("src"))).root, at.path);

        // The folder goes, and something else takes its place.
        at.desk.remove(&near);
        at.desk.folder(&near);
        let (found, lost) = repo.linked().expect("readable");
        assert_eq!((found.len(), lost.len(), &lost[0].folder), (1, 1, &near));
    }

    #[test]
    fn odd_repos_still_have_facts() {
        let desk = Desk::new();
        // No commit yet, and refs that are no files.
        for (name, options) in [("empty", ""), ("table", "--ref-format=reftable")] {
            desk.git(".", &format!("init -q -b start {options} {name}"));
            let repo = repo(&desk.path(name));
            assert_eq!(repo.own().expect("a checkout").branch(), Some("start"));
            assert!(repo.remote().is_none() && repo.refs("refs/heads/").is_empty());
            desk.commit(name, "one");
            assert_eq!(repo.refs("refs/heads/"), ["refs/heads/start"]);
            assert!(repo.has_branch("start"));
        }
        // A `.git` that leads nowhere, and an empty one.
        desk.write("lost/.git", "gitdir: /no/such/place\n");
        desk.folder("hollow/.git");
        for name in ["lost", "hollow", "."] {
            assert!(matches!(look(&desk.path(name)), Ok(Found::Nothing)), "{name}");
        }
    }

    #[test]
    fn a_submodule_is_a_repo_of_its_own() {
        let at = Project::new();
        let other = at.desk.origin("acorn/lantern");
        let add = "-c protocol.file.allow=always submodule --quiet add";
        at.git(&format!("{add} {} lib", other.display()));
        let module = repo(&at.path.join("lib"));
        assert_eq!((&module.root, module.layout), (&at.path.join("lib"), Layout::Clone));
        assert_eq!(Repo::of(&module.common).expect("readable").root, module.root);
    }

    #[test]
    fn config_files_have_comments_quotes_and_odd_names() {
        let text = "[core]\n\tbare = true ; yes\n[Remote \"a \\\"b\\\" ]\"]\n\
                    url = \"x # y\" # z\n  URL = second\n[branch \"feat/#1\"]\nremote = a\n\
                    merge = refs/heads/feat/#1\n[empty]\nflag\n";
        let config = Config::parse(text);
        for (section, name, key, value) in [
            ("core", "", "bare", "true"),
            ("remote", "a \"b\" ]", "url", "x # y"),
            ("branch", "feat/#1", "remote", "a"),
            ("empty", "", "flag", "true"),
        ] {
            assert_eq!(config.get(section, name, key), Some(value));
        }
        assert_eq!(config.having("remote", "url").count(), 1);
    }
}
