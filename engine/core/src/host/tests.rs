//! The host on a made-up world, where jobs wait until the test lets them run.

use super::{items::PATIENCE, *};
use crate::{
    catalog::Mark,
    config::{Arrangement, FILE},
    dice::cases,
    doc::{Block, Doc},
    item::{Item, ItemId},
    memory::{Memory, NOW},
    plugin::{Action, Batch, Field, FieldKind, Look, Outcome, Step, Tab, Values},
    popup::Popup,
    tests::items,
    user::new_preview,
    world,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicI64, Ordering::SeqCst},
};

/// A plugin with one of everything.
#[derive(Default)]
pub struct Fake {
    pub info: Info,
    /// The lines of [`items`] that it has. Without any, each look fails.
    brings: Mutex<String>,
    /// What it was asked to look at, with the text of a search.
    asked: Mutex<Vec<(Scan, String)>>,
    /// The test answers in its place.
    waits: bool,
    sinks: Mutex<Vec<Sink<Batch>>>,
    /// It offers one more action after a look.
    known: Arc<AtomicBool>,
    /// What it was told to do, and the way to say how that ends.
    pub ran: Mutex<Vec<(String, Sink<Step>)>>,
    base: Mutex<Option<Base>>,
}

pub fn fake(id: &str, brings: &str) -> Fake {
    let kinds = vec![
        Kind::new("repo", "Repo", "").far(),
        Kind::new("branch", "Branch", "").brief(),
        Kind::new("worktree", "Worktree", "").copies("branch"),
    ];
    let info = Info { id: id.to_string(), paths: true, kinds, ..Info::default() };
    Fake { info, brings: Mutex::new(brings.to_string()), ..Fake::default() }
}

/// So that nothing of a private plugin can be in the cache.
fn private(id: &str, brings: &str) -> Fake {
    let mut fake = fake(id, brings);
    (fake.info.private, fake.info.near) = (true, true);
    fake
}

impl Fake {
    fn bring(&self, lines: &str) {
        *self.brings.held() = lines.to_string();
    }

    /// How often it was asked since the last time.
    fn looks(&self) -> usize {
        std::mem::take(&mut *self.asked.held()).len()
    }
}

impl Plugin for Fake {
    fn info(&self) -> Info {
        self.info.clone()
    }
    fn follow(&self, base: Base) {
        *self.base.held() = Some(base);
    }
    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        self.asked.held().push((scan.clone(), String::new()));
        let brings = self.brings.held().clone();
        match brings.as_str() {
            _ if self.waits => self.sinks.held().push(sink),
            "panic" => panic!("it breaks"),
            "" => sink.list(Err(Problem::new("No network"))),
            lines => sink.list(Ok(items(lines))),
        }
    }
    fn search(&self, scan: &Scan, text: &str, sink: Sink<Batch>) {
        self.asked.held().push((scan.clone(), text.to_string()));
        if self.waits {
            return self.sinks.held().push(sink);
        }
        let (text, id) = (text.replace(' ', "_"), &self.info.id);
        let found = format!("clip {text}-{id} id={id}:{text}");
        sink.end(Ok(Batch::Put(items(&found))));
    }
    fn tabs(&self, _: &Item) -> Vec<Tab> {
        vec![Tab::new("about", "About", "")]
    }
    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        let brings = self.brings.held().clone();
        match brings.as_str() {
            "" => sink.done(Err(Problem::new("No network"))),
            "nothing" => sink.done(Ok(())),
            lines => {
                let note = Block::note(format!("{} {}", item.name, lines.lines().count()));
                sink.end(Ok(Doc::of([
                    note,
                    Block::items("", items("pull Show on=[\"git:moon\"]")),
                ])));
            }
        }
    }
    fn actions(&self, item: &Item) -> Vec<Action> {
        let branch = Field::new("branch", "Branch", FieldKind::Text).required();
        let form = Action::new("form", "Form", "").fields([branch]);
        let mut all = vec![
            Action::new("plain", "Plain", "").rank(20),
            Action::new("remove", "Remove", "").confirm("Remove it?"),
            form.clone(),
            Action { id: "both".to_string(), ..form.confirm("Really?") },
        ];
        if self.known.load(SeqCst) {
            all.push(Action::new("known", "Known", ""));
        }
        if item.path.is_some() {
            all.push(Action::new("edit", "Edit", "").rank(90).folder());
        }
        if item.kind == "pull" {
            all.push(Action::new("make", "New worktree", "").gives("makes a worktree first"));
        }
        all
    }
    fn look(&self, _: &Item) -> Option<Look> {
        let known = Arc::clone(&self.known);
        Some(Box::new(move || !known.swap(true, SeqCst)))
    }
    fn creators(&self, _: Option<&Item>) -> Vec<Action> {
        let address = Field::new("address", "Address", FieldKind::Text);
        vec![Action::new("clone", "Clone", "").fields([address])]
    }
    fn run(&self, item: Option<&Item>, id: &str, given: &Values, sink: Sink<Step>) {
        let given = given.iter().map(|(key, value)| format!(" {key}={value}"));
        let name = item.map_or("-", |item| &item.name);
        self.ran.held().push((format!("{id} {name}{}", given.collect::<String>()), sink));
    }
    fn sample(&self, settings: &Value) -> Vec<Popup> {
        assert!(settings.get("size").is_none(), "that is of the host");
        let text = settings["text"].as_str().map(str::to_string);
        text.map(|text| Popup { text, ..Popup::default() }).into_iter().collect()
    }
}

