//! Real repos in a temp folder, for the tests.

use super::{
    place::Settings,
    read::{Checkout, Repo},
    worktree::{self, Work},
};
use navgator_core::{
    item::{Item, ItemId},
    plugin::{Cancel, Outcome, Values},
    problem::Problem,
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

pub struct Desk {
    _folder: tempfile::TempDir,
    root: PathBuf,
}

impl Desk {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        // The temp folder of a Mac is behind a link.
        let root = folder.path().canonicalize().expect("it exists");
        Self { _folder: folder, root }
    }

    /// Something on the desk. A full path stays as it is.
    pub fn path(&self, name: impl AsRef<Path>) -> PathBuf {
        self.root.join(name).components().collect()
    }

    // --------------------------------------------------------------- files

    /// Write a file, with the folders around it.
    pub fn write(&self, name: impl AsRef<Path>, text: &str) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        fs::write(&path, text).expect("written");
        path
    }

    pub fn read(&self, name: impl AsRef<Path>) -> String {
        fs::read_to_string(self.path(name)).expect("a file")
    }

    pub fn folder(&self, name: impl AsRef<Path>) -> PathBuf {
        let path = self.path(name);
        fs::create_dir_all(&path).expect("a folder");
        path
    }

    pub fn remove(&self, name: impl AsRef<Path>) {
        let path = self.path(name);
        let gone = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
        gone.expect("removed");
    }

    pub fn rename(&self, from: impl AsRef<Path>, to: impl AsRef<Path>) {
        fs::rename(self.path(from), self.path(to)).expect("moved");
    }

    // ----------------------------------------------------------------- git

    /// Run git with the words of `line`, without the config of the user.
    pub fn git(&self, folder: impl AsRef<Path>, line: &str) -> String {
        let output = self.try_git(folder, line);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {line}: {error}");
        String::from_utf8_lossy(&output.stdout).trim_end().to_string()
    }

    pub fn try_git(&self, folder: impl AsRef<Path>, line: &str) -> Output {
        let mut git = self.command(folder.as_ref());
        git.args(line.split_whitespace()).output().expect("git runs")
    }

    fn command(&self, folder: &Path) -> Command {
        let folder = self.path(folder);
        let bare = folder.join(".bare");
        let mut command = Command::new("git");
        command
            .args(["-c", "user.name=Navgator Test"])
            .args(["-c", "user.email=navgator@example.invalid"])
            .args(["-c", "commit.gpgsign=false"])
            // No sample hooks and no housekeeping: a test makes many small repos.
            .args(["-c", "init.templateDir=", "-c", "gc.auto=0", "-c", "maintenance.auto=false"])
            .current_dir(if bare.is_dir() { bare } else { folder })
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE");
        command
    }

    /// The commit that a name leads to.
    pub fn id(&self, folder: impl AsRef<Path>, name: &str) -> String {
        self.git(folder, &format!("rev-parse {name}"))
    }

    /// Change a file and commit it. The result is the commit.
    pub fn commit(&self, checkout: impl AsRef<Path>, text: &str) -> String {
        let checkout = checkout.as_ref();
        self.write(checkout.join("file.txt"), text);
        self.git(checkout, "add file.txt");
        self.git(checkout, &format!("commit -q -m {}", text.replace(' ', "-")));
        self.id(checkout, "HEAD")
    }

    /// Something that git runs after each checkout. It has to be a shell script.
    pub fn hook(&self, clone: &Path, script: &str) {
        let hook = self.write(clone.join(".git/hooks/post-checkout"), script);
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).expect("changed");
    }

    // ---------------------------------------------------------- the remote

    /// The server side: `main`, `feat/reef`, and pull request 7. One git
    /// process makes all of it, because the tests make many.
    pub fn origin(&self, name: &str) -> PathBuf {
        let path = self.path("origin").join(name);
        if path.exists() {
            return path;
        }
        self.git(self.folder(&path), "init -q --bare -b main");
        let title = format!("# {name}\n");
        let first = [
            ("README.md", title.as_str()),
            ("Cargo.toml", ""),
            (".gitignore", "target\n.env\nlink\n"),
            ("file.txt", "start"),
        ];
        let main = "refs/heads/main";
        self.import(
            &path,
            &[
                commit(main, "", "start", &first),
                commit("refs/heads/feat/reef", main, "reef", &[("file.txt", "reef")]),
                commit("refs/pull/7/head", main, "proposal", &[("file.txt", "proposal")]),
            ],
        );
        path
    }

    /// Someone else pushes a new version of `name`, made from the commit
    /// `from`, with this text in `file.txt`.
    pub fn push(&self, origin: &Path, name: &str, from: &str, text: &str) {
        self.push_files(origin, name, from, &[("file.txt", text)]);
    }

    pub fn push_files(&self, origin: &Path, name: &str, from: &str, files: &[(&str, &str)]) {
        self.import(origin, &[commit(name, &self.id(origin, from), "new", files)]);
    }

    fn import(&self, origin: &Path, commits: &[String]) {
        let stream = self.write("stream", &commits.concat());
        let mut git = self.command(origin);
        git.args(["fast-import", "--quiet", "--force"]);
        git.stdin(Stdio::from(fs::File::open(stream).expect("readable")));
        assert!(git.status().expect("git runs").success());
    }

    /// The remote has the name of a repo on GitHub and the content of
    /// `origin`, so a test needs no network.
    fn names(&self, name: &str) -> (String, String) {
        let origin = self.origin(name);
        let key = format!("url.{}.insteadOf", origin.display());
        (key, format!("https://github.com/{name}.git"))
    }

    /// A plain clone in `code/<name>`.
    pub fn clone_of(&self, name: &str) -> PathBuf {
        let path = self.path("code").join(name);
        let (key, url) = self.names(name);
        self.git(".", &format!("clone -q -c {key}={url} {url} {}", path.display()));
        path
    }

    /// `code/<name>` with `.bare` and the worktree `main`.
    pub fn container_of(&self, name: &str) -> PathBuf {
        let path = self.folder(self.path("code").join(name));
        self.git(&path, "init -q --bare -b main .bare");
        let (key, url) = self.names(name);
        self.git(&path, &format!("config {key} {url}"));
        self.git(&path, &format!("remote add origin {url}"));
        self.git(&path, "fetch -q origin");
        self.git(&path, "worktree add -q --track -b main ../main origin/main");
        path
    }
}

