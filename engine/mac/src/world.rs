//! Threads, clock and files of this Mac.

// spec: docs/specs/user-data.md

use crate::{paths, run};
use navgator_core::{
    plugin::Cancel,
    problem::Problem,
    product::Product,
    sync::Held,
    world::{Job, Place, World},
};
use std::{
    collections::VecDeque,
    env, fs,
    io::{self, ErrorKind, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Condvar, Mutex, PoisonError,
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

/// The text of the first config, for a home folder with these things in it.
pub type First = fn(&Mac) -> Result<String, Problem>;

pub struct Mac {
    product: &'static Product,
    first: First,
    home: PathBuf,
    config: PathBuf,
    user: PathBuf,
    cache: PathBuf,
    queue: Arc<(Mutex<Queue>, Condvar)>,
}

impl Mac {
    /// `NAME_HOME` moves all files of a product into one folder, for tests and
    /// experiments.
    pub fn new(product: &'static Product, first: First) -> Self {
        let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
        let own = format!("{}_HOME", product.id.to_uppercase());
        if let Some(all) = env::var_os(own).map(PathBuf::from) {
            return Self::at(
                product,
                first,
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
                .join(product.id)
        };
        let config = folder("XDG_CONFIG_HOME", ".config");
        let user = folder("XDG_STATE_HOME", ".local/state");
        let cache = folder("XDG_CACHE_HOME", ".cache");
        Self::at(product, first, home, config, user, cache)
    }

    pub fn at(
        product: &'static Product,
        first: First,
        home: PathBuf,
        config: PathBuf,
        user: PathBuf,
        cache: PathBuf,
    ) -> Self {
        let queue = Arc::default();
        Self { product, first, home, config, user, cache, queue }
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

impl Mac {
    /// Older versions left some folders open, and not each of them gets a new
    /// file soon.
    pub fn close_folders(&self) {
        for place in [&self.cache, &self.user] {
            for entry in fs::read_dir(place).into_iter().flatten().flatten() {
                // A link leads to a folder that is not ours.
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    // The next write into it says what is wrong.
                    let _ = private(&entry.path());
                }
            }
        }
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        let (queue, news) = &*self.queue;
        // A job of the host keeps the world, so none of them is left here.
        queue.held().ended = true;
        news.notify_all();
    }
}

fn work((queue, news): &(Mutex<Queue>, Condvar)) {
    loop {
        let (job, slow) = {
            let mut queue = queue.held();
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
                queue = news.wait(queue).unwrap_or_else(PoisonError::into_inner);
                queue.idle -= 1;
            }
        };
        // A plugin that panics must not take a worker with it.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
        if result.is_err() {
            eprintln!("a job panicked");
        }
        if slow {
            queue.held().slow -= 1;
            news.notify_all();
        }
    }
}

impl World for Mac {
    fn product(&self) -> &'static Product {
        self.product
    }

    fn now(&self) -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
    }

    fn spawn(&self, urgent: bool, job: Job) {
        let (queue, news) = &*self.queue;
        let mut queue = queue.held();
        let line = if urgent { &mut queue.urgent } else { &mut queue.later };
        line.push_back(job);
        // The first jobs start the workers; `--help` needs none.
        let jobs = queue.urgent.len() + queue.later.len();
        if queue.workers < WORKERS && queue.idle < jobs {
            queue.workers += 1;
            let (number, shared) = (queue.workers, Arc::clone(&self.queue));
            thread::Builder::new()
                .name(format!("worker-{number}"))
                .spawn(move || work(&shared))
                .expect("the system starts a thread");
        }
        news.notify_one();
    }

    fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
        let path = self.folder(place).join(name);
        let text = match fs::read_to_string(&path) {
            Err(error) if error.kind() == ErrorKind::NotFound => lost(&path).map_or(Ok(None), Err),
            text => text.map(Some),
        };
        text.map_err(cannot("read", &path))
    }

    fn first_config(&self) -> Result<String, Problem> {
        (self.first)(self)
    }

    fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
        let path = self.folder(place).join(name);
        // Notes, lists and previews tell about private projects.
        let closed = place != Place::Config;
        let ready = match path.parent().filter(|_| closed) {
            // Each by itself, so that an open one above gives nothing away.
            Some(folder) => private(self.folder(place)).and_then(|()| private(folder)),
            None => Ok(()),
        };
        let done = ready.and_then(|()| write(&path, text, closed));
        done.map_err(cannot("write", &path))
    }

    fn remove(&self, place: Place, name: &str) -> Result<(), Problem> {
        let path = self.folder(place).join(name);
        let done = match fs::symlink_metadata(&path) {
            Ok(about) if about.is_dir() => fs::remove_dir_all(&path),
            Ok(_) => fs::remove_file(&path),
            Err(error) => Err(error),
        };
        match done {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(cannot("remove", &path)(error))
            }
            _ => Ok(()),
        }
    }

    fn change(
        &self,
        place: Place,
        name: &str,
        change: &mut dyn FnMut(Option<String>) -> Result<String, Problem>,
    ) -> Result<(), Problem> {
        // The file itself is replaced by each write, so the lock is on one
        // beside it.
        let path = self.folder(place).join(format!("{name}.lock"));
        let _lock = lock(&path).map_err(cannot("lock", &path))?;
        let old = self.read(place, name)?;
        let text = change(old.clone())?;
        match old.is_some_and(|old| old == text) {
            true => Ok(()),
            false => self.write(place, name, &text),
        }
    }

    fn copy(&self, place: Place, from: &str, to: &str) -> Result<bool, Problem> {
        let [from, to] = [from, to].map(|name| self.folder(place).join(name));
        if fs::symlink_metadata(&to).is_ok() {
            return Ok(false);
        }
        fs::copy(&from, &to).map(|_| true).map_err(cannot("copy", &from))
    }

    fn list(&self, place: Place, folder: &str) -> Result<Vec<String>, Problem> {
        let path = self.folder(place).join(folder);
        let entries = paths::entries(&path).map_err(cannot("list", &path))?;
        // A link to a file counts as one: many keep their files elsewhere.
        let files = entries.iter().filter(|entry| entry.path().is_file());
        let mut names =
            files.filter_map(|file| file.file_name().into_string().ok()).collect::<Vec<_>>();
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
        let bad = |error: io::Error| {
            Problem::new("Cannot clear the cache").because(format!("{}: {error}", folder.display()))
        };
        for entry in paths::entries(folder).map_err(bad)? {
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
        paths::show_in(&self.home, Path::new(path))
    }
}