/// Its files can be slow: `meanwhile` runs while one is changed. Its programs
/// print how they were called.
pub struct Made {
    memory: Memory,
    jobs: Mutex<Vec<world::Job>>,
    clock: AtomicI64,
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl World for Made {
    fn inner(&self) -> Option<&dyn World> {
        Some(&self.memory)
    }
    fn now(&self) -> i64 {
        self.clock.load(SeqCst)
    }
    fn spawn(&self, _: bool, job: world::Job) {
        self.jobs.held().push(job);
    }
    fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
        self.memory.read(place, name)
    }
    fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
        self.memory.write(place, name, text)
    }
    fn change(
        &self,
        place: Place,
        name: &str,
        change: &mut dyn FnMut(Option<String>) -> Result<String, Problem>,
    ) -> Result<(), Problem> {
        if let Some(meanwhile) = self.meanwhile.held().take() {
            meanwhile();
        }
        self.memory.change(place, name, change)
    }
    fn output(
        &self,
        program: &str,
        args: &[String],
        folder: Option<&str>,
        _: &Cancel,
    ) -> Result<String, Problem> {
        Ok(format!("{program} {args:?} in {folder:?}"))
    }
}

pub struct Scene {
    pub world: Arc<Made>,
    pub fakes: Vec<Arc<Fake>>,
    pub host: Arc<Host>,
}

/// An entry for each plugin.
pub fn sources(ids: &[&str]) -> String {
    ids.iter().map(|id| format!("[[sources]]\nplugin = \"{id}\"\n")).collect()
}

impl Scene {
    pub fn new(config: &str, fakes: impl IntoIterator<Item = Fake>) -> Self {
        let world = Arc::new(Made {
            memory: Memory::new(|job| job()).with(Place::Config, FILE, config),
            jobs: Mutex::default(),
            clock: AtomicI64::new(NOW),
            meanwhile: Mutex::default(),
        });
        let fakes = fakes.into_iter().map(Arc::new).collect::<Vec<_>>();
        let host = Self::start(&world, &fakes);
        let scene = Self { world, fakes, host };
        scene.work();
        scene
    }

    fn start(world: &Arc<Made>, fakes: &[Arc<Fake>]) -> Arc<Host> {
        let plugins = fakes.iter().map(|fake| Arc::clone(fake) as _).collect();
        Host::start(Arc::clone(world) as _, plugins)
    }

    /// The app starts once more, and no job ran yet.
    fn again(&self) -> Arc<Host> {
        self.world.jobs.held().clear();
        Self::start(&self.world, &self.fakes)
    }

    /// A plugin that breaks takes only its own job with it.
    pub fn work(&self) {
        loop {
            let jobs = std::mem::take(&mut *self.world.jobs.held());
            if jobs.is_empty() {
                return;
            }
            for job in jobs {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            }
        }
    }

    pub fn names(&self) -> String {
        self.work();
        names(&self.host)
    }

    pub fn item(&self, name: &str) -> Item {
        self.host.catalog().get(&ItemId::new(name)).expect(name).item.clone()
    }

    fn file(&self, place: Place, name: &str) -> String {
        self.world.read(place, name).expect("it reads").unwrap_or_default()
    }

    /// Everything that is on the disk beside the config.
    fn disk(&self) -> String {
        let files = ["items", "tabs"].iter().flat_map(|folder| {
            let files = self.world.list(Place::Cache, folder).expect("it lists").into_iter();
            files.map(move |file| self.file(Place::Cache, &format!("{folder}/{file}")))
        });
        let own = [MARKS, KEPT].map(|name| self.file(Place::User, name));
        files.chain(own).collect::<Vec<_>>().join("\n")
    }

    /// What each was asked since the last time.
    fn looks(&self) -> Vec<usize> {
        self.work();
        self.fakes.iter().map(|fake| fake.looks()).collect()
    }
}

fn names(host: &Host) -> String {
    let catalog = host.catalog();
    let mut names = catalog.entries.iter().map(|one| one.item.name.as_str()).collect::<Vec<_>>();
    names.sort_unstable();
    names.join(" ")
}

/// A function that remembers what it hears.
pub fn ear<T: Send + 'static>() -> (Arc<Mutex<Vec<T>>>, impl Fn(T) + Send + Sync + 'static) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let put = Arc::clone(&heard);
    (heard, move |news| put.held().push(news))
}

/// Everything that changed since then, and what nobody heard of before.
fn news(host: &Host) -> Arc<Mutex<Vec<Change>>> {
    let (heard, hear) = ear();
    host.on_change(move |change| hear(change.clone()));
    heard
}

/// A source that changes, fails, breaks and is turned off, against the list that
/// a person would expect.
// spec: docs/specs/freshness.md#1,2,13
// spec: docs/specs/plugins.md#6,7
#[test]
fn the_list_is_what_its_sources_said_last() {
    cases(150, |dice| {
        let config = sources(&["open", "shell"]);
        let pools = [["reef", "tide", "gull"], ["whale", "shark", "orca"]];
        let all = [fake("open", "repo reef"), private("shell", "repo whale")];
        let mut scene = Scene::new(&config, all);
        // What each one has, `None` without a network, and what shows of it.
        let mut has = [Some(vec!["reef"]), Some(vec!["whale"])];
        let mut shows = [vec!["reef"], vec!["whale"]];
        let mut on = true;
        for _ in 0..3 + dice.roll(12) {
            let status = |host: &Host| {
                let all = host.catalog();
                let problems = all.sources.iter().map(|one| one.problem.clone());
                (names(host), problems.collect::<Vec<_>>())
            };
            let (version, was) = (scene.host.catalog().version, status(&scene.host));
            let (step, at) = (dice.roll(5), dice.roll(2));
            match step {
                0 | 1 => {
                    let some = dice.some(3, |dice| *dice.pick(&pools[at]));
                    let lines =
                        some.iter().map(|name| format!("repo {name}\n")).collect::<String>();
                    scene.fakes[at].bring(if some.is_empty() && dice.coin() {
                        "panic"
                    } else {
                        &lines
                    });
                    has[at] = Some(some).filter(|some| !some.is_empty());
                    scene.host.refresh_plugin(["open", "shell"][at]);
                }
                // A look at a few paths cannot know what is gone.
                2 => scene.host.refresh(&["/a/path".to_string()]),
                3 => {
                    scene.host = scene.again();
                    let first = names(&scene.host);
                    let known = shows[0].iter().filter(|_| on).all(|name| first.contains(name));
                    assert!(known && !shows[1].iter().any(|name| first.contains(name)), "{first}");
                    shows[1].clear();
                }
                _ => {
                    on = !on;
                    shows[1].clear();
                    let off = if on { "" } else { "off = [\"open\", \"shell\"]\n" };
                    scene.host.write_config(&format!("{off}{config}")).expect("valid");
                }
            }
            for (at_now, (shows, has)) in shows.iter_mut().zip(&has).enumerate() {
                match has {
                    Some(has) if on && step == 2 => shows.extend(has),
                    Some(has) if on && (step > 2 || at_now == at) => shows.clone_from(has),
                    _ => {}
                }
                shows.sort_unstable();
                shows.dedup();
            }
            let mut all = shows.iter().flatten().filter(|_| on).copied().collect::<Vec<_>>();
            all.sort_unstable();
            assert_eq!(scene.names(), all.join(" "));
            let sources = &scene.host.catalog().sources;
            assert!(sources.iter().all(|one| !one.loading));
            let none = has.iter().zip(sources).filter(|(has, _)| has.is_none());
            assert!(step != 2 || none.into_iter().all(|(_, one)| one.problem.is_some()));
            if step < 2 {
                let bad = sources.iter().map(|one| one.problem.is_some());
                assert!(!on || bad.eq(has.iter().map(Option::is_none)));
                let news = was != status(&scene.host);
                assert_eq!(scene.host.catalog().version > version, news, "only news make a list");
            }
        }
    });
}

