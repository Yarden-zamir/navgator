//! Work on a project: its scripts as actions, and the local server that runs
//! in its folder as a live preview.

mod scripts;
mod servers;

use crate::{awake::Awake, paths};
use navgator_core::{
    doc::{Block, Doc, Link, Row, Tone},
    item::{Icon, Item, ItemId, Site, State},
    plugin::{
        Action, Base, Batch, Effect, Info, Kind, Look, Outcome, Plugin, Scan, Sink, Step, Tab,
        Values,
    },
    problem::Problem,
    sync::Held,
};
use navgator_product::kind;
use scripts::Script;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

/// How often to ask the kernel who listens.
const BEAT: Duration = Duration::from_secs(3);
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

/// Its port and its folder.
type Server = (u16, PathBuf);

#[derive(Default)]
pub struct Dev {
    servers: Arc<servers::Servers>,
    /// Which servers have pages, by port and folder.
    pages: Mutex<HashMap<Server, bool>>,
    /// Those that ran at two questions in a row. The tests of a project start
    /// many that are gone in a moment. `None` while nobody follows them.
    steady: Arc<Mutex<Option<Vec<Server>>>>,
    known: Arc<Mutex<Known>>,
    awake: Awake,
}

fn item_of(port: u16, folder: &Path) -> Item {
    let url = format!("http://localhost:{port}/");
    let mut item =
        Item::new(ItemId::new(format!("server:{port}")), SERVER, format!("localhost:{port}"));
    item.url = Some(url.clone());
    // It runs on this Mac, in a folder of the user.
    item.site = Some(Site { url, trusted: true });
    item.on = vec![format!("path:{}", folder.display()).into()];
    item.about = Some(format!("Runs in {}", paths::show(folder)));
    item.facts.insert("port".to_string(), port.to_string());
    item.state = Some(State { tone: Tone::Good, text: "running".to_string() });
    item.part = true;
    item
}

/// A group holds many projects and has no scripts or server of its own.
fn folder_of(item: &Item) -> Option<&Path> {
    let fits = item.kind != kind::GROUP && !item.is_file();
    item.path.as_deref().filter(|_| fits).map(Path::new)
}

impl Plugin for Dev {
    fn info(&self) -> Info {
        Info {
            id: "dev".to_string(),
            name: "Development".to_string(),
            about: "Runs the scripts of a project (package.json, Cargo.toml, justfile, Makefile, mise.toml) and shows its local server (listening TCP ports, from libproc)".to_string(),
            icon: Icon::glyph("\u{f120}"),
            source: Info::no_options(),
            kinds: vec![Kind::new(SERVER, "Running server", "\u{f04b}")],
            ..Info::default()
        }
    }