/// What did not work with this file.
pub fn cannot<'a>(what: &'a str, path: &'a Path) -> impl Fn(io::Error) -> Problem + Copy + 'a {
    move |error| Problem::new(format!("Cannot {what} {}", path.display())).because(error)
}

/// Wait until no other program has this file open like this. The system frees
/// it when the program that has it dies.
fn lock(path: &Path) -> io::Result<fs::File> {
    fs::create_dir_all(path.parent().ok_or(ErrorKind::InvalidInput)?)?;
    let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    file.lock()?;
    Ok(file)
}

/// All files below a folder. What cannot be read counts as nothing.
fn size(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let facts = entry.metadata().ok()?;
            Some(if facts.is_dir() { size(&entry.path()) } else { facts.len() })
        })
        .sum()
}

/// Why a link leads nowhere. Its target can be on a disk that is not there now,
/// so this is not the same as no file.
fn lost(path: &Path) -> Option<io::Error> {
    let target = fs::read_link(path).ok()?;
    let text = format!("It is a link to {}, which is not there", target.display());
    (!path.exists()).then(|| io::Error::new(ErrorKind::NotFound, text))
}

/// A folder of ours that no other account of this Mac can look into.
fn private(folder: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    let mode = fs::metadata(folder)?.permissions().mode();
    if mode & 0o077 != 0 {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Write next to the file, then move it into place. A link, such as a config
/// that lives in a dotfiles repo, stays a link. With `closed`, only the user can
/// read it.
fn write(path: &Path, text: &str, closed: bool) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if let Some(error) = lost(path) {
        return Err(error);
    }
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let old = fs::metadata(&path).ok().map(|facts| facts.permissions());
    // Moving a new file into its place would work, but its owner said no.
    if old.as_ref().is_some_and(fs::Permissions::readonly) {
        let text = "The file is read-only";
        return Err(io::Error::new(ErrorKind::PermissionDenied, text));
    }
    let folder = path.parent().ok_or(ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let new = folder.join(format!(".new-{}-{number}", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(if closed { 0o600 } else { 0o666 });
    let result = options
        .open(&new)
        .and_then(|mut file| {
            // A file that only its owner may read stays like that.
            if let Some(old) = old.filter(|_| !closed) {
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
    use std::{os::unix::fs::symlink, sync::mpsc, time::Duration};

    /// A Mac with a folder of its own.
    struct Home {
        mac: Mac,
        folder: tempfile::TempDir,
    }

    /// Two of them at one folder are two programs.
    fn mac(folder: &Path) -> Mac {
        let place = |name| folder.join(name);
        let first = |_: &Mac| Ok("[look]\nsize = 15\n".to_string());
        Mac::at(
            &Product::BARE,
            first,
            folder.to_path_buf(),
            place("config"),
            place("user"),
            place("cache"),
        )
    }

    impl Home {
        fn new() -> Self {
            let folder = tempfile::tempdir().expect("a folder");
            fs::create_dir(folder.path().join("config")).expect("a folder");
            Self { mac: mac(folder.path()), folder }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.folder.path().join(name)
        }

        /// The config is a link to this file, as with dotfiles.
        fn link(&self, to: &str, text: &str) -> PathBuf {
            let real = self.path(to);
            fs::create_dir_all(real.parent().expect("a parent")).expect("a folder");
            fs::write(&real, text).expect("written");
            symlink(&real, self.path(CONFIG)).expect("a link");
            real
        }

        fn write(&self, place: Place, name: &str, text: &str) {
            self.mac.write(place, name, text).expect("written");
        }

        fn read(&self, place: Place, name: &str) -> Option<String> {
            self.mac.read(place, name).expect("readable")
        }
    }

    const CONFIG: &str = "config/config.toml";

    // spec: docs/specs/user-data.md#7
    #[test]
    fn files_come_back_and_a_link_stays() {
        let home = Home::new();
        assert_eq!(home.read(Place::Cache, "a/b.json"), None);
        home.write(Place::Cache, "a/b.json", "1");
        assert_eq!(home.read(Place::Cache, "a/b.json").as_deref(), Some("1"));
        let real = home.link("dotfiles.toml", "old");
        home.write(Place::Config, "config.toml", "new");
        assert!(home.path(CONFIG).is_symlink());
        assert_eq!(fs::read_to_string(&real).expect("readable"), "new");
        assert_eq!(home.mac.show_path(&home.path("x/y").to_string_lossy()), "~/x/y");
        // Moving a new file into its place would work, but its owner said no.
        fs::set_permissions(&real, fs::Permissions::from_mode(0o444)).expect("changed");
        let problem = home.mac.write(Place::Config, "config.toml", "x").expect_err("read-only");
        assert!(problem.to_string().contains("read-only"), "{problem}");
        assert_eq!(fs::read_to_string(&real).expect("readable"), "new");
    }

    #[test]
    fn a_link_without_its_target_is_no_missing_file() {
        let home = Home::new();
        home.link("dotfiles/nav.toml", "mine");
        // The disk with the dotfiles is not there for a while.
        fs::rename(home.path("dotfiles"), home.path("away")).expect("moved");
        let problem = home.mac.read(Place::Config, "config.toml").expect_err("lost");
        assert!(problem.to_string().contains("is a link to"), "{problem}");
        crate::first_config(&home.mac).expect_err("this is no first start");
        home.mac.write(Place::Config, "config.toml", "new").expect_err("it would cut the link");
        fs::rename(home.path("away"), home.path("dotfiles")).expect("moved");
        assert_eq!(home.read(Place::Config, "config.toml").as_deref(), Some("mine"));
    }

    #[test]
    fn one_file_or_folder_goes_and_a_missing_one_is_no_mistake() {
        let home = Home::new();
        for name in ["items/a.json", "items/b.json", "tabs/c.json"] {
            home.write(Place::Cache, name, "1");
        }
        for name in ["items/a.json", "tabs", "tabs", "never"] {
            home.mac.remove(Place::Cache, name).expect("gone");
        }
        assert_eq!(home.mac.list(Place::Cache, "items").expect("readable"), ["b.json"]);
        assert!(!home.path("cache/tabs").exists());
    }

    // spec: docs/specs/user-data.md#1
    #[test]
    fn the_cache_goes_and_the_rest_stays() {
        let home = Home::new();
        let size = || home.mac.size(Place::Cache);
        assert_eq!(size(), 0);
        home.mac.clear_cache().expect("nothing to clear is fine");
        home.write(Place::Cache, "items/a.json", "12345");
        home.write(Place::Cache, "app.lock", "");
        home.write(Place::User, "marks.json", "{}");
        assert_eq!(size(), 5);
        home.mac.clear_cache().expect("it clears");
        assert_eq!(size(), 0);
        assert_eq!(home.read(Place::Cache, "items/a.json"), None);
        assert!(home.read(Place::Cache, "app.lock").is_some());
        assert!(home.read(Place::User, "marks.json").is_some());
    }

    #[test]
    fn a_folder_of_ours_has_its_files() {
        let home = Home::new();
        let themes = || home.mac.list(Place::Config, "themes").expect("readable");
        assert!(themes().is_empty());
        for name in ["themes/b.toml", "themes/a.toml", "themes/more/c.toml"] {
            home.write(Place::Config, name, "");
        }
        let link = home.path("config/themes/c.toml");
        symlink(home.path("config/themes/b.toml"), link).expect("a link");
        assert_eq!(themes(), ["a.toml", "b.toml", "c.toml"]);
        let path = home.mac.path(Place::Config, "themes").expect("a Mac has paths");
        assert!(Path::new(&path).is_dir());
    }

    // spec: docs/specs/user-data.md#4
    #[test]
    fn changes_of_two_programs_add_up() {
        let home = Home::new();
        thread::scope(|scope| {
            for mac in [mac(home.folder.path()), mac(home.folder.path())] {
                scope.spawn(move || {
                    for _ in 0..100 {
                        let mut add = |text: Option<String>| {
                            let count = text.map_or(0, |text| text.parse().expect("a number"));
                            Ok((count + 1_u32).to_string())
                        };
                        mac.change(Place::User, "count", &mut add).expect("it saves");
                    }
                });
            }
        });
        let no = &mut |_| Err(Problem::new("no"));
        home.mac.change(Place::User, "count", no).expect_err("it says no");
        assert_eq!(home.read(Place::User, "count").as_deref(), Some("200"));
    }

    // spec: docs/specs/user-data.md#6
    #[test]
    fn others_on_this_mac_cannot_look() {
        let home = Home::new();
        let mode = |name: &str| {
            fs::metadata(home.path(name)).expect("it is there").permissions().mode() & 0o777
        };
        // One is there already, and open.
        fs::create_dir_all(home.path("user")).expect("a folder");
        home.write(Place::User, "a/b.json", "1");
        home.write(Place::Cache, "a/b.json", "1");
        assert_eq!((mode("user"), mode("cache")), (0o700, 0o700));
        // Each folder and file is closed, also when someone opens the one above.
        assert_eq!((mode("user/a"), mode("user/a/b.json")), (0o700, 0o600));
        assert_eq!((mode("cache/a"), mode("cache/a/b.json")), (0o700, 0o600));
        let open = |name: &str, mode| {
            fs::set_permissions(home.path(name), fs::Permissions::from_mode(mode))
                .expect("changed");
        };
        open("cache/a", 0o755);
        open("cache/a/b.json", 0o644);
        home.mac.close_folders();
        assert_eq!(mode("cache/a"), 0o700, "one of an older version");
        home.write(Place::Cache, "a/b.json", "2");
        assert_eq!(mode("cache/a/b.json"), 0o600);
        home.write(Place::Config, "config.toml", "1");
        fs::set_permissions(home.path(CONFIG), fs::Permissions::from_mode(0o600)).expect("changed");
        home.write(Place::Config, "config.toml", "2");
        assert_eq!(mode(CONFIG), 0o600);
    }

    #[test]
    fn workers_come_with_the_first_job_and_go_with_the_world() {
        let Home { mac, folder: _folder } = Home::new();
        let queue = Arc::clone(&mac.queue);
        // Each worker has the queue, too.
        assert_eq!(Arc::strong_count(&queue), 2, "nobody works yet");
        for _ in 0..WORKERS * 3 {
            let (done, wait) = mpsc::channel();
            mac.spawn(true, Box::new(move || done.send(()).expect("the test waits")));
            wait.recv().expect("it ran");
        }
        assert!((3..=2 + WORKERS).contains(&Arc::strong_count(&queue)));
        drop(mac);
        while Arc::strong_count(&queue) > 1 {
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn slow_work_never_blocks_the_user() {
        let home = Home::new();
        let (stop, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        for _ in 0..WORKERS * 2 {
            let wait = Arc::clone(&wait);
            // It ends when the test drops the sender.
            home.mac.spawn(false, Box::new(move || wait.held().recv().unwrap_or_default()));
        }
        // Each worker has a job or waits for one that is urgent.
        let ready = || {
            let queue = home.mac.queue.0.held();
            queue.slow + queue.idle
        };
        let start = std::time::Instant::now();
        while ready() < WORKERS {
            assert!(start.elapsed() < Duration::from_secs(60), "the workers start");
            thread::sleep(Duration::from_millis(1));
        }
        let (done, urgent) = mpsc::channel();
        home.mac.spawn(true, Box::new(|| panic!("a bad plugin")));
        home.mac.spawn(true, Box::new(move || done.send(()).expect("the test waits")));
        urgent.recv_timeout(Duration::from_secs(5)).expect("the urgent job ran");
        drop(stop);
    }

    #[test]
    fn a_config_that_is_no_text_can_go_aside() {
        let home = Home::new();
        let aside = || navgator_core::host::start_over(&home.mac).expect("it goes aside");
        assert_eq!(aside(), None, "there was none");
        for (bytes, name) in [
            (b"\xff\xfe\x80", "config.old.toml"),
            (b"\xff\xfe\x81", "config.old-2.toml"),
            (b"abc", "config.old-3.toml"),
        ] {
            fs::write(home.path(CONFIG), bytes).expect("written");
            assert_eq!(aside().as_deref(), Some(name));
            assert_eq!(fs::read(home.path("config").join(name)).expect("readable"), bytes);
            assert_eq!(home.read(Place::Config, "config.toml"), home.mac.first_config().ok());
        }
    }
}