/// What the user says and does, and what of it may be on the disk.
// spec: docs/specs/user-data.md#1,2,9,10
// spec: docs/specs/previews.md#9
// spec: docs/specs/clipboard.md#7
// spec: docs/specs/search.md#11
#[test]
fn what_is_private_is_on_the_disk_only_when_the_user_says_so() {
    let id = |name: &str| match name.split_once('-') {
        Some((text, from)) => ItemId::new(format!("{from}:{text}")),
        None if at_shell(name) => ItemId::new(format!("shell:{name}")),
        None => ItemId::new(name),
    };
    let brings = |name: &str| format!("repo {name} id=shell:{name}");
    cases(150, |dice| {
        let all = [fake("open", "repo reef"), private("shell", &brings("whale"))];
        // The user gives the names, so nothing private can hang on them.
        let shared = dice.coin();
        let named = if shared { "\"\nname = \"mine\"\n" } else { "\"\n" };
        let config = sources(&["open", "shell"]).replace("\"\n", named);
        let mut scene = Scene::new(&config, all);
        let (mut notes, mut used) = (BTreeSet::new(), BTreeSet::new());
        let (mut stay, mut live) = (BTreeSet::new(), "");
        for _ in 0..3 + dice.roll(14) {
            let all = scene.names();
            let name = all.split(' ').nth(dice.roll(5)).unwrap_or("reef").to_string();
            let (at, is_private) = (id(&name), at_shell(&name) || name == "Show");
            let found = !live.is_empty() && name.starts_with(live);
            match dice.roll(7) {
                0 => {
                    scene.host.opened(&at).expect("it saves");
                    used.extend((!is_private).then(|| name.clone()));
                    stay.extend((found && !is_private).then_some(name));
                }
                1 => {
                    scene
                        .host
                        .mark(&at, |mark| mark.note = Some("x".to_string()))
                        .expect("it saves");
                    stay.extend(found.then(|| name.clone()));
                    notes.insert(name);
                }
                2 => {
                    scene.host.mark(&at, |mark| mark.note = None).expect("it saves");
                    notes.remove(&name);
                    stay.extend((found && !is_private).then(|| name.clone()));
                    stay.retain(|one| *one != name || !is_private);
                }
                3 => {
                    live = dice.pick(&["crab", "squid", ""]);
                    scene.host.search(live);
                    assert_eq!(scene.host.searching(), !live.is_empty());
                }
                4 => {
                    let item = scene.host.catalog().get(&at).expect("listed").item.clone();
                    for tab in scene.host.all_tabs(&item) {
                        scene.host.preview(&item, &tab, |_| {});
                        scene.work();
                        let known = Host::known_preview(&scene.again(), &item, &tab).is_some();
                        assert_eq!(known, !is_private && tab.plugin == "open", "{name}");
                    }
                }
                5 => scene.fakes[1].bring(&brings(dice.pick(&["whale", "orca"]))),
                _ => {
                    scene.host.clear_cache().expect("it clears");
                    assert!(scene.world.list(Place::Cache, "items").expect("it lists").is_empty());
                    scene.work();
                    (scene.host, live) = (scene.again(), "");
                }
            }
            scene.host.renew();
            let all = scene.names();
            let has = |name: &str| all.split(' ').any(|one| one == name);
            // What could be of the private one counts as private.
            let mut sure = stay.iter().filter(|name| !shared || notes.contains(*name));
            assert!(sure.all(|name| has(name)), "{stay:?} in {all}");
            let hit = ["open", "shell"].map(|end| has(&format!("{live}-{end}")));
            assert!(live.is_empty() || hit == [true, true], "{live} in {all}");
            let other = ["crab", "squid"].into_iter().filter(|one| *one != live);
            for name in other.flat_map(|name| [format!("{name}-open"), format!("{name}-shell")]) {
                assert!(!has(&name) || stay.contains(&name) || name.ends_with("shell"), "{name}");
            }
            assert!(notes.iter().all(|name| scene.host.marked(&id(name)).note.is_some()));
            assert!(used.iter().all(|name| scene.host.marked(&id(name)).opened == Some(NOW)));
            let _ = (scene.again(), scene.work());
            let (disk, kept) = (scene.disk(), scene.file(Place::User, KEPT));
            let secrets = ["whale", "orca", "crab-shell", "squid-shell"].into_iter();
            for name in secrets.filter(|name| !notes.contains(*name)) {
                let used = has(name) && !kept.contains(name);
                assert!(used || !disk.contains(&id(name).to_string()), "{name}: {disk}");
            }
        }
    });
    // It says only now that it is private.
    let scene = Scene::new(&sources(&["shell"]), [fake("shell", "repo whale")]);
    assert!(scene.disk().contains("whale"));
    let now = Arc::new(private("shell", "repo whale"));
    Host::start(Arc::clone(&scene.world) as _, vec![now]);
    assert!(!scene.disk().contains("whale"));
}

