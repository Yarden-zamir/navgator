//! What the files of git say about a repo.
//!
//! Starting a program takes longer than reading ten files, so a scan reads.
//! Only a repo with the "reftable" storage, which has no such files, asks git.

use super::remote::Remote;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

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
            Self::Detached(id) => is_id(id),
        }
    }
}

/// The full id of a commit. Zeros stand for none.
pub fn is_id(text: &str) -> bool {
    text.len() >= 40
        && text.chars().all(|ch| ch.is_ascii_hexdigit())
        && text.chars().any(|ch| ch != '0')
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
    match fs::read_to_string(&dot) {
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
    if let Ok(common) = fs::read_to_string(target.join("commondir")) {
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
    let layout = if target == folder.join(".bare") {
        Layout::Container
    } else {
        Layout::Clone
    };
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
        let config = match fs::read(common.join("config")) {
            Ok(text) => Config::parse(&String::from_utf8_lossy(&text)),
            Err(error) if error.kind() == ErrorKind::NotFound => Config::default(),
            Err(error) => return Err(error),
        };
        Ok(Self {
            root,
            common,
            layout,
            config,
        })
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
        let entries = match fs::read_dir(self.common.join("worktrees")) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Default::default()),
            Err(error) => return Err(error),
        };
        let (mut found, mut lost) = (Vec::new(), Vec::new());
        for entry in entries {
            let gitdir = entry?.path();
            let Ok(text) = fs::read_to_string(gitdir.join("gitdir")) else {
                continue;
            };
            // It names the `.git` file of the worktree.
            let dot = gitdir.join(text.trim_end_matches('\n'));
            let Some(folder) = dot.parent() else {
                continue;
            };
            // Another worktree can have taken the folder since.
            let points_back = match fs::read_to_string(&dot) {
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
            let (true, Ok(path)) = (points_back, folder.canonicalize()) else {
                let locked = gitdir.join("locked").exists();
                // What it was on can be nowhere else.
                let known = || self.head(&gitdir, &gitdir).is_known();
                if !locked && folder.parent().is_some_and(Path::exists) && known() {
                    let folder = folder.to_path_buf();
                    lost.push(Lost { folder, gitdir });
                }
                continue;
            };
            found.push(Checkout {
                head: self.head(&gitdir, &path),
                locked: fs::read_to_string(gitdir.join("locked")).ok(),
                path,
                gitdir,
                linked: true,
            });
        }
        found.sort_by(|left, right| left.path.cmp(&right.path));
        Ok((found, lost))
    }

    /// The folder of a checkout that has the branch, or goes back to it after
    /// a rebase or a bisect. It can be away with its disk: what git keeps about
    /// it here still counts on the branch as it is.
    pub fn holder(&self, branch: &str) -> io::Result<Option<PathBuf>> {
        let mut all = Vec::from_iter(self.own().map(|own| (own.gitdir, own.path)));
        match fs::read_dir(self.common.join("worktrees")) {
            Ok(entries) => {
                for entry in entries {
                    let gitdir = entry?.path();
                    // Without this file, git knows no worktree here either.
                    if let Ok(text) = fs::read_to_string(gitdir.join("gitdir")) {
                        let dot = gitdir.join(text.trim_end_matches('\n'));
                        let folder = dot.parent().unwrap_or(&dot).to_path_buf();
                        all.push((gitdir, folder));
                    }
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        for (gitdir, folder) in all {
            let head = self.head(&gitdir, &gitdir);
            if !head.is_known() {
                let cause = format!("Cannot read which branch {} has", folder.display());
                return Err(io::Error::other(cause));
            }
            let on = matches!(&head, Head::Branch(on) if self.is_same(on, branch));
            if on || waiting(&gitdir).iter().any(|on| self.is_same(on, branch)) {
                return Ok(Some(folder));
            }
        }
        Ok(None)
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
            .or_else(|| ["main", "master", "trunk"].into_iter().find_map(on))
            .or_else(|| checkouts.first())
    }

    pub(super) fn head(&self, gitdir: &Path, folder: &Path) -> Head {
        let text = fs::read_to_string(gitdir.join("HEAD")).unwrap_or_default();
        let text = text.trim();
        match text.strip_prefix("ref:").map(str::trim) {
            Some("refs/heads/.invalid") => {
                let args = ["symbolic-ref", "--short", "HEAD"];
                match super::run::Git::at(folder).read(&args) {
                    Ok(branch) => Head::Branch(branch.trim().to_string()),
                    Err(_) => {
                        let id =
                            super::run::Git::at(folder).read(&["rev-parse", "--verify", "HEAD"]);
                        Head::Detached(id.unwrap_or_default().trim().to_string())
                    }
                }
            }
            Some(name) => Head::Branch(short(name).to_string()),
            None => Head::Detached(text.to_string()),
        }
    }

    // ------------------------------------------------------------ remotes

    /// `origin`, else the first one.
    pub fn remote_name(&self) -> Option<&str> {
        let mut names = self.remote_names();
        let first = names.next()?;
        Some(if first == "origin" || names.any(|name| name == "origin") {
            "origin"
        } else {
            first
        })
    }

    pub fn remote_names(&self) -> impl Iterator<Item = &str> {
        self.config.having("remote", "url")
    }

    pub fn remote(&self) -> Option<Remote> {
        let url = self.config.get("remote", self.remote_name()?, "url")?;
        Remote::parse(url)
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
        let text = fs::read_to_string(file).ok()?;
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
            None if self.layout == Layout::Clone => {
                matches!(branch, "main" | "master" | "trunk")
            }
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
        let head = match self.head(&self.common, &self.common) {
            Head::Branch(branch) => Some(branch),
            Head::Detached(_) => None,
        };
        let usual = || {
            let mut names = ["main", "master", "trunk"].into_iter();
            names
                .find(|name| self.has_ref(&format!("refs/heads/{name}")))
                .map(str::to_string)
        };
        match self.layout {
            Layout::Clone => usual().or(head),
            _ => {
                let real = |branch: &String| self.has_ref(&format!("refs/heads/{branch}"));
                head.clone().filter(real).or_else(usual).or(head)
            }
        }
    }

    pub fn has_ref(&self, name: &str) -> bool {
        if self.uses_reftable() {
            let args = ["show-ref", "--verify", "--quiet", name];
            return super::run::Git::at(&self.common).read(&args).is_ok();
        }
        self.common.join(name).is_file()
            || self
                .packed()
                .lines()
                .any(|line| line.split_once(' ').is_some_and(|(_, have)| have == name))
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
        exact
            .or_else(|| names.find(|name| self.is_same(name, branch)))
            .map(str::to_string)
    }

    /// All refs that start with `start`, sorted, such as `refs/remotes/`.
    pub fn refs(&self, start: &str) -> Vec<String> {
        if self.uses_reftable() {
            let args = ["for-each-ref", "--format=%(refname)", start];
            let names = super::run::Git::at(&self.common).read(&args);
            return names
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect();
        }
        let packed = self.packed();
        let mut names = packed
            .lines()
            .filter(|line| !line.starts_with(['#', '^']))
            .filter_map(|line| line.split_once(' ').map(|(_, name)| name))
            .filter(|name| name.starts_with(start))
            .map(str::to_string)
            .collect::<Vec<_>>();
        loose(&self.common, start.trim_end_matches('/'), &mut names);
        names.retain(|name| !name.ends_with("/HEAD"));
        names.sort();
        names.dedup();
        names
    }

    fn packed(&self) -> String {
        fs::read(self.common.join("packed-refs"))
            .map(|text| String::from_utf8_lossy(&text).into_owned())
            .unwrap_or_default()
    }

    pub(super) fn uses_reftable(&self) -> bool {
        let storage = self.config.get("extensions", "", "refstorage");
        storage.is_some_and(|storage| storage.starts_with("reftable"))
    }
}

impl Checkout {
    pub fn branch(&self) -> Option<&str> {
        match &self.head {
            Head::Branch(branch) => Some(branch),
            Head::Detached(_) => None,
        }
    }

    /// The branches that a rebase or a bisect in here goes back to or moves at
    /// its end. HEAD does not name them meanwhile.
    pub fn waiting(&self) -> Vec<String> {
        waiting(&self.gitdir)
    }

    /// The last time that someone committed, switched, or changed files. Git
    /// writes its index after edits as soon as anything asks for the status.
    pub fn changed(&self) -> Option<i64> {
        let files = [
            self.gitdir.join("logs/HEAD"),
            self.gitdir.join("index"),
            self.path.clone(),
        ];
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

fn waiting(gitdir: &Path) -> Vec<String> {
    let read = |file: &str| fs::read_to_string(gitdir.join(file)).unwrap_or_default();
    let mut names = Vec::new();
    for file in [
        "rebase-merge/head-name",
        "rebase-apply/head-name",
        "rebase-merge/update-refs",
    ] {
        let text = read(file);
        let refs = text
            .lines()
            .filter_map(|line| line.strip_prefix("refs/heads/"));
        names.extend(refs.map(str::to_string));
    }
    // It has the short name, or the id of a commit.
    let start = read("BISECT_START");
    names.extend(Some(short(start.trim()).to_string()).filter(|name| !name.is_empty()));
    names
}

/// `main` for `refs/heads/main`.
fn short(name: &str) -> &str {
    name.strip_prefix("refs/heads/").unwrap_or(name)
}

fn loose(common: &Path, at: &str, names: &mut Vec<String>) {
    // No such folder means no such refs.
    for entry in fs::read_dir(common.join(at))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = format!("{at}/{}", entry.file_name().to_string_lossy());
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            loose(common, &name, names);
        } else if !name.ends_with(".lock") {
            names.push(name);
        }
    }
}

/// The part of a git config file that matters here. Files that it includes
/// stay out.
#[derive(Clone, Debug, Default)]
struct Config {
    /// By section, name of the section, key.
    values: BTreeMap<(String, String), BTreeMap<String, String>>,
}

impl Config {
    fn parse(text: &str) -> Self {
        let mut config = Self::default();
        let mut section = (String::new(), String::new());
        let text = text.replace("\\\n", "");
        for line in text.lines().map(str::trim) {
            if let Some(head) = line.strip_prefix('[') {
                // A name in quotes can have a bracket too.
                let head = head.rsplit_once(']').map_or(head, |(head, _)| head);
                section = match head.split_once('"') {
                    Some((kind, name)) => (
                        kind.trim().to_lowercase(),
                        plain(name.rsplit_once('"').map_or(name, |(name, _)| name)),
                    ),
                    None => (head.trim().to_lowercase(), String::new()),
                };
            } else if !line.starts_with(['#', ';']) {
                let (key, text) = line.split_once('=').unwrap_or((line, "true"));
                // The last one wins, except for the address of a remote.
                let (key, text) = (key.trim().to_lowercase(), value(text.trim()));
                let values = config.values.entry(section.clone()).or_default();
                if key == "url" {
                    values.entry(key).or_insert(text);
                } else {
                    values.insert(key, text);
                }
            }
        }
        config
    }

    fn get(&self, section: &str, name: &str, key: &str) -> Option<&str> {
        let values = self.values.get(&(section.to_string(), name.to_string()))?;
        values.get(key).map(String::as_str)
    }

    /// The names of the sections that have `key`.
    fn having<'a>(&'a self, section: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
        self.values
            .iter()
            .filter(move |((kind, _), values)| kind == section && values.contains_key(key))
            .map(|((_, name), _)| name.as_str())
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

fn plain(text: &str) -> String {
    let (mut out, mut chars) = (String::new(), text.chars());
    while let Some(ch) = chars.next() {
        out.extend(if ch == '\\' { chars.next() } else { Some(ch) });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{super::fixture::*, *};

    fn repo(path: &Path) -> Repo {
        match look(path).expect("readable") {
            Found::Repo(repo) => repo,
            other => panic!("no repo: {other:?}"),
        }
    }

    #[test]
    fn every_layout_is_a_repo_with_the_same_facts() {
        let desk = Desk::new();
        let clone = desk.clone_of("acorn/tidepool");
        let container = desk.container_of("acorn/lantern");
        let naked = desk.path("naked.git");
        desk.git(".", &["init", "-q", "--bare", "naked.git"]);
        for (path, layout) in [
            (&clone, Layout::Clone),
            (&container, Layout::Container),
            (&naked, Layout::Bare),
        ] {
            let repo = repo(path);
            assert_eq!((repo.layout, &repo.root), (layout, path));
        }
        assert_eq!(repo(&naked).name(), "naked");
        for path in [&clone, &container] {
            let repo = repo(path);
            assert_eq!(repo.default_branch().as_deref(), Some("main"));
            assert_eq!(repo.upstream("main"), Some(("origin", "main")));
            let remote = repo.refs("refs/remotes/");
            assert!(remote.contains(&"refs/remotes/origin/feat/reef".to_string()));
            assert!(repo.has_ref("refs/remotes/origin/feat/reef"));
            assert!(!repo.has_ref("refs/remotes/origin/feat"));
            desk.git_in(path, &["pack-refs", "--all"]);
            assert_eq!(repo.refs("refs/remotes/"), remote, "packed or not");
            assert!(repo.has_ref("refs/remotes/origin/feat/reef"));
        }
    }

    #[test]
    fn worktrees_are_found_wherever_they_are() {
        let desk = Desk::new();
        let clone = desk.clone_of("acorn/tidepool");
        let far = desk.path("some where/else");
        let near = desk.path("tidepool.near");
        for (path, branch) in [(&far, "far"), (&near, "feat/near")] {
            let path = path.to_str().expect("text");
            desk.git_in(&clone, &["worktree", "add", "-q", "-b", branch, path]);
        }
        desk.git_in(&far, &["checkout", "-q", "--detach"]);
        desk.git_in(
            &clone,
            &[
                "worktree",
                "lock",
                "--reason",
                "mine",
                far.to_str().unwrap(),
            ],
        );
        let repo = repo(&clone);
        let (found, lost) = repo.linked().expect("readable");
        assert!(lost.is_empty());
        let paths = found.iter().map(|one| &one.path).collect::<Vec<_>>();
        assert_eq!(paths, [&far, &near]);
        assert!(matches!(found[0].head, Head::Detached(_)));
        assert_eq!(found[0].locked.as_deref().map(str::trim), Some("mine"));
        assert_eq!(found[1].branch(), Some("feat/near"));
        assert!(found[1].changed().is_some());
        let Found::Worktree(owner) = look(&near).expect("readable") else {
            panic!("a worktree");
        };
        assert_eq!(owner.root, clone);
        let inside = near.join("src/deep");
        fs::create_dir_all(&inside).expect("a folder");
        let around = Repo::around(&inside).expect("readable").expect("a repo");
        assert_eq!(around.root, clone);

        // The folder goes, or something else takes its place.
        fs::remove_dir_all(&near).expect("removed");
        fs::create_dir_all(&near).expect("a folder");
        let (found, lost) = repo.linked().expect("readable");
        let lost = lost.iter().map(|one| &one.folder).collect::<Vec<_>>();
        assert_eq!((found.len(), lost), (1, vec![&near]));
    }

    #[test]
    fn odd_repos_still_have_facts() {
        let desk = Desk::new();
        // No commit yet.
        desk.git(".", &["init", "-q", "-b", "start", "empty"]);
        let empty = repo(&desk.path("empty"));
        let own = empty.own().expect("a checkout");
        assert_eq!(own.branch(), Some("start"));
        assert!(empty.remote().is_none());

        // Refs that are no files.
        desk.git(
            ".",
            &[
                "init",
                "-q",
                "-b",
                "start",
                "--ref-format=reftable",
                "table",
            ],
        );
        let table = desk.path("table");
        desk.commit(&table, "one");
        let table = repo(&table);
        assert_eq!(table.own().expect("a checkout").branch(), Some("start"));
        assert_eq!(table.refs("refs/heads/"), ["refs/heads/start"]);
        assert!(table.has_ref("refs/heads/start"));

        // A `.git` that leads nowhere, and an empty one.
        fs::create_dir_all(desk.path("lost")).expect("a folder");
        fs::write(desk.path("lost/.git"), "gitdir: /no/such/place\n").expect("written");
        fs::create_dir_all(desk.path("hollow/.git")).expect("a folder");
        for name in ["lost", "hollow", "."] {
            let found = look(&desk.path(name)).expect("readable");
            assert!(matches!(found, Found::Nothing), "{name}");
        }
    }

    #[test]
    fn a_submodule_is_a_repo_of_its_own() {
        let desk = Desk::new();
        let clone = desk.clone_of("acorn/tidepool");
        let other = desk.origin("acorn/lantern");
        let other = other.to_str().expect("text");
        let allow = "protocol.file.allow=always";
        desk.git_in(
            &clone,
            &["-c", allow, "submodule", "--quiet", "add", other, "lib"],
        );
        let module = repo(&clone.join("lib"));
        assert_eq!(module.root, clone.join("lib"));
        assert_eq!(module.layout, Layout::Clone);
        let again = Repo::of(&module.common).expect("readable");
        assert_eq!(again.root, module.root);
    }

    #[test]
    fn config_files_have_comments_quotes_and_odd_names() {
        let text = "[core]\n\tbare = true ; yes\n[Remote \"a \\\"b\\\" ]\"]\n\
                    url = \"x # y\" # z\n  URL = second\n[branch \"feat/#1\"]\nremote = a\n\
                    merge = refs/heads/feat/#1\n[empty]\nflag\n";
        let config = Config::parse(text);
        assert_eq!(config.get("core", "", "bare"), Some("true"));
        assert_eq!(config.get("remote", "a \"b\" ]", "url"), Some("x # y"));
        assert_eq!(config.get("branch", "feat/#1", "remote"), Some("a"));
        assert_eq!(config.get("empty", "", "flag"), Some("true"));
        assert_eq!(config.having("remote", "url").count(), 1);
    }
}
