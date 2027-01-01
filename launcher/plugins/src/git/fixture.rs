//! Real repos in a temp folder, for the tests. A shell says what people and
//! other programs do there, as they would type it.

use super::{
    place::Settings,
    read::Repo,
    worktree::{self, Work},
};
use navgator_core::{
    item::{Item, ItemId},
    plugin::{values, Cancel, Outcome, Values},
    problem::Problem,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// `save TEXT` is a commit with this text in `file.txt`.
const WORDS: &str = r#"set -e
save() { echo "$1" >file.txt; git add file.txt; git commit -qm "$1"; }
"#;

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

    /// What a script prints, without the git config of the user. No sample hooks
    /// and no housekeeping: a test makes many small repos.
    pub fn sh(&self, folder: impl AsRef<Path>, script: &str) -> String {
        let settings = [("init.templateDir", ""), ("gc.auto", "0"), ("maintenance.auto", "false")];
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", &format!("{WORDS}{script}")]).current_dir(self.path(folder));
        for (at, (key, value)) in settings.iter().enumerate() {
            shell.env(format!("GIT_CONFIG_KEY_{at}"), key);
            shell.env(format!("GIT_CONFIG_VALUE_{at}"), value);
        }
        let who = ["AUTHOR", "COMMITTER"].map(|who| [who, "x@example.invalid"]);
        for [who, mail] in who {
            shell.env(format!("GIT_{who}_NAME"), "Ada").env(format!("GIT_{who}_EMAIL"), mail);
        }
        let more = [("COUNT", "3"), ("GLOBAL", "/dev/null"), ("NOSYSTEM", "1")];
        shell.envs(more.map(|(key, value)| (format!("GIT_CONFIG_{key}"), value)));
        let output = shell.output().expect("it runs");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{script}: {error}");
        String::from_utf8_lossy(&output.stdout).trim_end().to_string()
    }

    /// The server side: `main`, `feat/reef` and pull request 7.
    pub fn origin(&self, name: &str) -> PathBuf {
        let path = self.path("origin").join(name);
        if !path.exists() {
            let make = "git init -q -b main $0 && cd $0 && touch Cargo.toml README.md
                printf 'target*\\n.env\\nlink\\n' >.gitignore
                git add . && save start && git checkout -qb feat/reef && save reef
                git checkout -q --detach main && save proposal && git update-ref refs/pull/7/head HEAD
                git checkout -q main && git config core.bare true";
            self.sh(".", &make.replace("$0", &path.to_string_lossy()));
        }
        path
    }

    /// Someone else pushes a new version of a branch there, made from `from`.
    pub fn push(&self, origin: &Path, name: &str, from: &str, script: &str) {
        let script = format!(
            "git worktree add -q --detach ../push {from} && cd ../push && {script}
             git update-ref {name} HEAD && git worktree remove -f ."
        );
        self.sh(origin.join(".git"), &script);
    }

    /// A plain clone in `code/<name>`. Its remote has the name of a repo on
    /// GitHub and the content of `origin`, so a test needs no network.
    pub fn clone_of(&self, name: &str) -> PathBuf {
        let (path, origin) = (self.path("code").join(name), self.origin(name));
        let url = format!("https://github.com/{name}.git");
        let (origin, folder) = (origin.display(), path.display());
        self.sh(".", &format!("git clone -qc url.{origin}.insteadOf={url} {url} {folder}"));
        path
    }

    /// The same with `.bare` and the worktree `main`.
    pub fn container_of(&self, name: &str) -> PathBuf {
        let path = self.clone_of(name);
        self.sh(
            &path,
            "git checkout -q --detach && mv .git .bare && rm -r * .gitignore
             git -C .bare config core.bare true && git -C .bare symbolic-ref HEAD refs/heads/main
             git -C .bare worktree add -q ../main main",
        );
        path
    }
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

/// Do something with a repo. `say` hears what happens.
pub fn work<T>(path: &Path, cancel: &Cancel, say: &dyn Fn(&str), work: impl Fn(&Work) -> T) -> T {
    work(&Work { repo: &repo(path), cancel, say })
}

pub fn add(path: &Path, settings: &Settings, ask: &Values) -> Result<Outcome, Problem> {
    work(path, &Cancel::default(), &|_| {}, |work| work.add(settings, ask))
}

/// "New worktree". It says something, and leads to a folder.
pub fn open(path: &Path, branch: &str) -> Result<(String, PathBuf), Problem> {
    let outcome = add(path, &Settings::default(), &values([("branch", branch)]))?;
    let id = outcome.select.expect("it selects the worktree");
    Ok((outcome.say, id.on_disk().expect("a folder").into()))
}

/// "Switch branch" of a clone itself.
pub fn switch(path: &Path, branch: &str) -> Result<String, Problem> {
    let own = repo(path).own().expect("a checkout");
    let done = work(path, &Cancel::default(), &|_| {}, |work| work.switch(&own, branch));
    done.map(|outcome| outcome.say)
}

pub fn remove(path: &Path, values: &Values) -> Result<String, Problem> {
    worktree::remove(path, values, &Cancel::default(), &|_| {}).map(|outcome| outcome.say)
}

/// A file that nobody ever writes to.
pub fn pipe(path: &Path) {
    let made = Command::new("/usr/bin/mkfifo").arg(path).status();
    assert!(made.expect("it runs").success());
}