fn at_shell(name: &str) -> bool {
    name.ends_with("shell") || ["whale", "orca"].contains(&name)
}

/// Looks that overlap and answer in any order.
// spec: docs/specs/freshness.md#2,3
#[test]
fn the_last_look_counts_in_whatever_order_they_answer() {
    cases(200, |dice| {
        let scene = Scene::new(&sources(&["fake"]), [Fake { waits: true, ..fake("fake", "") }]);
        let (host, sinks) = (&scene.host, &scene.fakes[0].sinks);
        let mut open = vec![(0, sinks.held().remove(0))];
        let mut last = None;
        for turn in 1..2 + dice.roll(8) {
            if dice.coin() {
                host.refresh(&[]);
                scene.work();
                open.push((turn, sinks.held().remove(0)));
            } else if !open.is_empty() {
                let (turn, sink) = open.remove(dice.roll(open.len()));
                // A stopped one can have passed its own check a moment before.
                let (number, stop) = (host.state.held().found[0].number, sink.cancel.clone());
                let put = Batch::Put(items(&format!("repo {turn}")));
                for batch in [put, Batch::Complete] {
                    host.scanned(number, false, &stop, Event::Item(batch));
                }
                host.scanned(number, false, &stop, Event::Done(Ok(())));
                last = (!stop.is_cancelled()).then(|| turn.to_string()).or(last);
                sink.done(Ok(()));
            }
            assert_eq!(scene.names(), last.clone().unwrap_or_default());
            let waits = open.iter().any(|(_, sink)| !sink.cancel.is_cancelled());
            assert_eq!(host.catalog().sources[0].loading, waits);
        }
    });
    // What it could not look into stays, with all below.
    let scene = Scene::new(&sources(&["fake"]), [Fake { waits: true, ..fake("fake", "") }]);
    let all = "repo a\n  repo b\n    repo c\nrepo d\nrepo e parent=e";
    let unsure = Batch::Unsure(vec![ItemId::new("a")]);
    for (brings, unsure, stays) in
        [(all, None, "a b c d e"), ("repo a", Some(unsure), "a b c"), ("repo a", None, "a")]
    {
        let sink = scene.fakes[0].sinks.held().pop().expect("it looks");
        sink.put(Batch::Put(items(brings)));
        unsure.into_iter().for_each(|batch| sink.put(batch));
        sink.end(Ok(Batch::Complete));
        assert_eq!(scene.names(), stays);
        scene.host.refresh(&[]);
        scene.work();
    }
}

// spec: docs/specs/freshness.md#12,15
#[test]
fn nobody_is_asked_without_a_reason() {
    let ids = ["files", "fleet", "other"];
    let fakes = ids.map(|id| {
        let mut fake = fake(id, "repo reef");
        fake.info.paths = id == "files";
        fake
    });
    let config = sources(&ids) + "[[rules]]\nwhen = \"!opened:<1d\"\nhide = true\n";
    let scene = Scene::new(&config, fakes);
    let (host, clock) = (&scene.host, &scene.world.clock);
    assert_eq!(scene.looks(), [1, 1, 1]);
    host.refresh(&["/code/reef".to_string()]);
    assert_eq!(scene.looks(), [1, 0, 0]);
    // Its own action changed one of its items.
    host.run(None, &Action::new("x", "", "").of("fleet"), &Values::new(), |_| {});
    scene.work();
    let (_, sink) = scene.fakes[1].ran.held().remove(0);
    sink.finish(Ok(Outcome::default().changed(["fleet:one".to_string()])));
    assert_eq!(scene.looks(), [1, 1, 0]);
    let due = |later| {
        clock.fetch_add(later, SeqCst);
        host.due();
        scene.looks()
    };
    assert_eq!(due(0), [0, 0, 0], "the last look is fresh");
    assert_eq!(due(PATIENCE + 1), [0, 1, 1], "the watcher follows the files");
    // A look that failed is due again soon, but not at once.
    scene.fakes[2].bring("");
    due(PATIENCE + 1);
    assert_eq!([due(0), due(40)], [[0, 0, 0], [0, 0, 1]]);
    scene.fakes[2].bring("repo reef");
    for (more, looks) in [
        ("[look]\nsize = 20\n", [0, 0, 0]),
        ("[plugins.fleet]\ndeep = true\n", [0, 1, 0]),
        ("[[sources]]\nplugin = \"other\"\nname = \"two\"\n", [0, 1, 1]),
    ] {
        host.write_config(&format!("{more}{config}")).expect("valid");
        assert_eq!(scene.looks(), looks, "{more}");
    }
    // What it remembers itself is too old when the user asks.
    host.renew();
    scene.work();
    assert!(scene.fakes.iter().all(|fake| fake.asked.held()[0].0.fresh));
    scene.looks();
    assert!(host.write_config("[look]\nthem = 1\n").is_err());
    host.reload_config().expect("valid");
    assert_eq!(scene.looks(), [0, 0, 0]);
    // A rule with a time is applied again once the list is old.
    host.opened(&ItemId::new("reef")).expect("it saves");
    let list = |later| {
        clock.fetch_add(later, SeqCst);
        host.refresh_plugin("other");
        scene.work();
        (host.catalog().version, host.catalog().entries[0].hidden.is_some())
    };
    let first = list(0);
    assert_eq!((list(0), first.1), (first, false));
    assert!(list(2 * 86_400) > first && list(0).1);
    // A bad look at one path counts, and a good one does not undo it.
    for brings in ["", "repo reef"] {
        scene.fakes[0].bring(brings);
        host.refresh(&["/code/reef".to_string()]);
        scene.work();
        assert!(host.catalog().sources[1].problem.is_some());
    }
    let rule = "[[rules]]\nwhen = \"is:archived\"\nhide = true\n";
    host.write_config(&(sources(&["other"]) + rule)).expect("valid");
    scene.work();
    let before = list(0);
    assert_eq!(list(2 * 86_400), before, "no rule has a time");
    // For one short question, a slow source with nothing is known to have nothing.
    let mut slow = Fake { waits: true, ..fake("fake", "") };
    slow.info.slow = true;
    let scene = Scene::new(&sources(&["fake"]), [slow]);
    let glance = || {
        let plugins = vec![Arc::clone(&scene.fakes[0]) as Arc<dyn Plugin>];
        Host::glance(Arc::clone(&scene.world) as _, plugins);
        scene.looks()[0]
    };
    assert_eq!(glance(), 2, "the start and the glance");
    scene.fakes[0].sinks.held().remove(0).end(Ok(Batch::Complete));
    assert_eq!(glance(), 0);
}

