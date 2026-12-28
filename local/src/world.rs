//! Threads, clock and files of this Mac.

use crate::run;
use navgator_core::{
    plugin::Cancel,
    problem::Problem,
    world::{Job, Place, World},
};
use std::{
    collections::VecDeque,
    env, fs,
    io::{ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

/// Enough for many slow programs at a time, few enough for a busy Mac.
const WORKERS: usize = 8;
/// These never take the last workers from what the user waits for.
const IN_THE_BACKGROUND: usize = 5;

#[derive(Default)]
struct Queue {
    urgent: VecDeque<Job>,
    later: VecDeque<Job>,
    /// Workers that run a job which nobody waits for.
    slow: usize,
    workers: usize,
    /// Workers that wait for a job.
    idle: usize,
    /// The world is gone.
    ended: bool,
}

pub struct Mac {
    home: PathBuf,
    config: PathBuf,
    user: PathBuf,
    cache: PathBuf,
    queue: Arc<(Mutex<Queue>, Condvar)>,
}

impl Default for Mac {
    fn default() -> Self {
        Self::new()
    }
}

impl Mac {
    /// `NAVGATOR_HOME` moves all files of navgator into one folder, for tests
    /// and experiments.
    pub fn new() -> Self {
        let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
        if let Some(all) = env::var_os("NAVGATOR_HOME").map(PathBuf::from) {
            return Self::at(
                home,
                all.join("config"),
                all.join("user"),
                all.join("cache"),
            );
        }
        let folder = |name: &str, usual: &str| {
            env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join(usual))
                .join("navgator")
        };
        let config = folder("XDG_CONFIG_HOME", ".config");
        let user = folder("XDG_STATE_HOME", ".local/state");
        let cache = folder("XDG_CACHE_HOME", ".cache");
        Self::at(home, config, user, cache)
    }

    pub(crate) fn at(home: PathBuf, config: PathBuf, user: PathBuf, cache: PathBuf) -> Self {
        let queue = Arc::default();
        Self {
            home,
            config,
            user,
            cache,
            queue,
        }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn folder(&self, place: Place) -> &Path {
        match place {
            Place::Config => &self.config,
            Place::User => &self.user,
            Place::Cache => &self.cache,
        }
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        let (queue, news) = &*self.queue;
        // A job of the host keeps the world, so none of them is left here.
        queue.lock().expect("no job panics with the lock").ended = true;
        news.notify_all();
    }
}

fn work((queue, news): &(Mutex<Queue>, Condvar)) {
    loop {
        let (job, slow) = {
            let mut queue = queue.lock().expect("no job panics with the lock");
            loop {
                if queue.ended {
                    return;
                }
                if let Some(job) = queue.urgent.pop_front() {
                    break (job, false);
                }
                if queue.slow < IN_THE_BACKGROUND {
                    if let Some(job) = queue.later.pop_front() {
                        queue.slow += 1;
                        break (job, true);
                    }
                }
                queue.idle += 1;
                queue = news.wait(queue).expect("no job panics with the lock");
                queue.idle -= 1;
            }
        };
        // A plugin that panics must not take a worker with it.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
        if result.is_err() {
            eprintln!("navgator: a job panicked");
        }
        if slow {
            queue.lock().expect("no job panics with the lock").slow -= 1;
            news.notify_all();
        }
    }
}

impl World for Mac {
    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_secs() as i64)
    }

    fn spawn(&self, urgent: bool, job: Job) {
        let (queue, news) = &*self.queue;
        let mut queue = queue.lock().expect("no job panics with the lock");
        if urgent {
            queue.urgent.push_back(job);
        } else {
            queue.later.push_back(job);
        }
        // The first jobs start the workers; `--help` needs none.
        let jobs = queue.urgent.len() + queue.later.len();
        if queue.workers < WORKERS && queue.idle < jobs {
            queue.workers += 1;
            let (number, shared) = (queue.workers, Arc::clone(&self.queue));
            thread::Builder::new()
                .name(format!("navgator-{number}"))
                .spawn(move || work(&shared))
                .expect("the system starts a thread");
        }
        news.notify_one();
    }

    fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
        let path = self.folder(place).join(name);
        let bad = |error: std::io::Error| {
            Problem::new(format!("Cannot read {}", path.display())).because(error)
        };
        match fs::read_to_string(&path) {
            Ok(text) => Ok(Some(text)),
            Err(error) if error.kind() == ErrorKind::NotFound => match lost(&path) {
                Some(error) => Err(bad(error)),
                None => Ok(None),
            },
            Err(error) => Err(bad(error)),
        }
    }

    fn first_config(&self) -> Result<String, Problem> {
        crate::first::text(self)
    }

    fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
        let path = self.folder(place).join(name);
        // Notes, lists and previews tell about private projects.
        let ready = match place {
            Place::Config => Ok(()),
            Place::User | Place::Cache => private(self.folder(place)),
        };
        let done = ready.and_then(|()| write(&path, text));
        done.map_err(|error| {
            Problem::new(format!("Cannot write {}", path.display())).because(error)
        })
    }

    fn change(
        &self,
        place: Place,
        name: &str,
        change: &mut dyn FnMut(Option<String>) -> Result<String, Problem>,
    ) -> Result<(), Problem> {
        // The file itself is replaced by each write, so the lock is on one
        // beside it. The system frees it when a program dies.
        let path = self.folder(place).join(format!("{name}.lock"));
        let bad = |error: std::io::Error| {
            Problem::new(format!("Cannot lock {}", path.display())).because(error)
        };
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(bad)?;
        }
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(bad)?;
        lock.lock().map_err(bad)?;
        let text = change(self.read(place, name)?)?;
        self.write(place, name, &text)
    }

    fn copy(&self, place: Place, from: &str, to: &str) -> Result<bool, Problem> {
        let [from, to] = [from, to].map(|name| self.folder(place).join(name));
        if fs::symlink_metadata(&to).is_ok() {
            return Ok(false);
        }
        fs::copy(&from, &to).map_err(|error| {
            Problem::new(format!("Cannot copy {}", from.display())).because(error)
        })?;
        Ok(true)
    }

    fn list(&self, place: Place, folder: &str) -> Result<Vec<String>, Problem> {
        let path = self.folder(place).join(folder);
        let bad = |error: std::io::Error| {
            Problem::new(format!("Cannot list {}", path.display())).because(error)
        };
        let entries = match fs::read_dir(&path) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(bad(error)),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(bad)?;
            // A link to a file counts as one: many keep their files elsewhere.
            if let (true, Ok(name)) = (entry.path().is_file(), entry.file_name().into_string()) {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    fn path(&self, place: Place, name: &str) -> Option<String> {
        let path = self.folder(place).join(name);
        Some(path.to_string_lossy().into_owned())
    }

    fn size(&self, place: Place) -> u64 {
        size(self.folder(place))
    }

    fn clear_cache(&self) -> Result<(), Problem> {
        let folder = self.folder(Place::Cache);
        let bad = |error: std::io::Error| {
            Problem::new("Cannot clear the cache").because(format!("{}: {error}", folder.display()))
        };
        let entries = match fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(bad(error)),
        };
        for entry in entries {
            let entry = entry.map_err(bad)?;
            // The files beside the folders are the socket and the lock of the
            // app that runs.
            if entry.file_type().map_err(bad)?.is_dir() {
                match fs::remove_dir_all(entry.path()) {
                    // A worker wrote a file meanwhile. It is a new one.
                    Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => {}
                    result => result.map_err(bad)?,
                }
            }
        }
        Ok(())
    }

    fn output(
        &self,
        program: &str,
        args: &[String],
        folder: Option<&str>,
        cancel: &Cancel,
    ) -> Result<String, Problem> {
        run::output(program, args, folder, cancel)
    }

    fn show_path(&self, path: &str) -> String {
        match Path::new(path).strip_prefix(&self.home) {
            Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.to_string(),
        }
    }
}

