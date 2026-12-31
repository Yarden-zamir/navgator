//! Follows the user's own files: the config, the themes, the plugins, and the
//! tags and notes. What an editor or the command line saves there shows at once.

use super::{start, stream, Stream};
use crate::{external, paths};
use navgator_core::{
    config::FILE,
    host::{Change, Host, KEPT, MARKS},
    starter::FOLDER,
    world::Place,
};
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap, BTreeSet},
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Weak,
    },
    time::Duration,
};

/// An editor writes a file in several steps.
const SETTLE: Duration = Duration::from_millis(120);
const MANIFEST: &str = "plugin.toml";

/// Something changed, or the host is gone.
enum News {
    Look,
    End,
}

/// Ends the thread when the host goes and takes its listeners with it.
struct Bell(Sender<News>);

impl Drop for Bell {
    fn drop(&mut self) {
        // Without the thread nobody watches, and nobody needs the news.
        let _ = self.0.send(News::End);
    }
}

fn watch(folders: &[PathBuf], send: &Sender<News>) -> Option<Stream> {
    let send = send.clone();
    stream(folders, None, move |_| drop(send.send(News::Look)))
}

/// What counts of the files, to tell news from noise: a plugin may write into
/// its own folder each time it runs, and we write the config ourselves.
#[derive(Default, PartialEq)]
struct Seen {
    config: Option<u64>,
    marks: [Option<u64>; 2],
    themes: BTreeMap<PathBuf, Option<u64>>,
    plugins: BTreeMap<PathBuf, Option<u64>>,
}

/// More than any config, list of notes or manifest has.
const LARGEST: u64 = 256 << 20;

/// `None` for a file that is not there or that nobody can read.
fn print(path: &Path) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    paths::read(path, LARGEST).ok()?.hash(&mut hasher);
    Some(hasher.finish())
}

fn inside(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path())
}

impl Seen {
    fn now(config: &Path, user: &Path) -> Self {
        let themes = inside(&config.join("themes"));
        let themes = themes.filter(|path| path.extension().is_some_and(|end| end == "toml"));
        let plugins = inside(&config.join(FOLDER)).filter(|path| path.is_dir());
        Self {
            config: print(&config.join(FILE)),
            marks: [MARKS, KEPT].map(|name| print(&user.join(name))),
            themes: themes.map(|path| (path.clone(), print(&path))).collect(),
            plugins: plugins.map(|path| (path.clone(), print(&path.join(MANIFEST)))).collect(),
        }
    }
}

/// The real folders to watch. The config is often a link into a repo with
/// dotfiles, and a plugin one into the place where it is made.
fn folders(config: &Path, user: &Path) -> Vec<PathBuf> {
    let there = |path: &Path| {
        let real = paths::real(path);
        let near = real.ancestors().find(|path| path.is_dir());
        near.map(Path::to_path_buf)
    };
    let file = paths::real(&config.join(FILE));
    let themes = config.join("themes");
    let one = [there(config), there(user), file.parent().and_then(there), there(&themes)];
    let mut all = BTreeSet::from_iter(one.into_iter().flatten());
    all.extend(inside(&themes).filter_map(|path| there(paths::real(&path).parent()?)));
    all.extend(inside(&config.join(FOLDER)).filter_map(|path| there(&path)));
    // A folder covers what is below it.
    let covered = |path: &PathBuf| path.ancestors().skip(1).any(|above| all.contains(above));
    all.iter().filter(|path| !covered(path)).cloned().collect()
}

/// Follow the files in the config folder until the host ends.
pub fn follow_config(host: &Arc<Host>, config: &Path) {
    let (send, news) = mpsc::channel();
    let bell = Bell(send.clone());
    // It rings when the host goes and drops its listeners.
    host.on_change(move |_| {
        let _ = &bell;
    });
    let user = host.world().path(Place::User, "").unwrap_or_default();
    let (host, config) = (Arc::downgrade(host), config.to_path_buf());
    let places = (config, PathBuf::from(user));
    let watched = folders(&places.0, &places.1);
    let seen = Seen::now(&places.0, &places.1);
    start("config", move || {
        let stream = watch(&watched, &send);
        // Something can have changed before the stream was there.
        let _ = send.send(News::Look);
        work(&host, &places, &news, &send, (watched, stream), seen);
    });
}