// spec: docs/specs/search.md#10
#[test]
fn a_search_goes_beyond_the_lists_when_it_says_enough() {
    let mut near = fake("near", "repo shell");
    (near.info.near, near.info.on_request) = (true, vec!["is:dirty".to_string()]);
    let scene = Scene::new(&sources(&["far", "near"]), [fake("far", "repo reef"), near]);
    for (text, here, asks) in [
        ("whale", 7, ["whale", "whale"]),
        ("whale", 8, ["", "whale"]),
        ("wh", 0, ["", ""]),
        ("a b", 0, ["a b", "a b"]),
        ("wh !ale", 0, ["", ""]),
        ("@a", 0, ["@a", "@a"]),
        ("in:near", 8, ["", "in:near"]),
        ("!in:near", 0, ["", ""]),
        // A question of its own, whatever else there is.
        ("whale is:dirty", 8, ["is:dirty", "is:dirty"]),
    ] {
        scene.looks();
        scene.host.look_beyond(text, here);
        scene.work();
        let asked = [0, 1].map(|at| {
            let asked = std::mem::take(&mut *scene.fakes[at].asked.held());
            asked.into_iter().map(|(_, text)| text).collect::<String>()
        });
        assert_eq!(asked, asks, "{text}");
        assert!(!scene.host.searching());
        let found = scene.host.live().len();
        assert_eq!(found, asks.iter().filter(|text| !text.is_empty()).count());
    }
    // What a far one found leaves at once when only near ones are asked.
    let near = Fake { waits: true, ..private("near", "") };
    let scene = Scene::new(&sources(&["far", "near"]), [fake("far", "repo reef"), near]);
    scene.host.search_in("whale", true);
    assert_eq!(scene.names(), "reef whale-far");
    scene.host.search_in("whales", false);
    assert_eq!(scene.names(), "reef");
}

// spec: docs/specs/user-data.md#3,4,5
#[test]
fn what_the_user_said_survives_others() {
    let same = "same_as=[\"git:x\"]";
    let page = format!("repo page tier=mine {same}");
    let all = [fake("fake", &page), private("shell", "repo whale")];
    let scene = Scene::new(&sources(&["fake", "shell"]), all);
    let (app, shell) = (&scene.host, scene.again());
    let (page, clone) = (ItemId::new("page"), ItemId::new("clone"));
    shell.mark(&page, |mark| mark.note = Some("precious".to_string())).expect("it saves");
    app.opened(&page).expect("it saves");
    shell.reload_user().expect("it reads");
    assert_eq!(shell.marked(&page).opened, Some(NOW), "both count");
    // The clone comes and goes.
    let note =
        |id| (app.marked(id).note.is_some(), app.catalog().get(id).map(|one| one.note.is_some()));
    scene.fakes[0].bring(&format!("repo page tier=mine {same}\nrepo clone {same}"));
    app.renew();
    scene.work();
    assert_eq!(note(&clone), (true, Some(true)));
    app.mark(&clone, |mark| mark.hidden = Some(true)).expect("it saves");
    scene.fakes[0].bring("repo other");
    app.renew();
    scene.work();
    assert_eq!((note(&page), app.marked(&page).hidden), ((true, None), Some(true)));
    // Nobody waits for a file that is slow to change.
    let asked = Arc::clone(app);
    *scene.world.meanwhile.held() = Some(Box::new(move || {
        let (send, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            asked.rebuild();
            send.send((asked.searching(), asked.live().len()))
        });
        let answer = answer.recv_timeout(std::time::Duration::from_secs(20));
        assert_eq!(answer.expect("it answers meanwhile"), (false, 0));
    }));
    app.opened(&page).expect("it saves");
    assert!(scene.world.meanwhile.held().is_none(), "it was asked");
    // One that nobody can read stays, and the user hears of it.
    let old = "{\"fake:tide\": {\"note\": \"precious\"},}";
    scene.world.write(Place::User, MARKS, old).expect("it writes");
    let kept = json!({ "shell:crab": ["shell", items("clip crab")[0]] }).to_string();
    scene.world.write(Place::User, KEPT, &kept).expect("it writes");
    let host = scene.again();
    assert!(matches!(&news(&host).held()[..], [Change::Trouble(_)]), "before anyone could listen");
    let problem = host.opened(&page).expect_err("no").to_string();
    assert!(problem.contains(MARKS) && scene.file(Place::User, MARKS) == old, "{problem}");
    assert_eq!(host.marked(&page), Mark::default());
    scene.work();
    assert_eq!(scene.file(Place::User, KEPT), kept, "nobody knows what was said about it");
}

// spec: docs/specs/user-data.md#2
#[test]
fn an_opened_branch_does_not_outlive_its_use() {
    let scene = Scene::new(&sources(&["fake"]), [fake("fake", "repo reef")]);
    let kept = items("repo reef\n  branch whale").remove(1);
    let kept = json!({ "whale": ["fake", kept] }).to_string();
    scene.world.write(Place::User, KEPT, &kept).expect("it writes");
    scene.host.reload_user().expect("it reads");
    scene.host.opened(&ItemId::new("whale")).expect("it saves");
    assert_eq!(scene.names(), "reef", "it has a checkout now");
    let note = |mark: &mut Mark| mark.note = Some("mine".to_string());
    scene.host.mark(&ItemId::new("whale"), note).expect("it saves");
    assert_eq!(scene.names(), "reef whale");
    scene.fakes[0].bring("repo tide");
    scene.host.renew();
    assert_eq!(scene.names(), "tide", "its repo is gone");
}

