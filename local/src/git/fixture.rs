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

    /// The server side: `main`, `feat/reef`, and pull request 7. One git
    /// process makes all of it, because the tests make many.
    pub fn origin(&self, name: &str) -> PathBuf {
        let path = self.path("origin").join(name);
        if path.exists() {
            return path;
        }
        fs::create_dir_all(&path).expect("a folder");
        self.git_in(&path, &["init", "-q", "--bare", "-b", "main"]);
        let file = |name: &str, text: &str| {
            format!("M 100644 inline {name}\ndata {}\n{text}\n", text.len())
        };
        let commit = |to: &str, text: &str, from: &str, files: &str| {
            let who = "Navgator Test <navgator@example.invalid> 1700000000 +0000";
            let size = text.len();
            format!("commit {to}\ncommitter {who}\ndata {size}\n{text}\n{from}{files}\n")
        };
        let first = [
            file("README.md", &format!("# {name}\n")),
            file("Cargo.toml", ""),
            file(".gitignore", "target\n.env\nlink\n"),
            file("file.txt", "start"),
        ];
        let from = "from refs/heads/main\n";
        let stream = [
            commit("refs/heads/main", "start", "", &first.concat()),
            commit(
                "refs/heads/feat/reef",
                "reef",
                from,
                &file("file.txt", "reef"),
            ),
            commit(
                "refs/pull/7/head",
                "proposal",
                from,
                &file("file.txt", "proposal"),
            ),
        ];
        let stream_file = self.path("stream");
        fs::write(&stream_file, stream.concat()).expect("written");
        let status = Command::new("git")
            .args(["fast-import", "--quiet"])
            .current_dir(&path)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(fs::File::open(&stream_file).expect("readable"))
            .status();
        assert!(status.expect("git runs").success());
        path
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
        let to = path.to_str().expect("text");
        let instead = format!("{key}={url}");
        self.git(".", &["clone", "-q", "-c", &instead, &url, to]);
        path
    }

    /// `code/<name>` with `.bare` and the worktree `main`.
    pub fn container_of(&self, name: &str) -> PathBuf {
        let path = self.path("code").join(name);
        fs::create_dir_all(&path).expect("a folder");
        self.git_in(&path, &["init", "-q", "--bare", "-b", "main", ".bare"]);
        let (key, url) = self.names(name);
        self.git_in(&path, &["config", &key, &url]);
        self.git_in(&path, &["remote", "add", "origin", &url]);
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
