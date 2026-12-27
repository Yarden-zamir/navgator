//! Work on a project: its scripts as actions, and the local server that runs
//! in its folder as a live preview.

mod scripts;
mod servers;

use navgator_core::{
    doc::{Block, Doc, Link, Row, Tone},
    item::{kind, Icon, Item, Site},
    plugin::{Action, Effect, Info, Load, Look, Outcome, Plugin, Sink, Step, Tab, Values},
    problem::Problem,
};
use scripts::Script;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

const SERVER: &str = "server";
/// Below the apps, above what only shows with a search.
const RANK: i32 = 200;

/// The scripts of the projects that someone looked at.
#[derive(Default)]
struct Known {
    scripts: HashMap<PathBuf, Vec<Script>>,
    /// Someone reads the files of these now. macOS can hold that up until the
    /// user allows it, and one reader who waits is enough.
    busy: HashSet<PathBuf>,
}

#[derive(Default)]
pub struct Dev {
    servers: servers::Servers,
    known: Arc<Mutex<Known>>,
}

fn lock(known: &Mutex<Known>) -> MutexGuard<'_, Known> {
    known.lock().expect("no thread panics with the lock")
}

/// A group holds many projects and has no scripts or server of its own.
fn folder_of(item: &Item) -> Option<&Path> {
    let fits = item.kind != kind::GROUP && item.kind != kind::FILE;
    item.path.as_deref().filter(|_| fits).map(Path::new)
}

impl Plugin for Dev {
    fn info(&self) -> Info {
        Info {
            id: "dev".to_string(),
            name: "Development".to_string(),
            about: "Runs the scripts of a project and shows its local server".to_string(),
            icon: Some(Icon::Glyph("\u{f120}".to_string())),
            ..Info::default()
        }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        folder_of(item)
            .map(|_| Tab {
                id: SERVER.to_string(),
                title: "Local".to_string(),
                icon: Some(Icon::Glyph("\u{f233}".to_string())),
                // What runs now says more than the public website.
                rank: 90,
                load: Load::Auto,
                promote: true,
                maybe: true,
            })
            .into_iter()
            .collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        let found = folder_of(item).map(|folder| self.servers.sites(folder, &sink.cancel));
        let doc = match found {
            None => Ok(None),
            Some(sites) => sites.map(|sites| doc(&sites)),
        };
        sink.done(doc.map(|doc| {
            if let Some(doc) = doc {
                sink.put(doc);
            }
        }));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let Some(folder) = folder_of(item) else {
            return Vec::new();
        };
        let known = lock(&self.known);
        let scripts = known.scripts.get(folder).into_iter().flatten();
        scripts
            .enumerate()
            .map(|(at, script)| Action {
                rank: RANK - at as i32,
                ..Action::new(&script.id(), &script.label, "\u{f04b}")
            })
            .collect()
    }

    fn look(&self, item: &Item) -> Option<Look> {
        let folder = folder_of(item)?.to_path_buf();
        if !lock(&self.known).busy.insert(folder.clone()) {
            return None;
        }
        let known = Arc::clone(&self.known);
        Some(Box::new(move || {
            let found = scripts::find(&folder);
            let mut known = lock(&known);
            known.busy.remove(&folder);
            let before = known.scripts.get(&folder);
            let news = before.map_or(!found.is_empty(), |before| *before != found);
            known.scripts.insert(folder, found);
            news
        }))
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        // Read the files again: the script may have changed since the list.
        let folder = item.and_then(folder_of);
        let script = folder.and_then(|folder| {
            let mut scripts = scripts::find(folder).into_iter();
            scripts.find(|script| script.id() == action)
        });
        let (Some(folder), Some(script)) = (folder, script) else {
            return sink.done(Err(Problem::new("Cannot run the script")
                .because("The project does not have it any more")));
        };
        sink.put(Step::Finished(Outcome {
            then: Some(Effect::Terminal {
                program: Some(script.program),
                args: script.args,
                folder: Some(folder.to_string_lossy().into_owned()),
            }),
            ..Outcome::default()
        }));
        sink.done(Ok(()));
    }
}

