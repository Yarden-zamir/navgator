//! Follows the user's own files: the config, the themes, the plugins, and the
//! tags and notes. What an editor or the command line saves there shows at once.

use super::{events::Stream, Bell, News, LATENCY};
use crate::{external, files::paths};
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
    thread,
    time::Duration,
};

/// An editor writes a file in several steps.
const SETTLE: Duration = Duration::from_millis(120);
const MANIFEST: &str = "plugin.toml";

/// What counts of the files, to tell news from noise: a plugin may write into
/// its own folder each time it runs, and we write the config ourselves.
#[derive(Default, PartialEq)]
struct Seen {
    config: Option<u64>,
    marks: [Option<u64>; 2],
    themes: BTreeMap<PathBuf, Option<u64>>,
    plugins: BTreeMap<PathBuf, Option<u64>>,
}

/// `None` for a file that is not there or that nobody can read.
fn print(path: &Path) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    fs::read(path).ok()?.hash(&mut hasher);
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
            plugins: plugins
                .map(|path| (path.clone(), print(&path.join(MANIFEST))))
                .collect(),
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
    let mut all = BTreeSet::new();
    all.extend(there(config));
    all.extend(there(user));
    all.extend(file.parent().and_then(there));
    all.extend(there(&config.join("themes")));
    all.extend(inside(&config.join("themes")).filter_map(|path| {
        let real = paths::real(&path);
        there(real.parent()?)
    }));
    all.extend(inside(&config.join(FOLDER)).filter_map(|path| there(&path)));
    // A folder covers what is below it.
    let covered = |path: &PathBuf| {
        path.ancestors()
            .skip(1)
            .any(|above| all.contains(&above.to_path_buf()))
    };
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
    thread::Builder::new()
        .name("navgator-config".to_string())
        .spawn(move || {
            let stream = watch(&watched, &send);
            // Something can have changed before the stream was there.
            let _ = send.send(News::Config);
            work(&host, &places, &news, &send, (watched, stream), seen);
        })
        .expect("the system starts a thread");
}

fn watch(folders: &[PathBuf], send: &Sender<News>) -> Option<Stream> {
    let send = send.clone();
    Stream::new(folders, LATENCY, None, move |events| {
        // The thread is gone only when nobody needs the news.
        let _ = send.send(News::Changed(events));
    })
}

fn work(
    host: &Weak<Host>,
    (config, user): &(PathBuf, PathBuf),
    news: &Receiver<News>,
    send: &Sender<News>,
    (mut watched, mut stream): (Vec<PathBuf>, Option<Stream>),
    mut seen: Seen,
) {
    while let Ok(News::Changed(_) | News::Config) = news.recv() {
        // Wait until it is quiet, so nobody reads half a file.
        loop {
            match news.recv_timeout(SETTLE) {
                Ok(News::Changed(_) | News::Config) => {}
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
            host.use_folder_plugins(external::discover(&config.join(FOLDER)));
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
            let _ = send.send(News::Config);
        }
    }
    drop(stream);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Mac;
    use navgator_core::starter;
    use std::{sync::Mutex, time::Instant};

    fn until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(60), "no {what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn what_an_editor_saves_shows() {
        let folder = tempfile::tempdir().expect("a folder");
        let place = |name: &str| folder.path().join(name);
        let config = place("config");
        let dotfiles = place("dotfiles");
        fs::create_dir_all(&config).expect("a folder");
        fs::create_dir_all(&dotfiles).expect("a folder");
        fs::write(dotfiles.join("nav.toml"), "sources = []\n").expect("written");
        std::os::unix::fs::symlink(dotfiles.join("nav.toml"), config.join(FILE)).expect("a link");

        let mac = Mac::at(place("home"), config.clone(), place("user"), place("cache"));
        let host = Host::start(Arc::new(mac), Vec::new());
        let news = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&news);
        host.on_change(move |change| heard.lock().expect("no panic").push(change.clone()));
        follow_config(&host, &config);
        let count = |wanted: &Change| {
            let news = news.lock().expect("no panic");
            news.iter().filter(|change| *change == wanted).count()
        };

        let text = "sources = []\n[look]\nsize = 20\n";
        fs::write(dotfiles.join("nav.toml"), text).expect("written");
        until("bigger text", || host.config().look.size == 20.);

        let id = navgator_core::item::ItemId::new("path:/code/reef");
        fs::create_dir_all(place("user")).expect("a folder");
        let marks = format!("{{\"{id}\": {{\"note\": \"from the shell\"}}}}");
        fs::write(place("user").join(MARKS), marks).expect("written");
        until("note", || host.marked(&id).note.is_some());

        fs::create_dir_all(config.join("themes")).expect("a folder");
        fs::write(config.join("themes/reef.toml"), "id = 1").expect("written");
        until("theme", || count(&Change::Themes) > 0);

        let made = starter::create(host.world().as_ref(), "reef").expect("it is made");
        let plugin = config.join(made);
        let info = || host.plugins().find(|info| info.id == "reef");
        until("plugin", || {
            info().is_some_and(|info| info.problem.is_none())
        });
        fs::write(plugin.join(MANIFEST), "id = \"reef\"\nname = 3\n").expect("written");
        until("problem", || {
            info().is_some_and(|info| info.problem.is_some())
        });

        // A plugin that writes beside its manifest is no news.
        let before = count(&Change::Plugins);
        fs::write(plugin.join("state.json"), "{}").expect("written");
        // The next real change comes after it.
        let text = "sources = []\n[look]\nsize = 21\n";
        fs::write(dotfiles.join("nav.toml"), text).expect("written");
        until("bigger text", || host.config().look.size == 21.);
        assert_eq!(count(&Change::Plugins), before);
        for bad in ["reef", "../reef"] {
            assert!(
                starter::create(host.world().as_ref(), bad).is_err(),
                "{bad}"
            );
        }
    }
}