    /// Bring the servers that run now, each with the project that it is from.
    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let home = paths::real(&paths::home());
        let steady = self.steady.held().clone();
        let running = steady.map_or_else(|| self.servers.running(&home), Ok);
        let cancel = sink.cancel.clone();
        // Nobody follows them for a command, and there someone waits.
        let quick = self.steady.held().is_none();
        let patience = if quick { servers::SHORT } else { servers::PATIENCE };
        sink.list(running.map(|running| {
            let mut known = self.pages.held().clone();
            known.retain(|server, _| running.contains(server));
            let new = running.iter().filter(|server| !known.contains_key(*server));
            let new = new.cloned().collect::<Vec<_>>();
            let ports = new.iter().map(|(port, _)| *port).collect::<Vec<_>>();
            // After a short wait, one that said nothing is asked again.
            let answers = new.into_iter().zip(servers::pages(&ports, patience, &cancel));
            known.extend(
                answers.filter_map(|(server, page)| {
                    Some((server, page.or((!quick).then_some(false))?))
                }),
            );
            let pages = running.iter().filter(|server| known.get(*server) == Some(&true));
            let items = pages.map(|(port, folder)| item_of(*port, folder)).collect();
            if !cancel.is_cancelled() {
                *self.pages.held() = known;
            }
            items
        }));
    }

    /// Servers come and go with the work.
    fn follow(&self, base: Base) {
        let (servers, steady) = (Arc::clone(&self.servers), Arc::clone(&self.steady));
        let home = paths::real(&paths::home());
        let mut before = None::<Vec<Server>>;
        self.awake.follow("navgator-servers", base, Some(BEAT), move |_| {
            let Ok(now) = servers.running(&home) else { return false };
            let before = before.replace(now.clone()).unwrap_or_else(|| now.clone());
            let both = now.into_iter().filter(|server| before.contains(server));
            let both = both.collect::<Vec<_>>();
            steady.held().replace(both.clone()).as_ref() != Some(&both)
        });
    }

    fn shown(&self) {
        self.awake.shown();
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        // What runs now says more than the public website.
        let tab = Tab::new(SERVER, "Local", "\u{f233}").rank(90).maybe();
        folder_of(item).map(|_| Tab { promote: true, ..tab }).into_iter().collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        sink.end_with(|out| {
            let sites = folder_of(item).map(|folder| self.servers.sites(folder, &out.cancel));
            let doc = doc(&sites.transpose()?.unwrap_or_default());
            doc.into_iter().for_each(|doc| out.put(doc));
            Ok(())
        });
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let Some(folder) = folder_of(item) else {
            return Vec::new();
        };
        let known = self.known.held();
        let scripts = known.scripts.get(folder).into_iter().flatten();
        scripts
            .zip(0..)
            .map(|(script, at)| {
                Action::new(&script.id(), &script.label, "\u{f04b}").rank(RANK - at)
            })
            .collect()
    }

    fn look(&self, item: &Item) -> Option<Look> {
        let folder = folder_of(item)?.to_path_buf();
        if !self.known.held().busy.insert(folder.clone()) {
            return None;
        }
        let known = Arc::clone(&self.known);
        Some(Box::new(move || {
            let found = scripts::find(&folder);
            let mut known = known.held();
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
        let effect = script.map(|script| Effect::Terminal {
            program: Some(script.program),
            args: script.args,
            folder: item.and_then(|item| item.path.clone()),
        });
        let gone = || {
            Problem::new("Cannot run the script").because("The project does not have it any more")
        };
        sink.finish(effect.map(|effect| Outcome::default().then(effect)).ok_or_else(gone));
    }
}

/// The first site live, and the others as rows above it.
fn doc(sites: &[String]) -> Option<Doc> {
    let (first, others) = sites.split_first()?;
    // It runs on this Mac, in a folder of the user.
    let site = Block::Site(Site { url: first.clone(), trusted: true });
    let rows = others
        .iter()
        .map(|url| Row::new("\u{f0ac}", url.trim_start_matches("http://")).to(Link::url(url)));
    let more = (!others.is_empty()).then(|| Block::rows("Also running", rows));
    Some(Doc::of(more.into_iter().chain([site])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{item::ItemId, memory::hear, plugin::Cancel};
    use std::{
        fs,
        io::{Read, Write},
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    fn item(folder: &Path, kind: &str) -> Item {
        let path = folder.to_string_lossy();
        Item { path: Some(path.to_string()), ..Item::new(ItemId::path(&path), kind, "acorn") }
    }

    fn look(dev: &Dev, item: &Item) -> Vec<Doc> {
        let heard = hear(&Cancel::default(), |sink| dev.preview(item, SERVER, sink));
        assert_eq!(heard.end(), &Ok(()));
        heard.items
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
        let run = |id: &str| {
            hear(&Cancel::default(), |sink| dev.run(Some(&item), id, &Values::new(), sink)).last()
        };
        let then = Effect::Terminal {
            program: Some("just".to_string()),
            args: vec!["build".to_string()],
            folder: item.path.clone(),
        };
        assert_eq!(run(&action.id), Ok(Step::Finished(Outcome::default().then(then))));
        assert!(run("run:just gone").is_err());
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
        let site = Block::Site(Site { url: format!("http://localhost:{port}/"), trusted: true });
        assert_eq!(look(&dev, &acorn), [Doc::of([site])]);
        let two = item(&other, kind::REPO);
        assert!(look(&dev, &two).is_empty(), "a name that only starts alike");
        drop(server);
        assert!(look(&Dev::default(), &acorn).is_empty());
    }
}
