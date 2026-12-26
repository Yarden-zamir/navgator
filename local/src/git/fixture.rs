//! Real repos in a temp folder, for the tests.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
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
        Self {
            _folder: folder,
            root,
        }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        if name == "." {
            return self.root.clone();
        }
        self.root.join(name)
    }

    pub fn git(&self, folder: &str, args: &[&str]) -> String {
        self.git_in(&self.path(folder), args)
    }

    /// Run git without the config of the user.
    pub fn git_in(&self, folder: &Path, args: &[&str]) -> String {
        let folder = if folder.join(".bare").is_dir() {
            folder.join(".bare")
        } else {
            folder.to_path_buf()
        };
        let output = Command::new("git")
            .args(["-c", "user.name=Navgator Test"])
            .args(["-c", "user.email=navgator@example.invalid"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .expect("git runs");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {error}");
        String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_string()
    }

    /// Change a file and commit it.
    pub fn commit(&self, checkout: &Path, text: &str) {
        fs::write(checkout.join("file.txt"), text).expect("written");
        self.git_in(checkout, &["add", "file.txt"]);
        self.git_in(checkout, &["commit", "-q", "-m", text]);
    }

    /// The server side: `main`, `feat/reef`, and pull request 7.
    pub fn origin(&self, name: &str) -> PathBuf {
        let path = self.path("origin").join(name);
        if path.exists() {
            return path;
        }
        let work = self.path("work").join(name);
        fs::create_dir_all(&work).expect("a folder");
        self.git_in(&work, &["init", "-q", "-b", "main"]);
        fs::write(work.join("README.md"), format!("# {name}\n")).expect("written");
        fs::write(work.join("Cargo.toml"), "").expect("written");
        fs::write(work.join(".gitignore"), "target\n.env\nlink\n").expect("written");
        self.git_in(&work, &["add", "."]);
        self.commit(&work, "start");
        self.git_in(&work, &["checkout", "-q", "-b", "feat/reef"]);
        self.commit(&work, "reef");
        self.git_in(&work, &["checkout", "-q", "-b", "proposal", "main"]);
        self.commit(&work, "proposal");
        self.git_in(&work, &["update-ref", "refs/pull/7/head", "proposal"]);
        self.git_in(&work, &["checkout", "-q", "main"]);
        self.git_in(&work, &["branch", "-q", "-D", "proposal"]);
        fs::create_dir_all(&path).expect("a folder");
        let target = path.to_str().expect("text");
        self.git_in(&work, &["init", "-q", "--bare", "-b", "main", target]);
        self.git_in(&work, &["push", "-q", target, "refs/*:refs/*"]);
        path
    }

    /// The remote has the name of a repo on GitHub and the content of
    /// `origin`, so a test needs no network.
    fn name_it(&self, repo: &Path, name: &str) {
        let origin = self.origin(name);
        let url = format!("https://github.com/{name}.git");
        let key = format!("url.{}.insteadOf", origin.display());
        self.git_in(repo, &["config", &key, &url]);
        self.git_in(repo, &["config", "remote.origin.url", &url]);
    }

    /// A plain clone in `code/<name>`.
    pub fn clone_of(&self, name: &str) -> PathBuf {
        let path = self.path("code").join(name);
        let origin = self.origin(name);
        let (from, to) = (origin.to_str().expect("text"), path.to_str().expect("text"));
        self.git(".", &["clone", "-q", from, to]);
        self.name_it(&path, name);
        path
    }

    /// `code/<name>` with `.bare` and the worktree `main`.
    pub fn container_of(&self, name: &str) -> PathBuf {
        let path = self.path("code").join(name);
        fs::create_dir_all(&path).expect("a folder");
        self.git_in(&path, &["init", "-q", "--bare", "-b", "main", ".bare"]);
        let origin = self.origin(name);
        self.git_in(
            &path,
            &["remote", "add", "origin", origin.to_str().expect("text")],
        );
        self.name_it(&path, name);
        self.git_in(&path, &["fetch", "-q", "origin"]);
        let args = [
            "worktree",
            "add",
            "-q",
            "--track",
            "-b",
            "main",
            "../main",
            "origin/main",
        ];
        self.git_in(&path, &args);
        path
    }
}