fn commit(to: &str, from: &str, text: &str, files: &[(&str, &str)]) -> String {
    let who = "Navgator Test <navgator@example.invalid> 1700000000 +0000";
    let from = if from.is_empty() { String::new() } else { format!("from {from}\n") };
    let file = |(name, text): &(&str, &str)| {
        format!("M 100644 inline {name}\ndata {}\n{text}\n", text.len())
    };
    let files = files.iter().map(file).collect::<String>();
    format!("commit {to}\ncommitter {who}\ndata {}\n{text}\n{from}{files}\n", text.len())
}

pub fn repo(path: &Path) -> Repo {
    Repo::around(path).expect("readable").expect("a repo")
}

/// Something on the disk, as the list has it.
pub fn item(path: &Path, kind: &str) -> Item {
    let text = path.to_string_lossy();
    let item = Item::new(ItemId::path(&text), kind, super::read::name(path));
    Item { path: Some(text.into_owned()), ..item }
}

/// A plain clone, and what the actions of git do with it.
pub struct Project {
    pub desk: Desk,
    pub path: PathBuf,
    pub origin: PathBuf,
}

impl Project {
    pub fn new() -> Self {
        let desk = Desk::new();
        let (path, origin) = (desk.clone_of("acorn/tidepool"), desk.origin("acorn/tidepool"));
        Self { desk, path, origin }
    }

    pub fn repo(&self) -> Repo {
        repo(&self.path)
    }

    pub fn git(&self, line: &str) -> String {
        self.desk.git(&self.path, line)
    }

    /// The checkout in the folder of the clone.
    pub fn own(&self) -> Checkout {
        self.repo().own().expect("a checkout")
    }

    /// Someone else pushes a new version. See [`Desk::push`].
    pub fn push(&self, name: &str, from: &str, text: &str) {
        self.desk.push(&self.origin, name, from, text);
    }

    /// "New worktree". It says something, and leads to a folder.
    pub fn open(&self, branch: &str) -> (String, PathBuf) {
        open(&self.path, branch)
    }

    pub fn tree(&self, branch: &str) -> PathBuf {
        self.open(branch).1
    }

    /// "Switch branch" of the clone itself.
    pub fn switch(&self, branch: &str) -> Result<String, Problem> {
        self.work(&Cancel::default(), &|_| {}, |work| work.switch(&self.own(), branch))
            .map(|outcome| outcome.say)
    }

    /// Do something with the repo, and hear what it says meanwhile.
    pub fn work<T>(&self, cancel: &Cancel, say: &dyn Fn(&str), work: impl FnOnce(&Work) -> T) -> T {
        work(&Work { repo: &self.repo(), cancel, say })
    }
}

pub fn add(path: &Path, settings: &Settings, values: &Values) -> Result<Outcome, Problem> {
    let (repo, cancel) = (repo(path), Cancel::default());
    Work { repo: &repo, cancel: &cancel, say: &|_| {} }.add(settings, values)
}

pub fn open(path: &Path, branch: &str) -> (String, PathBuf) {
    let values = navgator_core::plugin::values([("branch", branch)]);
    let outcome = add(path, &Settings::default(), &values).expect(branch);
    let id = outcome.select.expect("it selects the worktree");
    (outcome.say, id.on_disk().expect("a folder").into())
}

pub fn remove(path: &Path, values: &Values) -> Result<String, Problem> {
    worktree::remove(path, values, &Cancel::default(), &|_| {}).map(|outcome| outcome.say)
}

/// A file that nobody ever writes to.
pub fn pipe(path: &Path) {
    let made = Command::new("/usr/bin/mkfifo").arg(path).status();
    assert!(made.expect("it runs").success());
}
