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
    io::{self, ErrorKind},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, PoisonError},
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
    pub fn own_home(product: &Product) -> String {
        format!("{}_HOME", product.id.to_uppercase())
    }

    pub fn new(product: &'static Product, first: First) -> Self {
        let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
        if let Some(all) = env::var_os(Self::own_home(product)).map(PathBuf::from) {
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
            Some(folder) => {
                paths::private(self.folder(place)).and_then(|()| paths::private(folder))
            }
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

/// Write it as a whole. A link, such as a config that lives in a dotfiles repo,
/// stays a link. With `closed`, only the user can read it.
fn write(path: &Path, text: &str, closed: bool) -> io::Result<()> {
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
    fs::create_dir_all(path.parent().ok_or(ErrorKind::InvalidInput)?)?;
    // A config that only its owner may read stays like that.
    let mode = if closed { Some(fs::Permissions::from_mode(0o600)) } else { old };
    paths::beside(&path, text.as_bytes(), mode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desk::{until, Desk},
        dice::cases,
    };
    use navgator_core::config::FILE;
    use std::{collections::BTreeMap, os::unix::fs::symlink, sync::mpsc, time::Duration};

    const FIRST: &str = "size = 15";
    const PLACES: [(Place, &str); 3] =
        [(Place::Config, "config"), (Place::User, "user"), (Place::Cache, "cache")];

    /// Two of them at one desk are two programs.
    fn mac(desk: &Desk) -> Mac {
        let [config, user, cache] = PLACES.map(|(_, name)| desk.path(name));
        Mac::at(&Product::BARE, |_| Ok(FIRST.to_string()), desk.path(""), config, user, cache)
    }

    // spec: docs/specs/user-data.md#1,6,7
    #[test]
    fn files_are_as_a_map_has_them() {
        const NAMES: [&str; 3] = ["a", "b/a", "b/c"];
        cases(60, |dice| {
            let desk = Desk::new();
            let (mac, mut map) = (mac(&desk), BTreeMap::<_, String>::new());
            for _ in 0..20 {
                let (at, name) = (dice.roll(3), *dice.pick(&NAMES));
                let ((place, folder), text) = (PLACES[at], dice.text("aé", 5));
                let file = format!("{folder}/{name}");
                let mut wrote = false;
                match dice.roll(6) {
                    0 => wrote = mac.write(place, name, &text).is_ok(),
                    1 => {
                        let add = &mut |had: Option<String>| Ok(had.unwrap_or_default() + &text);
                        mac.change(place, name, add).unwrap();
                        let old = map.get(&(at, name)).cloned().unwrap_or_default();
                        map.insert((at, name), old + &text);
                    }
                    2 => {
                        mac.remove(place, "b").unwrap();
                        map.retain(|(had, name), _| *had != at || !name.starts_with('b'));
                    }
                    3 => {
                        mac.clear_cache().unwrap();
                        map.retain(|(had, name), _| *had != 2 || *name == "a");
                    }
                    4 if map.contains_key(&(at, name)) => {
                        let made = mac.copy(place, name, "a").unwrap();
                        assert_eq!(made, !map.contains_key(&(at, "a")));
                        let text = map[&(at, name)].clone();
                        map.entry((at, "a")).or_insert(text);
                    }
                    // Someone opens what is there.
                    _ if map.contains_key(&(at, name)) => desk.set_mode(&file, 0o644),
                    _ => {}
                }
                if wrote {
                    map.insert((at, name), text);
                    let above = file.rsplit_once('/').unwrap().0;
                    let closed = [desk.mode(folder), desk.mode(above), desk.mode(&file)];
                    assert_eq!(closed == [0o700, 0o700, 0o600], at > 0, "{file}: {closed:?}");
                }
                for (at, (place, _)) in PLACES.into_iter().enumerate() {
                    for name in NAMES {
                        assert_eq!(mac.read(place, name).unwrap(), map.get(&(at, name)).cloned());
                    }
                    let inside =
                        ["b/a", "b/c"].into_iter().filter(|one| map.contains_key(&(at, one)));
                    let inside = inside.map(|name| &name[2..]).collect::<Vec<_>>();
                    let mut have = mac.list(place, "b").unwrap();
                    have.retain(|name| !name.ends_with(".lock"));
                    assert_eq!(have, inside);
                }
                let size = map.iter().filter(|((at, _), _)| *at == 2).map(|(_, text)| text.len());
                assert_eq!(mac.size(Place::Cache), size.sum::<usize>() as u64);
            }
        });
    }

    // spec: docs/specs/user-data.md#7
    #[test]
    fn a_link_stays_and_its_owner_decides() {
        let desk = Desk::new();
        let (mac, config) = (mac(&desk), desk.put("config/config.toml", ""));
        mac.remove(Place::Config, FILE).unwrap();
        symlink(desk.put("dotfiles/nav.toml", "old"), &config).unwrap();
        desk.set_mode("dotfiles/nav.toml", 0o640);
        mac.write(Place::Config, FILE, "new").unwrap();
        assert_eq!(desk.text("dotfiles/nav.toml").as_deref(), Some("new"));
        assert_eq!((config.is_symlink(), desk.mode("dotfiles/nav.toml")), (true, 0o640));
        assert_eq!(mac.list(Place::Config, "").unwrap(), [FILE]);
        let fails = |why: &str| {
            let problem = mac.write(Place::Config, FILE, "x").unwrap_err().to_string();
            assert!(problem.contains(why), "{problem}");
        };
        desk.set_mode("dotfiles/nav.toml", 0o444);
        fails("read-only");
        // The disk with the dotfiles is not there for a while.
        fs::rename(desk.path("dotfiles"), desk.path("away")).unwrap();
        fails("is a link to");
        crate::first_config(&mac).expect_err("this is no first start");
        assert_eq!(desk.text("away/nav.toml").as_deref(), Some("new"));
    }

    // spec: docs/specs/user-data.md#4
    #[test]
    fn changes_of_two_programs_add_up() {
        let desk = Desk::new();
        thread::scope(|scope| {
            for mac in [mac(&desk), mac(&desk)] {
                scope.spawn(move || {
                    let add = &mut |had: Option<String>| Ok(had.unwrap_or_default() + "x");
                    (0..100).for_each(|_| mac.change(Place::User, "count", add).unwrap());
                });
            }
        });
        let no = &mut |_| Err(Problem::new("no"));
        mac(&desk).change(Place::User, "count", no).expect_err("it says no");
        assert_eq!(desk.text("user/count").map(|all| all.len()), Some(200));
    }

    #[test]
    fn slow_or_bad_work_never_blocks_the_user() {
        let desk = Desk::new();
        let mac = mac(&desk);
        let queue = Arc::clone(&mac.queue);
        // Each worker has the queue, too.
        assert_eq!(Arc::strong_count(&queue), 2, "nobody works yet");
        let (stop, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        for _ in 0..WORKERS * 2 {
            let wait = Arc::clone(&wait);
            mac.spawn(false, Box::new(move || wait.held().recv().unwrap_or_default()));
        }
        until("worker", || {
            let queue = queue.0.held();
            queue.slow + queue.idle == WORKERS
        });
        let (done, urgent) = mpsc::channel();
        mac.spawn(true, Box::new(|| panic!("a bad plugin")));
        mac.spawn(true, Box::new(move || done.send(()).unwrap()));
        urgent.recv_timeout(Duration::from_secs(20)).expect("the urgent job ran");
        drop((stop, mac));
        until("end", || Arc::strong_count(&queue) == 1);
    }

    #[test]
    fn a_config_that_is_no_text_can_go_aside() {
        let desk = Desk::new();
        let mac = mac(&desk);
        for name in [None, Some("config.old.toml"), Some("config.old-2.toml")] {
            let old = [0xff, name.map_or(0, str::len) as u8];
            if name.is_some() {
                desk.put("config/config.toml", old);
            }
            assert_eq!(navgator_core::host::start_over(&mac).unwrap().as_deref(), name);
            if let Some(name) = name {
                assert_eq!(fs::read(mac.folder(Place::Config).join(name)).unwrap(), old);
            }
            assert_eq!(desk.text("config/config.toml").as_deref(), Some(FIRST));
        }
    }
}