/// All files below a folder. What cannot be read counts as nothing.
fn size(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let facts = entry.metadata().ok()?;
            Some(if facts.is_dir() {
                size(&entry.path())
            } else {
                facts.len()
            })
        })
        .sum()
}

/// Why a link leads nowhere. Its target can be on a disk that is not there now,
/// so this is not the same as no file.
fn lost(path: &Path) -> Option<std::io::Error> {
    let target = fs::read_link(path).ok()?;
    let gone = !path.exists();
    gone.then(|| {
        let text = format!("It is a link to {}, which is not there", target.display());
        std::io::Error::new(ErrorKind::NotFound, text)
    })
}

/// A folder of ours that no other account of this Mac can look into.
fn private(folder: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let mode = fs::metadata(folder)?.permissions().mode();
    if mode & 0o077 != 0 {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Write next to the file, then move it into place. A link, such as a config
/// that lives in a dotfiles repo, stays a link.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if let Some(error) = lost(path) {
        return Err(error);
    }
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let old = fs::metadata(&path).ok().map(|facts| facts.permissions());
    // Moving a new file into its place would work, but its owner said no.
    if old.as_ref().is_some_and(fs::Permissions::readonly) {
        let text = "The file is read-only";
        return Err(std::io::Error::new(ErrorKind::PermissionDenied, text));
    }
    let folder = path.parent().ok_or(ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let new = folder.join(format!(".navgator-{}-{number}", std::process::id()));
    let result = fs::File::create(&new)
        .and_then(|mut file| {
            // A file that only its owner may read stays like that.
            if let Some(old) = old {
                file.set_permissions(old)?;
            }
            file.write_all(text.as_bytes())
        })
        .and_then(|()| fs::rename(&new, &path));
    if result.is_err() {
        // The first error counts; this only cleans up.
        let _ = fs::remove_file(&new);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    fn mac(folder: &Path) -> Mac {
        let place = |name| folder.join(name);
        Mac::at(
            folder.to_path_buf(),
            place("config"),
            place("user"),
            place("cache"),
        )
    }

    #[test]
    fn files_come_back_and_a_link_stays() {
        let folder = tempfile::tempdir().expect("a folder");
        let mac = mac(folder.path());
        assert_eq!(mac.read(Place::Cache, "a/b.json").expect("readable"), None);
        mac.write(Place::Cache, "a/b.json", "1").expect("writable");
        assert_eq!(
            mac.read(Place::Cache, "a/b.json")
                .expect("readable")
                .as_deref(),
            Some("1")
        );

        let real = folder.path().join("dotfiles.toml");
        fs::write(&real, "old").expect("writable");
        fs::create_dir_all(mac.folder(Place::Config)).expect("a folder");
        let link = mac.folder(Place::Config).join("config.toml");
        std::os::unix::fs::symlink(&real, &link).expect("a link");
        mac.write(Place::Config, "config.toml", "new")
            .expect("writable");
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&real).expect("readable"), "new");
        let show = |name: &str| mac.show_path(&folder.path().join(name).to_string_lossy());
        assert_eq!(show("x/y"), "~/x/y");
    }

    #[test]
    fn the_cache_goes_and_the_rest_stays() {
        let folder = tempfile::tempdir().expect("a folder");
        let mac = mac(folder.path());
        assert_eq!(mac.size(Place::Cache), 0);
        mac.clear_cache().expect("nothing to clear is fine");
        mac.write(Place::Cache, "items/a.json", "12345")
            .expect("writable");
        mac.write(Place::Cache, "app.lock", "").expect("writable");
        mac.write(Place::User, "marks.json", "{}")
            .expect("writable");
        assert_eq!(mac.size(Place::Cache), 5);
        mac.clear_cache().expect("it clears");
        assert_eq!(mac.size(Place::Cache), 0);
        let there = |place, name| mac.read(place, name).expect("readable").is_some();
        assert!(!there(Place::Cache, "items/a.json"));
        assert!(there(Place::Cache, "app.lock") && there(Place::User, "marks.json"));
    }

    #[test]
    fn a_folder_of_ours_has_its_files() {
        let folder = tempfile::tempdir().expect("a folder");
        let mac = mac(folder.path());
        let themes = |mac: &Mac| mac.list(Place::Config, "themes").expect("readable");
        assert!(themes(&mac).is_empty());
        for name in ["themes/b.toml", "themes/a.toml", "themes/more/c.toml"] {
            mac.write(Place::Config, name, "").expect("writable");
        }
        assert_eq!(themes(&mac), ["a.toml", "b.toml"]);
        let path = mac.path(Place::Config, "themes").expect("a Mac has paths");
        assert!(Path::new(&path).is_dir());
    }

    #[test]
    fn changes_of_two_programs_add_up() {
        let folder = tempfile::tempdir().expect("a folder");
        let one = Arc::new(mac(folder.path()));
        let two = Arc::new(mac(folder.path()));
        let workers = [one, Arc::clone(&two)].map(|mac| {
            thread::spawn(move || {
                for _ in 0..100 {
                    mac.change(Place::User, "count", &mut |text| {
                        let count = text.map_or(0, |text| text.parse::<u32>().expect("a number"));
                        Ok((count + 1).to_string())
                    })
                    .expect("it saves");
                }
            })
        });
        for worker in workers {
            worker.join().expect("it works");
        }
        let read = || two.read(Place::User, "count").expect("readable");
        assert_eq!(read().as_deref(), Some("200"));
        two.change(Place::User, "count", &mut |_| Err(Problem::new("no")))
            .expect_err("it says no");
        assert_eq!(read().as_deref(), Some("200"));
    }

    #[test]
    fn workers_come_with_the_first_job_and_go_with_the_world() {
        let folder = tempfile::tempdir().expect("a folder");
        let mac = mac(folder.path());
        let queue = Arc::clone(&mac.queue);
        // Each worker has the queue, too.
        assert_eq!(Arc::strong_count(&queue), 2, "nobody works yet");
        for _ in 0..WORKERS * 3 {
            let (done, wait) = mpsc::channel();
            mac.spawn(
                true,
                Box::new(move || done.send(()).expect("the test waits")),
            );
            wait.recv().expect("it ran");
        }
        assert!(Arc::strong_count(&queue) > 2);
        assert!(Arc::strong_count(&queue) <= 2 + WORKERS);
        drop(mac);
        while Arc::strong_count(&queue) > 1 {
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_link_without_its_target_is_no_missing_file() {
        let folder = tempfile::tempdir().expect("a folder");
        let mac = mac(folder.path());
        let dotfiles = folder.path().join("dotfiles");
        fs::create_dir_all(&dotfiles).expect("a folder");
        fs::create_dir_all(mac.folder(Place::Config)).expect("a folder");
        fs::write(dotfiles.join("nav.toml"), "mine").expect("written");
        let link = mac.folder(Place::Config).join("config.toml");
        std::os::unix::fs::symlink(dotfiles.join("nav.toml"), &link).expect("a link");

        // The disk with the dotfiles is not there for a while.
        let away = folder.path().join("away");
        fs::rename(&dotfiles, &away).expect("moved");
        let problem = mac.read(Place::Config, "config.toml").expect_err("lost");
        assert!(problem.to_string().contains("is a link to"), "{problem}");
        crate::first::config(&mac).expect_err("this is no first start");
        mac.write(Place::Config, "config.toml", "new")
            .expect_err("it would cut the link");
        fs::rename(&away, &dotfiles).expect("moved");
        let text = mac.read(Place::Config, "config.toml").expect("readable");
        assert_eq!(text.as_deref(), Some("mine"));
    }

    #[test]
    fn others_on_this_mac_cannot_look() {
        let folder = tempfile::tempdir().expect("a folder");
        let mac = mac(folder.path());
        let mode = |path: &Path| {
            let info = fs::metadata(path).expect("it is there");
            info.permissions().mode() & 0o777
        };
        fs::create_dir_all(mac.folder(Place::User)).expect("a folder");
        for place in [Place::User, Place::Cache] {
            mac.write(place, "a/b.json", "1").expect("written");
            assert_eq!(mode(mac.folder(place)), 0o700);
        }
        mac.write(Place::Config, "config.toml", "1")
            .expect("written");
        let file = mac.folder(Place::Config).join("config.toml");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("changed");
        mac.write(Place::Config, "config.toml", "2")
            .expect("written");
        assert_eq!(mode(&file), 0o600);
    }

    #[test]
    fn slow_work_never_blocks_the_user() {
        let folder = tempfile::tempdir().expect("a folder");
        let mac = mac(folder.path());
        let (stop, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        for _ in 0..WORKERS * 2 {
            let wait = Arc::clone(&wait);
            mac.spawn(
                false,
                Box::new(move || {
                    // It ends when the test drops the sender.
                    let _ = wait.lock().map(|wait| wait.recv());
                }),
            );
        }
        let (done, urgent) = mpsc::channel();
        mac.spawn(true, Box::new(|| panic!("a bad plugin")));
        mac.spawn(
            true,
            Box::new(move || done.send(()).expect("the test waits")),
        );
        urgent
            .recv_timeout(Duration::from_secs(5))
            .expect("the urgent job ran");
        drop(stop);
    }

    #[test]
    fn a_file_that_nobody_may_change_stays() {
        let folder = tempfile::tempdir().expect("a folder");
        let mac = mac(folder.path());
        fs::create_dir_all(mac.folder(Place::Config)).expect("a folder");
        let real = folder.path().join("nav.toml");
        fs::write(&real, "mine").expect("written");
        fs::set_permissions(&real, fs::Permissions::from_mode(0o444)).expect("changed");
        let link = mac.folder(Place::Config).join("config.toml");
        std::os::unix::fs::symlink(&real, &link).expect("a link");
        let problem = mac
            .write(Place::Config, "config.toml", "new")
            .expect_err("it is read-only");
        assert!(problem.to_string().contains("read-only"), "{problem}");
        assert_eq!(fs::read_to_string(&real).expect("readable"), "mine");
    }

    #[test]
    fn a_config_that_is_no_text_can_go_aside() {
        let folder = tempfile::tempdir().expect("a folder");
        let mac = mac(folder.path());
        let aside = || navgator_core::host::start_over(&mac).expect("it goes aside");
        assert_eq!(aside(), None, "there was none");
        let config = mac.folder(Place::Config);
        fs::create_dir_all(config).expect("a folder");
        for (bytes, name) in [
            (b"\xff\xfe\x80", "config.old.toml"),
            (b"\xff\xfe\x81", "config.old-2.toml"),
            (b"abc", "config.old-3.toml"),
        ] {
            fs::write(config.join("config.toml"), bytes).expect("written");
            assert_eq!(aside().as_deref(), Some(name));
            assert_eq!(fs::read(config.join(name)).expect("readable"), bytes);
            let new = fs::read_to_string(config.join("config.toml"));
            assert_eq!(new.expect("a text"), mac.first_config().expect("one"));
        }
    }
}