/// Any change, then all of them back, and once more.
// spec: docs/specs/previews.md#5
// spec: docs/specs/settings.md#3,5
#[test]
fn every_change_can_be_undone() {
    let config = format!(
        "# mine\noff = [] # none\n[preview]\nremember = \"2h\" # mine\noff = [\n  \"fake/x\", # slow\n]\n\n\
         [[preview.layouts]]\nwhen = \"kind:folder\"\ntop = [] # none\n\n{}",
        sources(&["fake"])
    );
    cases(80, |dice| {
        let scene = Scene::new(&config, [fake("fake", "repo reef\nfolder deep")]);
        let host = &scene.host;
        let all = ["reef", "deep"].map(|name| scene.item(name));
        let see = || {
            let said = all.clone().map(|item| (host.marked(&item.id), host.layout(&item)));
            (scene.file(Place::Config, FILE), said)
        };
        let like = all.clone().map(|item| host.levels(&item)[1].clone());
        assert_eq!(
            like[0],
            (layout::Level::Like("kind:repo !is:local".to_string()), "Repos elsewhere".to_string())
        );
        assert_eq!(like[1].1, "Folders");
        let mut steps = vec![(String::new(), see())];
        for turn in 0..1 + dice.roll(8) {
            let (item, step) = (dice.pick(&all), dice.roll(6));
            let what = if step == 3 { "Add Logs 1".to_string() } else { turn.to_string() };
            let rows = dice.some(2, |dice| dice.pick(&["fake/about", "fake/x"]).to_string());
            let rows = Arrangement { off: rows, ..Arrangement::default() };
            let level = host.levels(item)[dice.roll(3)].0.clone();
            match step {
                0 => host.hide(&what, &item.id, Some(dice.coin())),
                1 => host.set(&what, "look.size", &json!(10 + dice.roll(9))),
                2 => host.adjust(&what, "preview.remember", |config| {
                    Ok(json!(format!("1{}", config.preview.remember)))
                }),
                3 => {
                    let (program, before) = (dice.coin(), host.config().previews.len());
                    let form = new_preview(item, program);
                    let given = [
                        ("title", "Logs 1"),
                        ("site", "https://x.example"),
                        ("run", "git log '{name} x'"),
                    ];
                    let given = form.with(&crate::plugin::values(given));
                    assert!(host.outlook(Some(item), &form, &given).wrong.is_empty());
                    host.run(Some(item), &form, &given, |_| {});
                    scene.work();
                    let all = host.config().previews.clone();
                    let end = if before == 0 { String::new() } else { format!("-{}", before + 1) };
                    assert!(all[before].id == format!("logs-1{end}") && form.stay);
                    assert_eq!((all.len(), all[before].run.is_empty()), (before + 1, !program));
                    Ok(())
                }
                4 => {
                    let (from, before) = host.layout(item);
                    host.move_level(&what, item, (&from, &before), (&level, &rows))
                }
                _ => {
                    host.use_level(&what, item, &level, Some(&rows)).map(|()| {
                        // A wider level takes over: what is closer says nothing any more.
                        assert_eq!(host.layout(item), (level, rows));
                    })
                }
            }
            .expect("it saves");
            let text = scene.file(Place::Config, FILE);
            for kept in ["# mine\noff = [] # none", "h\" # mine", "plugin = \"fake\""] {
                assert!(text.contains(kept), "{text}");
            }
            assert!(step != 2 || host.last_change().as_ref() == Some(&what));
            // What changed nothing is no step.
            if host.last_change().as_ref() == Some(&what) {
                steps.push((what, see()));
            }
        }
        for at in (1..steps.len()).rev() {
            assert_eq!(host.undo(false).expect("undo").as_ref(), Some(&steps[at].0));
            assert_eq!(see(), steps[at - 1].1);
        }
        assert_eq!(host.undo(false), Ok(None));
        for (what, then) in &steps[1..] {
            assert_eq!(host.undo(true).expect("again").as_ref(), Some(what));
            assert_eq!(see(), *then);
        }
        // What somebody else said since then stays.
        let mine = &all[0].id;
        host.hide("First", mine, Some(false)).expect("it saves");
        host.hide("Mine", mine, Some(true)).expect("it saves");
        host.mark(mine, |mark| mark.hidden = None).expect("it saves");
        assert!(host.undo(false).is_err());
        assert_eq!((host.last_change().as_deref(), host.marked(mine).hidden), (Some("Mine"), None));
    });
}