fn work(
    host: &Weak<Host>,
    (config, user): &(PathBuf, PathBuf),
    news: &Receiver<News>,
    send: &Sender<News>,
    (mut watched, mut stream): (Vec<PathBuf>, Option<Stream>),
    mut seen: Seen,
) {
    while let Ok(News::Look) = news.recv() {
        // Wait until it is quiet, so nobody reads half a file.
        loop {
            match news.recv_timeout(SETTLE) {
                Ok(News::Look) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Ok(News::End) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        let Some(host) = host.upgrade() else { return };
        let now = Seen::now(config, user);
        if now == seen {
            continue;
        }
        if now.plugins != seen.plugins {
            let built_in = host.plugins().filter(|info| info.folder.is_none());
            let taken = built_in.map(|info| info.id);
            host.use_folder_plugins(external::discover(&config.join(FOLDER), taken));
        }
        if now.themes != seen.themes {
            host.tell(&Change::Themes);
        }
        if now.marks != seen.marks {
            if let Err(problem) = host.reload_user() {
                host.tell(&Change::Trouble(problem));
            }
        }
        if now.config != seen.config {
            if let Err(problem) = host.reload_config() {
                host.tell(&Change::Trouble(problem));
            }
        }
        seen = now;
        let folders = folders(config, user);
        if folders != watched {
            stream = watch(&folders, send);
            watched = folders;
            // What changed before the new stream began came to nobody.
            let _ = send.send(News::Look);
        }
    }
    drop(stream);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Mac;
    use navgator_core::{item::ItemId, product::Product, starter, sync::Held};
    use std::{sync::Mutex, thread, time::Instant};

    fn wait(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !done() {
            assert!(Instant::now() < end, "{what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    // spec: docs/specs/settings.md#9
    #[test]
    fn what_an_editor_saves_shows() {
        let folder = tempfile::tempdir().expect("a folder");
        // The temp folder of a Mac is behind a link.
        let desk = folder.path().canonicalize().expect("it exists");
        let write = |name: &Path, text: &str| {
            let path = desk.join(name);
            fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
            fs::write(path, text).expect("written");
        };
        let config = desk.join("config");
        fs::create_dir_all(&config).expect("a folder");
        let save = |size: u8| {
            write(
                Path::new("dotfiles/nav.toml"),
                &format!("sources = []\n[look]\nsize = {size}\n"),
            );
        };
        save(19);
        std::os::unix::fs::symlink("../dotfiles/nav.toml", config.join(FILE)).expect("a link");
        let mac = Mac::at(
            &Product::BARE,
            |_| Ok(String::new()),
            desk.join("home"),
            config.clone(),
            desk.join("user"),
            desk.join("cache"),
        );
        let host = Host::start(Arc::new(mac), Vec::new());
        let news = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&news);
        host.on_change(move |change| heard.held().push(change.clone()));
        follow_config(&host, &config);
        let count = |wanted| news.held().iter().filter(|change| **change == wanted).count();

        save(20);
        wait("bigger text", || host.config().look.size == 20.);
        let id = ItemId::new("path:/code/reef");
        let marks = format!("{{\"{id}\": {{\"note\": \"from the shell\"}}}}");
        write(&Path::new("user").join(MARKS), &marks);
        wait("a note", || host.marked(&id).note.is_some());
        write(Path::new("config/themes/reef.toml"), "id = 1");
        wait("a theme", || count(Change::Themes) > 0);

        let made = starter::create(host.world().as_ref(), "reef").expect("it is made");
        let plugin = config.join(made);
        let info = || host.plugins().find(|info| info.id == "reef");
        wait("a plugin", || info().is_some_and(|info| info.problem.is_none()));
        write(&plugin.join(MANIFEST), "id = \"reef\"\nname = 3\n");
        wait("its problem", || info().is_some_and(|info| info.problem.is_some()));

        // A plugin that writes beside its manifest is no news. The next real
        // change comes after it.
        let before = count(Change::Plugins);
        write(&plugin.join("state.json"), "{}");
        save(21);
        wait("bigger text", || host.config().look.size == 21.);
        assert_eq!(count(Change::Plugins), before);
        for bad in ["reef", "../reef"] {
            assert!(starter::create(host.world().as_ref(), bad).is_err(), "{bad}");
        }
    }
}