/// The first site live, and the others as rows above it.
fn doc(sites: &[String]) -> Option<Doc> {
    let (first, others) = sites.split_first()?;
    let site = Block::Site(Site {
        url: first.clone(),
        // It runs on this Mac, in a folder of the user.
        trusted: true,
    });
    let rows = others
        .iter()
        .map(|url| Row {
            icon: Some(Icon::Glyph("\u{f0ac}".to_string())),
            text: url.trim_start_matches("http://").to_string(),
            about: None,
            tone: Tone::Plain,
            to: Some(Link::Url(url.clone())),
        })
        .collect::<Vec<_>>();
    let more = (!rows.is_empty()).then(|| Block::Rows {
        title: Some("Also running".to_string()),
        rows,
    });
    Some(Doc::of(more.into_iter().chain([site])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{
        item::ItemId,
        plugin::{Cancel, Event},
    };
    use std::{
        fs,
        io::{Read, Write},
        process::{Command, Stdio},
        sync::{Arc, Mutex},
        thread,
        time::{Duration, Instant},
    };

    fn item(folder: &Path, kind: &str) -> Item {
        let path = folder.to_string_lossy();
        let mut item = Item::new(ItemId::path(&path), kind, "acorn");
        item.path = Some(path.into_owned());
        item
    }

    fn look(dev: &Dev, item: &Item) -> Vec<Doc> {
        let docs = Arc::new(Mutex::new(Vec::new()));
        let put = Arc::clone(&docs);
        let sink = Sink::new(Cancel::default(), move |event| match event {
            Event::Item(doc) => put.lock().expect("the lock is fine").push(doc),
            Event::Done(result) => result.expect("no problem"),
        });
        dev.preview(item, SERVER, sink);
        let docs = docs.lock().expect("the lock is fine").clone();
        docs
    }

    #[test]
    fn a_script_runs_in_the_folder_of_the_project() {
        let folder = tempfile::tempdir().expect("a folder");
        fs::write(folder.path().join("justfile"), "build:\n  true\n").expect("writable");
        let (dev, item) = (Dev::default(), item(folder.path(), kind::REPO));
        assert!(dev.actions(&item).is_empty(), "nobody read the files yet");
        let look = dev.look(&item).expect("there is something to read");
        assert!(dev.look(&item).is_none(), "one reader is enough");
        assert!(look(), "there is news");
        assert!(!dev.look(&item).expect("the files can change")());
        let action = dev.actions(&item).remove(0);
        assert_eq!(action.label, "just build");
        let steps = Arc::new(Mutex::new(Vec::new()));
        let put = Arc::clone(&steps);
        let sink = Sink::new(Cancel::default(), move |event| {
            if let Event::Item(step) = event {
                put.lock().expect("the lock is fine").push(step);
            }
        });
        dev.run(Some(&item), &action.id, &Values::new(), sink);
        let steps = steps.lock().expect("the lock is fine");
        let [Step::Finished(outcome)] = &steps[..] else {
            panic!("one step: {steps:?}");
        };
        assert_eq!(
            outcome.then,
            Some(Effect::Terminal {
                program: Some("just".to_string()),
                args: vec!["build".to_string()],
                folder: item.path.clone(),
            })
        );
        drop(steps);
        let group = self::item(folder.path(), kind::GROUP);
        assert!(dev.actions(&group).is_empty() && dev.tabs(&group).is_empty());
        assert!(dev.look(&group).is_none());
    }

    /// This test program, started again in another folder, is the server.
    #[test]
    fn serve() {
        let Ok(answer) = std::env::var("NAVGATOR_TEST_SERVER") else {
            return;
        };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        fs::write("port", port.to_string()).expect("writable");
        for stream in listener.incoming().take(20) {
            let mut stream = stream.expect("a caller");
            let _ = stream.read(&mut [0; 1024]);
            let _ = stream.write_all(answer.as_bytes());
        }
    }

    struct Server(std::process::Child);

    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn serve_in(folder: &Path, answer: &str) -> (Server, String) {
        let child = Command::new(std::env::current_exe().expect("this program"))
            .args(["--exact", "dev::tests::serve"])
            .env("NAVGATOR_TEST_SERVER", answer)
            .current_dir(folder)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("it starts");
        let server = Server(child);
        let start = Instant::now();
        loop {
            match fs::read_to_string(folder.join("port")) {
                Ok(port) if !port.is_empty() => return (server, port),
                _ => {
                    assert!(start.elapsed() < Duration::from_secs(20), "it listens");
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }

    #[test]
    fn the_server_of_a_folder_is_a_live_preview() {
        let root = tempfile::tempdir().expect("a folder");
        let make = |name: &str| {
            let path = root.path().join(name);
            fs::create_dir_all(&path).expect("a folder");
            path
        };
        let (web, api, other) = (make("acorn/web"), make("acorn/api"), make("acorn-two"));
        let page = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n\r\n<title>x</title>";
        let json = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{}";
        let (server, port) = serve_in(&web, page);
        let _api = serve_in(&api, json);
        let dev = Dev::default();
        let acorn = item(&root.path().join("acorn"), kind::REPO);
        assert!(dev.tabs(&acorn)[0].maybe);
        let site = Block::Site(Site {
            url: format!("http://localhost:{port}/"),
            trusted: true,
        });
        assert_eq!(look(&dev, &acorn), [Doc::of([site])]);
        let two = item(&other, kind::REPO);
        assert!(look(&dev, &two).is_empty(), "a name that only starts alike");
        drop(server);
        assert!(look(&Dev::default(), &acorn).is_empty());
    }
}