// spec: docs/specs/previews.md#1,7,11
#[test]
fn a_preview_shows_what_it_knew_first() {
    let config = sources(&["fake"])
        + "[[previews]]\nid = \"cat\"\ntitle = \"Cat\"\nrun = [\"cat\", \"{name}\"]\n\
        [[previews]]\nid = \"web\"\ntitle = \"Web\"\nsite = \"https://x.example/{name}\"\n\
        [[previews]]\nid = \"none\"\ntitle = \"None\"\nsite = \"{url}\"\n";
    let moon = "worktree moon path=/c/moon same_as=[\"git:moon\"]";
    let scene = Scene::new(&config, [fake("fake", moon)]);
    let (host, item) = (&scene.host, scene.item("moon"));
    let look = |item: &Item, key: &str| {
        let (heard, hear) = ear();
        let tab = host.tabs(item).into_iter().find(|tab| tab.key() == key).expect(key);
        host.preview(item, &tab, move |answer| match answer {
            Preview::Doc { doc, fresh } => hear((doc.blocks[0].clone(), fresh)),
            Preview::Done(_) => {}
        });
        scene.work();
        let heard = std::mem::take(&mut *heard.held());
        heard
    };
    let note = |count: usize, fresh| (Block::note(format!("moon {count}")), fresh);
    let before = host.catalog().version;
    for (brings, shows) in [
        ("a", vec![note(1, true)]),
        ("a\nb", vec![note(1, false), note(2, true)]),
        ("", vec![note(2, false)]),
        ("nothing", vec![note(2, false)]),
        // What is gone does not come back.
        ("nothing", vec![]),
        ("a", vec![note(1, true)]),
    ] {
        scene.fakes[0].bring(brings);
        *host.docs.held() = Docs::default();
        assert_eq!(look(&item, "fake/about"), shows, "{brings}");
        assert_eq!(host.catalog().version, before + 1, "its items are new only once");
    }
    // Its items are real ones.
    let pull = scene.item("Show");
    assert!(pull.aside && pull.above == ["moon"], "the list does not show it");
    host.mark(&pull.id, |mark| mark.tags = Some(vec!["soon".to_string()])).expect("it saves");
    scene.work();
    assert_eq!(scene.item("Show").tags, ["soon"]);
    // Those of the user.
    let Block::Lines { lines } = &look(&item, "yours/cat")[0].0 else { panic!("no lines") };
    assert_eq!(lines[0][0].text, "cat [\"moon\"] in Some(\"/c/moon\")");
    let file = Item { kind: "file".to_string(), ..item.clone() };
    let Block::Lines { lines } = &look(&file, "yours/cat")[1].0 else { panic!("no lines") };
    assert_eq!(lines[0][0].text, "cat [\"moon\"] in None", "a file has no inside");
    let Block::Site(site) = &look(&item, "yours/web")[0].0 else { panic!("no site") };
    assert_eq!((site.url.as_str(), site.trusted), ("https://x.example/moon", true));
    let keys = host.tabs(&item).iter().map(TabOf::key).collect::<Vec<_>>();
    assert_eq!(keys, ["yours/cat", "yours/web", "fake/about"], "it has no address");
    // Only so many stay in memory, and those that were used last.
    let mut docs = Docs::default();
    for at in 0..=previews::WARM {
        if at == previews::WARM {
            assert!(docs.get("0").is_some());
        }
        docs.put(&at.to_string(), &Arc::default());
    }
    assert!(docs.get("0").is_some() && docs.get("1").is_none() && docs.get("2").is_some());
}

// spec: docs/specs/actions.md#1,2,5,11
// spec: docs/specs/plugins.md#6,12
#[test]
fn an_item_has_the_actions_that_fit_it() {
    let config = sources(&["fake"]) + "[action_overrides.\"fake:plain\"]\nhide = true\n\
        [action_overrides.form]\nrank = 99\n\
        [[actions]]\nid = \"here\"\nlabel = \"Here\"\nwhen = \"in:fake\"\nrun = [\"x\", \"{path}\"]\n\
        [[actions]]\nid = \"old\"\nlabel = \"Old\"\nwhen = \"opened:<7d\"\nopen = \"{url}\"\n\
        [[create]]\nid = \"r\"\nlabel = \"R\"\nrun = [\"tool\", \"{path}\"]\n";
    let brings =
        "worktree moon path=/c/moon same_as=[\"branch:moon\"]\nrepo reef url=https://x.dev";
    let scene = Scene::new(&config, [fake("fake", brings)]);
    let host = &scene.host;
    let ids = |item: &Item| {
        let all = host.actions(item).into_iter().map(|one| {
            format!(
                "{}{}",
                one.id,
                if one.hint.is_empty() { String::new() } else { format!("({})", one.hint) }
            )
        });
        all.collect::<Vec<_>>().join(" ")
    };
    let (moon, reef) = (scene.item("moon"), scene.item("reef"));
    assert_eq!(ids(&moon), "here form edit remove both");
    assert_eq!(ids(&reef), "form remove both");
    assert_eq!(
        host.all_actions(&reef).pop().map(|(one, hides)| (one.id, hides)),
        Some(("plain".to_string(), true))
    );
    host.opened(&reef.id).expect("it saves");
    scene.work();
    assert_eq!(ids(&scene.item("reef")), "old form remove both");
    // Whatever opens a folder opens what can get one, and says how.
    let pull = |on: &str| items(&format!("pull Show on=[{on}]")).remove(0);
    let here = pull("\"branch:moon\"");
    assert_eq!(ids(&here), "form edit(in moon) remove both make(makes a worktree first)");
    assert_eq!(
        ids(&pull("\"branch:gone\"")),
        "form edit(makes a worktree first) remove both make(makes a worktree first)"
    );
    assert_eq!(
        ids(&pull("")),
        "form remove both make(makes a worktree first)",
        "it hangs on nothing"
    );
    let edit = host.actions(&here).remove(1);
    for (on, runs) in [("branch:moon", true), ("branch:gone", false), ("path:/c/moon/gone", false)]
    {
        let (heard, hear) = ear();
        host.run(
            Some(&here),
            &Action { on: Some(on.into()), ..edit.clone() },
            &Values::new(),
            hear,
        );
        scene.work();
        let ran = std::mem::take(&mut *scene.fakes[0].ran.held());
        assert_eq!(ran.iter().map(|(what, _)| what.as_str()).eq(["edit moon"]), runs, "{on}");
        assert_eq!(matches!(&heard.held()[..], [Event::Done(Err(_))]), !runs, "{on}");
    }
    // One that only has a name gets the rest.
    let short =
        |id: &str| Action::new(id, "", "").of("fake").value("address", "x/y").value("more", "1");
    let (whole, _) = host.complete(None, &short("clone")).expect("the plugin offers it");
    assert_eq!((whole.label.as_str(), whole.fields[0].value.as_str()), ("Clone", "x/y"));
    assert!(whole.values.keys().eq(["more"]) && host.complete(None, &short("other")).is_none());
    // A recipe without a value runs nothing.
    let (heard, hear) = ear();
    let recipe = host.creators(None).into_iter().find(|one| one.id == "r").expect("the recipe");
    host.run(None, &recipe, &Values::new(), hear);
    scene.work();
    assert!(
        matches!(&heard.held()[..], [Event::Done(Err(why))] if why.to_string().contains("{path}"))
    );
    // What a plugin looks up comes later.
    let news = news(host);
    host.learn(&reef);
    assert!(!ids(&reef).contains("known"), "it only runs in a job");
    scene.work();
    assert!(ids(&reef).contains("known"));
    let (ended, end) = ear();
    host.learn_then(&reef, move || end(()));
    assert!(ended.held().is_empty(), "one still looks");
    scene.work();
    assert_eq!(ended.held().len(), 1);
    assert_eq!(news.held()[..], [Change::Actions], "the second look found nothing new");
    host.set("off", "off", &json!(["fake"])).expect("valid");
    assert!(ids(&moon) == "here" && host.all_tabs(&moon).is_empty());
    assert!(host.plugins().any(|info| info.id == "fake"), "the settings still show it");
}

// spec: docs/specs/settings.md#7,12
// spec: docs/specs/plugins.md#10
#[test]
fn the_settings_can_try_change_and_repair() {
    let old = "[paths]\nindex_folders = [\"/code\"]\n";
    let from_folder = |brings| {
        let mut fake = fake("fake", brings);
        fake.info.folder = Some("/plugins/fake".to_string());
        fake
    };
    let scene = Scene::new(old, [from_folder("repo reef\nrepo tide")]);
    let (host, heard) = (&scene.host, news(&scene.host));
    scene.world.write(Place::Config, "config.old.toml", "older").expect("it writes");
    assert!(
        matches!(&heard.held()[0], Change::Trouble(problem) if problem.fixes[0].id == "fresh-config")
    );
    assert_eq!(host.fresh_config().expect("it works").as_deref(), Some("config.old-2.toml"));
    assert_eq!(scene.file(Place::Config, "config.old-2.toml"), old);
    let (found, hear) = ear();
    let source = Source { plugin: "fake".to_string(), ..Source::default() };
    host.try_source(&source, hear);
    assert_eq!(scene.names(), "", "it is only a trial");
    assert!(
        matches!(&found.held()[..], [Event::Item(items), Event::Done(Ok(()))] if items.len() == 2)
    );
    assert!(scene.fakes[0].asked.held()[0].0.trial);
    host.write_config(&sources(&["fake"])).expect("valid");
    assert_eq!(scene.names(), "reef tide");
    // The plugin is another one now, and then it is gone.
    for (plugins, problem) in
        [(vec![Arc::new(from_folder("repo gull")) as Arc<dyn Plugin>], false), (vec![], true)]
    {
        let count = plugins.len();
        host.use_folder_plugins(plugins);
        assert_eq!(scene.names(), "gull", "what it brought stays");
        assert!(heard.held().contains(&Change::Plugins));
        assert_eq!(host.plugins().filter(|info| info.id == "fake").count(), count);
        assert_eq!(host.catalog().sources[0].problem.is_some(), problem);
    }
}

/// What comes while a list is built is in the next one, and that one stays.
#[test]
fn an_older_list_never_replaces_a_newer_one() {
    let scene = Scene::new(&sources(&["fake"]), [fake("fake", "repo reef")]);
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| (0..100).for_each(|_| scene.host.rebuild()));
        }
        for brings in ["repo tide", "repo whale"].repeat(50) {
            scene.fakes[0].bring(brings);
            scene.host.refresh_plugin("fake");
            assert_eq!(scene.names(), &brings[5..]);
        }
    });
    assert_eq!(scene.host.catalog().version, scene.host.state.held().version);
}

// spec: docs/specs/popup.md#1,12,14
#[test]
fn a_popup_shows_as_the_config_says() {
    let config = |own: &str| format!("{}[plugins.buoy]\n{own}\n", sources(&["buoy"]));
    let start = |own: &str| {
        let mut buoy = fake("buoy", "repo reef");
        let keys = json!({ "properties": { "on": {}, "text": {} }, "order": ["on", "text"] });
        (buoy.info.popup, buoy.info.settings) = (true, Some(keys));
        Scene::new(&config(own), [buoy])
    };
    let scene = start("");
    let host = &scene.host;
    let order =
        host.plugins().nth(1).and_then(|info| info.settings).expect("settings")["order"].clone();
    assert_eq!([0, 1, 2].map(|at| order[at].as_str()), [Some("on"), Some("text"), Some("place")]);
    host.follow();
    let base = scene.fakes[0].base.held().clone().expect("the host told it");
    let (heard, hear) = ear();
    host.on_popup(move |plugin, ask, style| hear(format!("{plugin} {ask:?} {}", style.size)));
    let said = |ask: Ask| {
        base.popup(ask);
        std::mem::take(&mut *heard.held()).concat()
    };
    let show = || Ask::Show(Popup::default());
    assert_eq!(said(show()), "buoy Show(Popup) 100");
    host.write_config(&config("size = 150")).expect("valid");
    assert_eq!(said(Ask::Ready), "buoy Ready 150");
    host.write_config(&format!("off = [\"buoy\"]\n{}", config(""))).expect("valid");
    assert_eq!(said(show()) + &said(Ask::Ready), "");
    assert_eq!(said(Ask::Done), "buoy Done 100", "it can always take back what it has");
    // The user can also try what is off.
    // All that a popup can hold, or one of each when the user changes what shows.
    for (settings, shows) in [
        (json!({ "text": "reef" }), 13),
        (json!({}), 0),
        (json!({ "text": "reef", "size": 5 }), 0),
        (json!({ "text": "tide" }), 1),
    ] {
        host.sample("buoy", &settings);
        let said = std::mem::take(&mut *heard.held()).concat();
        assert_eq!(said.matches("Popup").count(), shows, "{settings}: {said}");
    }
    for (own, why) in [
        ("size = 5", "size is 5, and can be from 50 to 400"),
        ("most = 0", "most is 0"),
        ("offset = 2001", "offset is 2001"),
        ("duration = 5", "duration is 5"),
        ("sise = 50", "There is no setting \"sise\""),
        ("place = \"moon\"", "moon"),
        ("size = 50\ntext = \"reef\"", ""),
    ] {
        let heard = news(&start(own).host);
        let heard = heard.held().iter().map(|news| format!("{news:?}")).collect::<String>();
        assert!(heard.is_empty() == why.is_empty(), "{own}: {heard}");
        assert!(heard.replace("\\\"", "\"").contains(why), "{own}: {heard}");
    }
}
