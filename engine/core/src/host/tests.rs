use super::{items::PATIENCE, layout::Level, *};
use crate::{
    catalog::Mark,
    config::{Arrangement, Source, FILE},
    doc::{Block, Doc},
    item::{Item, ItemId, Tier},
    memory::{Memory, NOW},
    plugin::{Action, Batch, Field, FieldKind, Kind, Look, Outcome, Scan, Step, Tab, Values},
    world::Job,
};
use serde_json::json;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};

const ONE: &str = "[[sources]]\nplugin = \"fake\"\n";

/// A plugin with one of everything. It brings `names`, and fails when there are
/// none.
#[derive(Default)]
struct Fake {
    info: Info,
    names: Mutex<Vec<&'static str>>,
    /// What it was asked to look at since the last time that the test asked.
    looks: Mutex<Vec<Scan>>,
    /// Do not answer by itself, but leave that to the test.
    waits: bool,
    sinks: Mutex<Vec<Sink<Batch>>>,
    /// It offers one more action after a look.
    known: Arc<AtomicBool>,
}

fn fake(id: &str, names: &[&'static str]) -> Fake {
    let kinds =
        vec![Kind::new("repo", "Repo", "").far(), Kind::new("branch", "Branch", "").brief()];
    let info = Info { id: id.to_string(), paths: true, kinds, ..Info::default() };
    Fake { info, names: Mutex::new(names.to_vec()), ..Fake::default() }
}

fn waiting() -> Fake {
    Fake { waits: true, ..fake("fake", &[]) }
}

impl Fake {
    fn bring(&self, names: &[&'static str]) {
        *self.names.held() = names.to_vec();
    }

    fn looks(&self) -> usize {
        std::mem::take(&mut *self.looks.held()).len()
    }
}

fn id(name: &str) -> ItemId {
    ItemId::new(format!("fake:{name}"))
}

fn item(name: &str) -> Item {
    Item::new(id(name), "repo", name)
}

impl Plugin for Fake {
    fn info(&self) -> Info {
        self.info.clone()
    }
    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        self.looks.held().push(scan.clone());
        if self.waits {
            return self.sinks.held().push(sink);
        }
        let names = self.names.held().clone();
        if names.is_empty() {
            sink.put(Batch::Put(vec![item("half")]));
            return sink.done(Err(Problem::new("No network")));
        }
        sink.put(Batch::Put(names.into_iter().map(item).collect()));
        sink.end(Ok(Batch::Complete));
    }
    fn search(&self, scan: &Scan, text: &str, sink: Sink<Batch>) {
        self.looks.held().push(scan.clone());
        if self.waits {
            return self.sinks.held().push(sink);
        }
        sink.end(Ok(Batch::Put(vec![item(text)])));
    }
    fn tabs(&self, _: &Item) -> Vec<Tab> {
        vec![Tab::new("about", "About", "")]
    }
    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        match self.names.held()[..] {
            [] => sink.done(Ok(())),
            ["broken"] => sink.done(Err(Problem::new("No network"))),
            ref names => {
                sink.end(Ok(Doc::of([Block::note(format!("{} {}", item.name, names.len()))])))
            }
        }
    }
    fn actions(&self, _: &Item) -> Vec<Action> {
        let known = self.known.load(SeqCst).then(|| Action::new("known", "Known", ""));
        let all = [Action::new("first", "First", "").rank(20), Action::new("next", "Next", "")];
        all.into_iter().chain(known).collect()
    }
    fn look(&self, _: &Item) -> Option<Look> {
        let known = Arc::clone(&self.known);
        Some(Box::new(move || !known.swap(true, SeqCst)))
    }
    fn creators(&self, _: Option<&Item>) -> Vec<Action> {
        let address = Field::new("address", "Address", FieldKind::Text);
        vec![Action::new("clone", "Clone", "").fields([address])]
    }
    fn run(&self, _: Option<&Item>, _: &str, _: &Values, sink: Sink<Step>) {
        sink.finish(Ok(Outcome::default().changed(["fleet:one".to_string()])));
    }
}

/// A host in a world where jobs wait until the test lets them run.
struct Scene {
    world: Arc<Memory>,
    jobs: Arc<Mutex<Vec<Job>>>,
    clock: Arc<AtomicI64>,
    fakes: Vec<Arc<Fake>>,
    host: Arc<Host>,
}

impl Scene {
    fn new(config: &str, fakes: impl IntoIterator<Item = Fake>) -> Self {
        let jobs = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(AtomicI64::new(NOW));
        let (queue, time) = (Arc::clone(&jobs), Arc::clone(&clock));
        let world = Memory::new(move |job| queue.held().push(job))
            .clock(move || time.load(SeqCst))
            .with(Place::Config, FILE, config);
        let world = Arc::new(world);
        let fakes = fakes.into_iter().map(Arc::new).collect::<Vec<_>>();
        let host = Host::start(Arc::clone(&world) as _, plugins(&fakes));
        let scene = Self { world, jobs, clock, fakes, host };
        scene.work();
        scene
    }

    /// The app starts once more, and no job ran yet.
    fn again(&self) -> Arc<Host> {
        Host::start(Arc::clone(&self.world) as _, plugins(&self.fakes))
    }

    fn work(&self) {
        loop {
            let jobs = std::mem::take(&mut *self.jobs.held());
            if jobs.is_empty() {
                return;
            }
            jobs.into_iter().for_each(|job| job());
        }
    }

    fn names(&self) -> Vec<String> {
        self.work();
        names(&self.host)
    }

    fn file(&self, place: Place, name: &str) -> String {
        self.world.read(place, name).expect("it reads").expect("it is there")
    }
}

fn plugins(fakes: &[Arc<Fake>]) -> Vec<Arc<dyn Plugin>> {
    fakes.iter().map(|fake| Arc::clone(fake) as _).collect()
}

fn names(host: &Host) -> Vec<String> {
    host.catalog().entries.iter().map(|entry| entry.item.name.clone()).collect()
}

/// A function that remembers what it hears.
fn ear<T: Send + 'static>() -> (Arc<Mutex<Vec<T>>>, impl Fn(T) + Send + Sync + 'static) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let put = Arc::clone(&heard);
    (heard, move |news| put.held().push(news))
}

/// Everything that changed since then.
fn news(host: &Host) -> Arc<Mutex<Vec<Change>>> {
    let (heard, hear) = ear();
    host.on_change(move |change| hear(change.clone()));
    heard
}

// spec: docs/specs/freshness.md#1
#[test]
fn the_list_is_there_before_anyone_looks() {
    let scene = Scene::new(ONE, [fake("fake", &["reef", "tide"])]);
    scene.fakes[0].looks();
    let host = scene.again();
    let names = |host: &Host| {
        let catalog = host.catalog();
        catalog.entries.iter().map(|entry| entry.item.name.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(&host), names(&scene.host));
    assert_eq!((names(&host).len(), scene.fakes[0].looks()), (2, 0));
}

// spec: docs/specs/freshness.md#2
#[test]
fn a_look_that_fails_loses_nothing() {
    let scene = Scene::new(ONE, [fake("fake", &["reef", "tide"])]);
    let fake = &scene.fakes[0];
    // The next start has no network. It shows the last list and says why.
    fake.bring(&[]);
    let host = scene.again();
    assert_eq!(names(&host), ["reef", "tide"], "before any plugin ran");
    let source = || host.catalog().sources[0].clone();
    assert!(source().loading && source().items == 2);
    let after = || {
        scene.work();
        names(&host)
    };
    assert_eq!(after(), ["half", "reef", "tide"], "what it did find is true");
    assert!(!source().loading && source().problem.is_some());
    assert_eq!(names(&scene.again()), ["half", "reef", "tide"], "it is saved");

    let small = || host.refresh(&["/one/path".to_string()]);
    fake.bring(&["gull"]);
    small();
    assert_eq!(after(), ["gull", "half", "reef", "tide"], "a small look removes nothing");
    assert!(source().problem.is_some(), "and hides no problem");
    fake.bring(&["tide"]);
    host.refresh(&[]);
    assert_eq!(after(), ["tide"], "a complete list removes the rest");
    assert!(source().problem.is_none());
    let version = host.catalog().version;
    small();
    scene.work();
    assert_eq!(host.catalog().version, version, "no news, no change");
}

// spec: docs/specs/freshness.md#2
#[test]
fn what_a_look_could_not_see_stays() {
    let scene = Scene::new(ONE, [waiting()]);
    let below = |name: &str, parent: &str| Item { parent: Some(id(parent)), ..item(name) };
    let all = vec![item("a"), below("b", "a"), below("c", "b"), item("d"), below("e", "e")];
    let look = |batches: Vec<Batch>| {
        scene.host.refresh(&[]);
        scene.work();
        let sink = scene.fakes[0].sinks.held().pop().expect("it looks");
        batches.into_iter().chain([Batch::Complete]).for_each(|batch| sink.put(batch));
        sink.done(Ok(()));
        scene.names()
    };
    assert_eq!(look(vec![Batch::Put(all)]).len(), 5);
    let seen = || Batch::Put(vec![item("a")]);
    assert_eq!(look(vec![seen(), Batch::Unsure(vec![id("a")])]), ["a", "b", "c"]);
    assert_eq!(look(vec![seen()]), ["a"]);
}

// spec: docs/specs/freshness.md#3
#[test]
fn a_stopped_look_changes_nothing_any_more() {
    let scene = Scene::new(ONE, [waiting()]);
    scene.fakes[0].sinks.held()[0].put(Batch::Put(vec![item("reef"), item("tide")]));
    scene.host.refresh(&[]);
    let number = scene.host.state.held().found[0].number;
    let stopped = Cancel::default();
    stopped.cancel();
    // It passed its own check a moment before it was stopped.
    scene.host.scanned(number, false, &stopped, Event::Item(Batch::Complete));
    scene.host.scanned(number, false, &stopped, Event::Done(Ok(())));
    assert_eq!(scene.names(), ["reef", "tide"]);
    assert!(scene.host.catalog().sources[0].loading);
}

// spec: docs/specs/user-data.md#4
#[test]
fn two_programs_keep_the_marks_of_each_other() {
    let scene = Scene::new(ONE, [fake("fake", &["reef", "tide"])]);
    let (app, shell) = (&scene.host, scene.again());
    let tags = Some(vec!["sea".to_string()]);
    shell.mark(&id("reef"), |mark| mark.tags.clone_from(&tags)).expect("it saves");
    app.opened(&id("tide")).expect("it saves");
    assert_eq!(app.marked(&id("reef")).tags, tags);
    shell.reload_user().expect("it reads");
    assert_eq!(shell.marked(&id("tide")).opened, Some(NOW));
    let next = scene.again();
    assert_eq!(Some(next.catalog().get(&id("reef")).expect("reef").item.tags.clone()), tags);
}

/// Its files are slow: `meanwhile` runs while one is changed.
struct Slow {
    memory: Memory,
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl World for Slow {
    fn inner(&self) -> Option<&dyn World> {
        Some(&self.memory)
    }
    fn now(&self) -> i64 {
        NOW
    }
    fn spawn(&self, urgent: bool, job: Job) {
        self.memory.spawn(urgent, job);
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
}

// spec: docs/specs/user-data.md#4
#[test]
fn nobody_waits_for_a_file_that_is_slow_to_change() {
    let memory = Memory::new(|job| job()).with(Place::Config, FILE, ONE);
    let world = Arc::new(Slow { memory, meanwhile: Mutex::default() });
    let host = Host::start(Arc::clone(&world) as _, vec![Arc::new(fake("fake", &["reef"]))]);
    let asked = Arc::clone(&host);
    *world.meanwhile.held() = Some(Box::new(move || {
        let (send, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            asked.rebuild();
            send.send((asked.searching(), asked.live().len(), asked.marked(&id("reef")).opened))
        });
        let answer = answer.recv_timeout(std::time::Duration::from_secs(20));
        assert_eq!(answer.expect("it answers meanwhile"), (false, 0, None));
    }));
    host.opened(&id("reef")).expect("it saves");
    assert!(world.meanwhile.held().is_none(), "it was asked");
    assert_eq!(host.marked(&id("reef")).opened, Some(NOW));
}

// spec: docs/specs/user-data.md#5
#[test]
fn marks_that_nobody_can_read_stay_and_someone_hears_of_it() {
    let scene = Scene::new(ONE, [fake("fake", &["reef"])]);
    let old = "{\"fake:tide\": {\"note\": \"precious\"},}";
    scene.world.write(Place::User, MARKS, old).expect("it writes");
    let host = scene.again();
    // It happened before anyone could listen.
    assert!(matches!(&news(&host).held()[..], [Change::Trouble(_)]));
    let problem = host.opened(&id("reef")).expect_err("no");
    assert!(problem.to_string().contains(MARKS), "{problem}");
    assert_eq!(scene.file(Place::User, MARKS), old);
    assert_eq!(host.marked(&id("reef")), Mark::default(), "nothing changed");
}

// spec: docs/specs/user-data.md#2,3
#[test]
fn a_note_stays_when_the_clone_comes_and_goes() {
    let scene = Scene::new(ONE, [waiting()]);
    let host = &scene.host;
    let sink = scene.fakes[0].sinks.held().remove(0);
    let put = |batch| {
        sink.put(batch);
        scene.work();
    };
    let same = |name: &str, tier| Item { tier, same_as: vec!["git:x".into()], ..item(name) };
    let (page, clone) = (same("page", Tier::Mine), same("clone", Tier::Here));
    put(Batch::Put(vec![page.clone()]));
    let note = Some("precious".to_string());
    host.mark(&page.id, |mark| mark.note.clone_from(&note)).expect("it saves");
    put(Batch::Put(vec![clone.clone()]));
    host.opened(&clone.id).expect("it saves");
    scene.work();
    let shown = |id: &ItemId| host.catalog().get(id).expect("it is there").note.clone();
    assert_eq!((shown(&clone.id), host.marked(&clone.id).note), (note.clone(), note.clone()));
    put(Batch::Gone(vec![clone.id.clone()]));
    assert_eq!((shown(&page.id), host.marked(&page.id).opened), (note, Some(NOW)));
}

// spec: docs/specs/search.md#11
#[test]
fn a_live_search_joins_and_leaves() {
    let scene = Scene::new(ONE, [fake("fake", &["reef"])]);
    let host = &scene.host;
    host.search("whale");
    host.search("shark");
    assert!(host.searching());
    assert_eq!(scene.names(), ["reef", "shark"], "only the last search counts");
    assert!(!host.searching());
    // Those of the last search stay until the new one has its answer.
    host.search("whale");
    host.rebuild();
    assert_eq!(names(host), ["reef", "shark"]);
    assert_eq!(host.live(), [id("shark")].into());
    assert_eq!(scene.names(), ["reef", "whale"]);
    // What the user opened stays, also after a restart.
    host.opened(&id("whale")).expect("it saves");
    host.search("shark");
    scene.work();
    host.search("");
    assert_eq!(scene.names(), ["reef", "whale"]);
    assert_eq!(names(&scene.again()), ["reef", "whale"]);
}

#[test]
fn a_world_may_run_each_job_at_once() {
    let world = Memory::new(|job| job()).with(Place::Config, FILE, ONE);
    let host = Host::start(Arc::new(world), vec![Arc::new(fake("fake", &["reef"]))]);
    host.search("whale");
    assert_eq!((names(&host).len(), host.searching()), (2, false));
    host.search("");
    host.opened(&id("reef")).expect("it saves");
    host.clear_cache().expect("it clears");
    host.write_config("sources = []\n").expect("valid");
    assert!(names(&host).is_empty());
}

/// It brings one thing, and breaks at anything else.
struct Wreck;

impl Plugin for Wreck {
    fn info(&self) -> Info {
        Info { id: "wreck".to_string(), ..Info::default() }
    }
    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        sink.put(Batch::Put(vec![item("reef")]));
        assert!(!scan.fresh, "it breaks");
        sink.end(Ok(Batch::Complete));
    }
    fn search(&self, _: &Scan, _: &str, _: Sink<Batch>) {
        panic!("it breaks");
    }
}

// spec: docs/specs/plugins.md#7
#[test]
fn a_plugin_that_panics_says_so() {
    let run = |job: Job| drop(std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)));
    let config = "[[sources]]\nplugin = \"wreck\"\n";
    let world = Memory::new(run).with(Place::Config, FILE, config);
    let host = Host::start(Arc::new(world), vec![Arc::new(Wreck)]);
    let source = || host.catalog().sources[0].clone();
    assert!(source().problem.is_none());
    host.renew();
    assert!(!source().loading && source().problem.is_some_and(|why| why.cause.is_some()));
    assert_eq!(names(&host), ["reef"], "what it brought stays");
    let news = news(&host);
    host.search("whale");
    assert!(!host.searching());
    assert!(news.held().iter().any(|news| matches!(news, Change::Trouble(_))));
}

// spec: docs/specs/search.md#10
#[test]
fn only_a_near_source_is_always_asked() {
    let mut near = fake("near", &["shell"]);
    near.info.near = true;
    let config = format!("{ONE}[[sources]]\nplugin = \"near\"\n");
    let scene = Scene::new(&config, [fake("fake", &["reef"]), near]);
    let asked = |far: bool| {
        scene.fakes.iter().for_each(|fake| {
            fake.looks();
        });
        scene.host.search_in("whale", far);
        scene.work();
        [0, 1].map(|at| scene.fakes[at].looks())
    };
    assert_eq!(asked(false), [0, 1]);
    assert_eq!(asked(true), [1, 1]);
    assert_eq!(scene.names(), ["reef", "shell", "whale"]);
}

// spec: docs/specs/search.md#10
#[test]
fn a_search_goes_beyond_the_lists_when_it_says_enough() {
    let mut near = fake("near", &["shell"]);
    (near.info.near, near.info.on_request) = (true, vec!["is:dirty".to_string()]);
    let config = format!("{ONE}[[sources]]\nplugin = \"near\"\n");
    let scene = Scene::new(&config, [fake("fake", &["reef"]), near]);
    for (text, here, asked, found) in [
        ("whale", 7, [1, 1], Some("whale")),
        ("whale", 8, [0, 1], Some("whale")),
        ("wh", 0, [0, 0], None),
        ("a b", 0, [1, 1], Some("a b")),
        ("wh !ale", 0, [0, 0], None),
        ("@a", 0, [1, 1], Some("@a")),
        ("in:near", 8, [0, 1], Some("in:near")),
        ("!in:near", 0, [0, 0], None),
        ("#a", 0, [0, 0], None),
        // A question of its own, whatever else there is.
        ("whale is:dirty", 8, [1, 1], Some("is:dirty")),
    ] {
        let looks = || [0, 1].map(|at| scene.fakes[at].looks());
        looks();
        scene.host.look_beyond(text, here);
        scene.work();
        assert_eq!(looks(), asked, "{text}");
        // The answer of a fake is what it was asked for.
        let names = scene.names();
        let live = names.iter().find(|name| !["reef", "shell"].contains(&name.as_str()));
        assert_eq!(live.map(String::as_str), found, "{text}");
    }
}

#[test]
fn a_far_find_leaves_when_only_near_sources_are_asked() {
    let mut near = fake("near", &["shell"]);
    near.info.near = true;
    near.waits = true;
    let config = format!("{ONE}[[sources]]\nplugin = \"near\"\n");
    let scene = Scene::new(&config, [fake("fake", &["reef"]), near]);
    scene.host.search_in("whale", true);
    assert_eq!(scene.names(), ["reef", "whale"]);
    scene.host.search_in("whales", false);
    assert_eq!(scene.names(), ["reef"]);
}

// spec: docs/specs/user-data.md#9
#[test]
fn nothing_of_a_private_plugin_is_kept_on_the_disk() {
    let mut shell = fake("shell", &["whale"]);
    shell.info.private = true;
    let config = format!("{ONE}[[sources]]\nplugin = \"shell\"\n");
    let scene = Scene::new(&config, [fake("fake", &["reef"]), shell]);
    let cache = |scene: &Scene| {
        let mut all = String::new();
        for folder in ["items", "tabs", "previews"] {
            for file in scene.world.list(Place::Cache, folder).expect("it lists") {
                let name = format!("{folder}/{file}");
                let text = scene.world.read(Place::Cache, &name).expect("it reads");
                all += &format!("{name} {}\n", text.expect("there"));
            }
        }
        all
    };
    // Also what another plugin shows of it.
    for name in ["reef", "whale"] {
        let item = scene.host.catalog().get(&id(name)).expect("listed").item.clone();
        for tab in scene.host.all_tabs(&item) {
            scene.host.preview(&item, &tab, |_| {});
        }
    }
    scene.work();
    let kept = cache(&scene);
    assert!(kept.contains("items/") && kept.contains("tabs/"), "{kept}");
    assert!(kept.contains("reef") && !kept.contains("whale"), "{kept}");

    // What an older version wrote goes, and only that.
    let old = json!({ "source": { "plugin": "shell" }, "items": [item("whale")] }).to_string();
    scene.world.write(Place::Cache, "items/old.json", &old).expect("written");
    scene.world.write(Place::Cache, "previews/old.json", "whale").expect("written");
    let next = Scene { host: scene.again(), ..scene };
    next.work();
    let kept = cache(&next);
    assert!(kept.contains("reef") && !kept.contains("whale"), "{kept}");
    assert_eq!(next.names(), ["reef", "whale"], "the plugin brings its own again");
}

/// The user gives the names, so what is private cannot hang on them.
// spec: docs/specs/user-data.md#9,10
#[test]
fn a_name_that_two_sources_have_opens_nothing_private() {
    let source = |plugin: &str, name: &str| {
        format!("[[sources]]\nplugin = \"{plugin}\"\nname = \"{name}\"\n")
    };
    for (one, two) in [("mine", "mine"), ("shell", "other")] {
        let mut shell = fake("shell", &["whale"]);
        shell.info.private = true;
        let config = format!("{}{}", source("fake", one), source("shell", two));
        let scene = Scene::new(&config, [fake("fake", &["reef"]), shell]);
        let whale = match one == two {
            true => scene.host.catalog().get(&id("whale")).expect("listed").item.clone(),
            // As a preview of the plugin brings it.
            false => Item { sources: vec!["shell".to_string()], ..item("whale") },
        };
        let tab = scene.host.all_tabs(&whale).into_iter().find(|tab| tab.plugin == "fake");
        scene.host.preview(&whale, &tab.expect("the other one shows it too"), |_| {});
        scene.work();
        let tabs = scene.world.list(Place::Cache, "tabs").expect("it lists");
        assert!(tabs.is_empty(), "{one} and {two}: {tabs:?}");
        scene.host.search("shark");
        scene.work();
        if one == two {
            scene.host.opened(&id("shark")).expect("it saves");
            let kept = scene.world.read(Place::User, KEPT).expect("it reads");
            assert!(!kept.unwrap_or_default().contains("shark"));
        }
    }
}

// spec: docs/specs/user-data.md#10
#[test]
fn what_is_private_and_gone_leaves_only_what_the_user_said() {
    let mut shell = fake("fake", &["reef", "tide", "whale"]);
    shell.info.private = true;
    let scene = Scene::new(ONE, [shell]);
    for name in ["reef", "tide", "whale"] {
        scene.host.opened(&id(name)).expect("it saves");
    }
    scene.host.mark(&id("tide"), |mark| mark.note = Some("mine".to_string())).expect("it saves");
    scene.fakes[0].bring(&["whale"]);
    scene.host.renew();
    scene.work();
    let marks = scene.world.read(Place::User, MARKS).expect("it reads").expect("there");
    assert!(marks.contains("whale") && marks.contains("mine"), "{marks}");
    assert!(!marks.contains("reef"), "{marks}");
    // One of a search is used and not copied into a file, until the user says
    // something about it.
    scene.host.search("shark");
    scene.work();
    let kept = || scene.world.read(Place::User, KEPT).expect("it reads").unwrap_or_default();
    scene.host.opened(&id("shark")).expect("it saves");
    assert!(!kept().contains("shark"));
    scene.host.mark(&id("shark"), |mark| mark.note = Some("big".to_string())).expect("it saves");
    assert!(kept().contains("shark"));
}

// spec: docs/specs/clipboard.md#7
// spec: docs/specs/previews.md#9
#[test]
fn a_private_preview_never_reaches_the_disk() {
    let mut private = fake("private", &["shell"]);
    private.info.private = true;
    let scene = Scene::new(ONE, [fake("fake", &["reef"]), private]);
    let item = item("reef");
    let tabs = scene.host.all_tabs(&item);
    for tab in &tabs {
        scene.host.preview(&item, tab, |_| {});
    }
    scene.work();
    let known = |host: &Host| {
        let known = tabs.iter().filter(|tab| host.known_preview(&item, tab).is_some());
        known.map(|tab| tab.plugin.clone()).collect::<Vec<_>>()
    };
    assert_eq!(known(&scene.host), ["fake", "private"]);
    assert_eq!(known(&scene.again()), ["fake"]);
}

#[test]
fn an_opened_branch_does_not_outlive_its_use() {
    let scene = Scene::new(ONE, [fake("fake", &["reef", "tide"])]);
    let branch = Item { parent: Some(id("reef")), ..Item::new(id("whale"), "branch", "whale") };
    let kept = json!({ "fake:whale": ["fake", branch] }).to_string();
    scene.world.write(Place::User, KEPT, &kept).expect("it writes");
    let host = scene.again();
    let after = || {
        scene.work();
        names(&host)
    };
    host.opened(&id("whale")).expect("it saves");
    assert_eq!(after(), ["reef", "tide"], "it has a checkout now");
    host.mark(&id("whale"), |mark| mark.note = Some("mine".to_string())).expect("it saves");
    assert_eq!(after(), ["reef", "tide", "whale"]);
    scene.fakes[0].bring(&["tide"]);
    host.refresh(&[]);
    assert_eq!(after(), ["tide"], "its repo is gone");
}

// spec: docs/specs/previews.md#5
#[test]
fn the_closest_level_says_which_previews_show() {
    let scene = Scene::new(ONE, [fake("fake", &["reef", "tide"])]);
    let host = &scene.host;
    let (reef, tide) = (item("reef"), item("tide"));
    let off = || Some(Arrangement { off: vec!["fake/about".to_string()], ..Default::default() });
    let level = |item: &Item| host.layout(item).0;
    let shown = || [&reef, &tide].map(|item| host.tabs(item).len());
    assert_eq!((level(&reef), shown()), (Level::All, [1, 1]));
    host.use_level("Rows", &reef, &Level::Item, off().as_ref()).expect("it saves");
    assert_eq!((level(&reef), shown()), (Level::Item, [0, 1]));
    assert_eq!(host.all_tabs(&reef).len(), 1, "it is only turned off");
    // A wider level takes over: the item says nothing any more.
    let [_, (like, name), _] = host.levels(&reef);
    assert_eq!(name, "Repos elsewhere");
    host.use_level("Rows", &reef, &like, off().as_ref()).expect("it saves");
    assert_eq!((level(&reef), level(&tide), shown()), (like.clone(), like, [0, 0]));
    assert!(scene.file(Place::Config, FILE).contains("[[preview.layouts]]"));
    let folder = Item { kind: "folder".to_string(), ..tide.clone() };
    assert_eq!(level(&folder), Level::All);
    host.use_level("Rows", &reef, &Level::All, None).expect("it saves");
    assert_eq!((level(&tide), shown()), (Level::All, [1, 1]));
}

// spec: docs/specs/settings.md#5
#[test]
fn moved_rows_and_a_new_preview_can_be_undone() {
    let config = format!(
        "[preview]\nremember = \"1h\" # mine\noff = [\n  \"fake/x\", # slow\n]\n\n\
         [[preview.layouts]]\nwhen = \"kind:folder\"\ntop = [] # none\n\n{ONE}"
    );
    let scene = Scene::new(&config, [fake("fake", &["reef"])]);
    let (host, reef) = (&scene.host, item("reef"));
    let [_, (like, _), _] = host.levels(&reef);
    let rows = |text: &str| Arrangement { bottom: vec![text.to_string()], ..Default::default() };
    let (one, two) = (rows("fake/about"), rows("fake/x"));
    host.use_level("Wide", &reef, &Level::All, Some(&one)).expect("it saves");
    host.use_level("Narrow", &reef, &Level::Item, Some(&two)).expect("it saves");
    // The item lets go and the config takes over, in one step.
    host.use_level("Alike", &reef, &like, Some(&two)).expect("it saves");
    let text = scene.file(Place::Config, FILE);
    for kept in ["remember = \"1h\" # mine", "when = \"kind:folder\"\ntop = [] # none"] {
        assert!(text.contains(kept), "{text}");
    }
    for (what, then) in [
        ("Alike", (Level::Item, two.clone())),
        ("Narrow", (Level::All, one)),
        ("Wide", (Level::All, rows_of(&config))),
    ] {
        assert_eq!(host.undo(false).expect("undo").as_deref(), Some(what));
        assert_eq!(host.layout(&reef), then);
    }
    assert_eq!(scene.file(Place::Config, FILE), config);
    for _ in 0..3 {
        host.undo(true).expect("again");
    }
    assert_eq!(host.layout(&reef), (like, two));
    // What somebody else said about the item since then stays.
    host.use_level("Mine", &reef, &Level::Item, Some(&rows("a"))).expect("it saves");
    host.mark(&reef.id, |mark| mark.previews = Some(rows("b"))).expect("it saves");
    assert!(host.undo(false).is_err());
    assert_eq!(host.layout(&reef), (Level::Item, rows("b")));
    assert_eq!(host.last_change().as_deref(), Some("Mine"));

    let before = scene.file(Place::Config, FILE);
    let values =
        crate::plugin::values([("kind", "site"), ("title", "Logs"), ("site", "https://x.example")]);
    crate::user_preview::add(host, &values).expect("it saves");
    assert_eq!(host.config().previews.len(), 1);
    assert_eq!(host.undo(false).expect("undo").as_deref(), Some("Add Logs"));
    assert_eq!(scene.file(Place::Config, FILE), before);
}

fn rows_of(config: &str) -> Arrangement {
    Config::parse(config, &crate::product::Product::BARE).expect("valid").preview.rows()
}

// spec: docs/specs/previews.md#1
#[test]
fn a_preview_shows_what_it_knew_first() {
    let scene = Scene::new(ONE, [fake("fake", &["reef"])]);
    let tab = scene.host.tabs(&item("reef")).remove(0);
    let look = |names: &[&'static str]| {
        scene.fakes[0].bring(names);
        if !names.is_empty() {
            // As after a start: what is known is in the cache.
            *scene.host.docs.held() = Docs::default();
        }
        let (heard, hear) = ear();
        scene.host.preview(&item("reef"), &tab, move |answer| {
            if let Preview::Doc { doc, fresh } = answer {
                hear((doc, fresh));
            }
        });
        scene.work();
        let heard = std::mem::take(&mut *heard.held());
        heard.into_iter().map(|(doc, fresh)| match &doc.blocks[0] {
            Block::Note { text } => (text.clone(), fresh),
            other => panic!("no note: {other:?}"),
        })
    };
    let (one, two) = ("reef 1".to_string(), "reef 2".to_string());
    assert!(look(&["reef"]).eq([(one.clone(), true)]));
    assert!(look(&["reef", "tide"]).eq([(one, false), (two.clone(), true)]));
    for names in [&["broken"][..], &[]] {
        assert!(look(names).eq([(two.clone(), false)]), "the last known state");
    }
    assert!(look(&[]).eq([]), "what is gone does not come back");
}

// spec: docs/specs/actions.md#5
#[test]
fn a_short_action_gets_its_fields() {
    let scene = Scene::new(ONE, [fake("fake", &["reef"])]);
    let short = |id: &str| Action::new(id, "", "").of("fake").value("address", "x/y");
    let whole = scene.host.complete(None, &short("clone").value("more", "1"));
    let (whole, _) = whole.expect("the plugin offers it");
    assert_eq!((whole.label.as_str(), whole.fields[0].value.as_str()), ("Clone", "x/y"));
    assert!(whole.values.keys().eq(["more"]), "a field is no fixed value");
    assert!(scene.host.complete(None, &short("other")).is_none());
}

// spec: docs/specs/freshness.md#12
#[test]
fn only_a_new_source_is_looked_at() {
    let scene = Scene::new(ONE, [fake("fake", &["reef"])]);
    let looks = |change: &str| {
        scene.host.write_config(&format!("{change}\n{ONE}")).expect("valid");
        scene.work();
        scene.fakes[0].looks()
    };
    looks("");
    assert_eq!(looks("[look]\nsize = 20\n"), 0, "a theme brings no items");
    assert_eq!(looks("[plugins.fake]\ndeep = true\n"), 1);
    assert_eq!(looks("[[sources]]\nplugin = \"fake\"\nname = \"two\"\n"), 2);
    scene.host.reload_config().expect("valid");
    scene.work();
    assert_eq!(scene.fakes[0].looks(), 0, "nothing is new");
    assert!(scene.host.write_config("[look]\nthem = 1\n").is_err());
    assert_eq!(scene.names(), ["reef"], "a bad config changes nothing");
}

// spec: docs/specs/settings.md#7
#[test]
fn a_source_on_trial_changes_nothing() {
    let scene = Scene::new("sources = []\n", [fake("fake", &["reef", "tide"])]);
    let source = Source { plugin: "fake".to_string(), ..Source::default() };
    let (heard, hear) = ear();
    scene.host.try_source(&source, move |event| match event {
        Event::Item(items) => hear(items.len()),
        Event::Done(result) => result.expect("it works"),
    });
    assert!(scene.names().is_empty());
    assert_eq!(heard.held()[..], [2]);
    assert!(scene.fakes[0].looks.held()[0].trial);
}

// spec: docs/specs/plugins.md#10
#[test]
fn a_plugin_from_a_folder_can_change() {
    let from_folder = |name| {
        let mut fake = fake("fake", &[name]);
        fake.info.folder = Some("/plugins/fake".to_string());
        fake
    };
    let scene = Scene::new(ONE, [from_folder("reef")]);
    let news = news(&scene.host);
    scene.host.use_folder_plugins(vec![Arc::new(from_folder("tide"))]);
    assert_eq!(scene.names(), ["tide"]);
    assert!(news.held().contains(&Change::Plugins));
    assert_eq!(scene.host.plugins().filter(|info| info.id == "fake").count(), 1);
    scene.host.use_folder_plugins(Vec::new());
    assert_eq!(scene.names(), ["tide"], "what it brought stays");
    assert!(scene.host.catalog().sources[0].problem.is_some());
}

#[test]
fn a_cleared_cache_fills_again() {
    let scene = Scene::new(ONE, [fake("fake", &["reef"])]);
    let saved = || scene.world.list(Place::Cache, "items").expect("it lists").len();
    scene.host.clear_cache().expect("it clears");
    assert_eq!(saved(), 0);
    scene.work();
    assert_eq!(saved(), 1);
}

// spec: docs/specs/actions.md#1
#[test]
fn the_user_hides_and_moves_actions() {
    let own = "[action_overrides.\"fake:first\"]\nhide = true\n\
               [action_overrides.next]\nrank = 50\n";
    let scene = Scene::new(own, [fake("fake", &["reef"])]);
    let actions = scene.host.actions(&item("reef"));
    assert_eq!((actions.len(), actions[0].id.as_str(), actions[0].rank), (1, "next", 50));
    let all = scene.host.all_actions(&item("reef"));
    assert!(all
        .iter()
        .map(|(action, hidden)| (action.id.as_str(), *hidden))
        .eq([("next", false), ("first", true)]));
}

// spec: docs/specs/actions.md#11
// spec: docs/specs/plugins.md#12
#[test]
fn actions_follow_what_a_plugin_looks_up_in_a_job() {
    let scene = Scene::new("sources = []\n", [fake("fake", &["reef"])]);
    let news = news(&scene.host);
    scene.host.learn(&item("reef"));
    assert_eq!(scene.host.actions(&item("reef")).len(), 2, "it only runs in a job");
    scene.work();
    assert_eq!(scene.host.actions(&item("reef")).len(), 3);
    let (ended, end) = ear();
    scene.host.learn_then(&item("reef"), move || end(()));
    assert!(ended.held().is_empty(), "one still looks");
    scene.work();
    assert_eq!(ended.held().len(), 1);
    assert_eq!(news.held()[..], [Change::Actions], "the second look found nothing new");
}

#[test]
fn sources_do_not_mix_when_the_config_changes_during_a_look() {
    let config = |paths: &[&str]| {
        let source = |path| format!("{ONE}path = \"{path}\"\n");
        paths.iter().map(source).collect::<String>()
    };
    let scene = Scene::new(&config(&["a", "b", "c"]), [waiting()]);
    let answer = || {
        let fake = &scene.fakes[0];
        let looks = std::mem::take(&mut *fake.looks.held());
        for (scan, sink) in looks.iter().zip(fake.sinks.held().drain(..)) {
            let path = scan.options["path"].as_str().expect("a path");
            sink.put(Batch::Put(vec![item(path)]));
            sink.end(Ok(Batch::Complete));
        }
        scene.names()
    };
    assert_eq!(answer(), ["a", "b", "c"]);
    scene.host.refresh(&[]);
    scene.work();
    scene.host.write_config(&config(&["c", "b"])).expect("valid");
    scene.work();
    let stopped = |sink: &Sink<Batch>| sink.cancel.is_cancelled();
    assert!(scene.fakes[0].sinks.held().iter().map(stopped).eq([true, false, false]));
    assert_eq!(answer(), ["c", "b"]);
    assert!(scene.host.catalog().sources.iter().all(|one| !one.loading));
    assert_eq!(names(&scene.again()), ["c", "b"], "the cache does not mix them");
}

// spec: docs/specs/actions.md#5
#[test]
fn a_recipe_without_a_value_runs_nothing() {
    let config = "[[create]]\nid = \"r\"\nlabel = \"R\"\nrun = [\"tool\", \"{path}\"]\n";
    let scene = Scene::new(config, []);
    let recipe = scene.host.creators(None).remove(0);
    let (heard, hear) = ear();
    scene.host.run(None, &recipe, &Values::new(), move |event| match event {
        Event::Item(step) => panic!("{step:?}"),
        Event::Done(result) => hear(result.expect_err("no value").to_string()),
    });
    scene.work();
    assert!(matches!(&heard.held()[..], [only] if only.contains("{path}")));
}

#[test]
fn an_action_can_ask_where_an_item_comes_from() {
    let action = |(id, when): (&str, &str)| {
        format!("[[actions]]\nid = \"{id}\"\nwhen = \"{when}\"\nrun = [\"x\"]\n")
    };
    let actions = [("here", "in:fake"), ("not-here", "in:other"), ("old", "opened:<7d")];
    let config = format!("{ONE}{}", actions.map(action).concat());
    let scene = Scene::new(&config, [fake("fake", &["reef"])]);
    let own = || {
        scene.work();
        let actions = scene.host.actions(&scene.host.catalog().entries[0].item);
        // They come first.
        let own = actions.into_iter().take_while(|action| action.plugin == crate::user::ID);
        own.map(|action| action.id).collect::<Vec<_>>()
    };
    assert_eq!(own(), ["here"]);
    scene.host.opened(&id("reef")).expect("it saves");
    assert_eq!(own(), ["here", "old"]);
}

#[test]
fn only_those_who_live_from_files_hear_of_the_disk() {
    let ids = ["files", "fleet", "other"];
    let fakes = ids.map(|id| {
        let mut fake = fake(id, &["reef"]);
        fake.info.paths = id == "files";
        fake
    });
    let config = ids.map(|id| format!("[[sources]]\nplugin = \"{id}\"\n")).concat();
    let scene = Scene::new(&config, fakes);
    let looks = || {
        scene.work();
        scene.fakes.iter().map(|fake| fake.looks()).collect::<Vec<_>>()
    };
    assert_eq!(looks(), [1, 1, 1]);
    scene.host.refresh(&["/code/reef".to_string()]);
    assert_eq!(looks(), [1, 0, 0]);
    // Its own action changed one of its items.
    scene.host.run(None, &Action::new("x", "", "").of("fleet"), &Values::new(), |_| {});
    assert_eq!(looks(), [1, 1, 0]);

    scene.host.due();
    assert_eq!(looks(), [0, 0, 0], "the last look is fresh");
    scene.clock.fetch_add(PATIENCE + 1, SeqCst);
    scene.host.due();
    assert_eq!(looks(), [0, 1, 1], "the watcher follows the files");
    // A look that failed is due again soon, but not at once.
    scene.fakes[2].bring(&[]);
    scene.clock.fetch_add(PATIENCE + 1, SeqCst);
    scene.host.due();
    looks();
    scene.host.due();
    assert_eq!(looks(), [0, 0, 0]);
    scene.clock.fetch_add(40, SeqCst);
    scene.host.due();
    assert_eq!(looks(), [0, 0, 1]);
}

// spec: docs/specs/settings.md#12
#[test]
fn an_old_config_has_a_way_out() {
    let old = "[paths]\nindex_folders = [\"/code\"]\n[actions]\ninclude_defaults = true\n";
    let scene = Scene::new(old, []);
    scene.world.write(Place::Config, "config.old.toml", "older").expect("it writes");
    let heard = news(&scene.host);
    let Some(Change::Trouble(problem)) = heard.held().first().cloned() else {
        panic!("it says so");
    };
    assert_eq!(problem.fixes[0].id, "fresh-config");
    let name = scene.host.fresh_config().expect("it works");
    assert_eq!(name.as_deref(), Some("config.old-2.toml"));
    assert_eq!(scene.file(Place::Config, "config.old-2.toml"), old);
    scene.host.set("look.size", "look.size", &json!(20)).expect("settings work again");
}

// spec: docs/specs/actions.md#7
#[test]
fn a_stopped_run_that_finished_says_so() {
    let scene = Scene::new("sources = []\n", [fake("fake", &["reef"])]);
    let (heard, hear) = ear();
    let action = Action::new("x", "", "").of("fake");
    let cancel = scene.host.run(None, &action, &Values::new(), move |event| {
        hear(matches!(event, Event::Item(Step::Finished(_))));
    });
    cancel.cancel();
    scene.work();
    assert_eq!(heard.held()[..], [true, false]);
}

#[test]
fn a_glance_does_not_wait_again_for_a_source_with_nothing() {
    let mut slow = waiting();
    slow.info.slow = true;
    let scene = Scene::new(ONE, [slow]);
    let fake = &scene.fakes[0];
    let glance = || {
        Host::glance(Arc::clone(&scene.world) as _, plugins(&scene.fakes));
        scene.work();
        fake.looks()
    };
    assert_eq!(glance(), 2, "the start and the glance: nobody knows it yet");
    fake.sinks.held().remove(0).end(Ok(Batch::Complete));
    assert_eq!(glance(), 0, "it has nothing, and that is known");
}

/// Brings a repo, and knows an editor and a way to a worktree.
struct Desk;

impl Desk {
    fn pull(on: &str) -> Item {
        let on = vec![on.into(), "git:tide".into()];
        Item { on, ..Item::new(ItemId::new("pull:1"), "pull", "Show the moon") }
    }
}

impl Plugin for Desk {
    fn info(&self) -> Info {
        Info {
            id: "desk".to_string(),
            kinds: vec![Kind::new("pull", "Pull request", "P")],
            ..Info::default()
        }
    }
    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let tree = Item {
            path: Some("/c/moon".to_string()),
            same_as: vec!["branch:moon".into()],
            ..Item::new(ItemId::path("/c/moon"), "worktree", "moon")
        };
        sink.put(Batch::Put(vec![tree]));
        sink.end(Ok(Batch::Complete));
    }
    fn tabs(&self, _: &Item) -> Vec<Tab> {
        vec![Tab::new("pulls", "Pull requests", "")]
    }
    fn preview(&self, _: &Item, _: &str, sink: Sink<Doc>) {
        sink.end(Ok(Doc::of([Block::items("Open", [Self::pull("branch:moon")])])));
    }
    fn actions(&self, item: &Item) -> Vec<Action> {
        let edit = item
            .path
            .as_ref()
            .map(|_| Action::new("edit", "Open in the editor", "").rank(50).folder());
        let make = || Action::new("make", "New worktree", "").gives("makes a worktree first");
        edit.into_iter().chain((item.kind == "pull").then(make)).collect()
    }
    fn run(&self, item: Option<&Item>, _: &str, _: &Values, sink: Sink<Step>) {
        sink.finish(Ok(Outcome::say(item.map(|item| item.name.clone()).unwrap_or_default())));
    }
}

fn desk() -> (Arc<Memory>, Arc<Host>) {
    let world =
        Memory::new(|job| job()).with(Place::Config, FILE, "[[sources]]\nplugin = \"desk\"\n");
    let world = Arc::new(world);
    (Arc::clone(&world), Host::start(world, vec![Arc::new(Desk)]))
}

// spec: docs/specs/actions.md#2
#[test]
fn what_opens_a_folder_opens_what_can_get_one() {
    let (_, host) = desk();
    let first = |item: &Item| host.actions(item).remove(0);
    let here = first(&Desk::pull("branch:moon"));
    assert_eq!((here.label.as_str(), here.hint.as_str()), ("Open in the editor", "in moon"));
    let (heard, hear) = ear();
    host.run(Some(&Desk::pull("branch:moon")), &here, &Values::new(), hear);
    let said = |event: &Event<Step>| matches!(event, Event::Item(Step::Finished(end)) if end.say == "moon");
    assert!(heard.held().iter().any(said), "it runs for the worktree");

    let away = first(&Desk::pull("branch:gone"));
    assert_eq!(
        (away.label.as_str(), away.hint.as_str()),
        ("Open in the editor", "makes a worktree first")
    );
    assert_eq!(away.via.expect("one comes before it").id, "make");
    let nowhere = Item { on: Vec::new(), ..Desk::pull("") };
    assert_eq!(host.actions(&nowhere).len(), 1, "it hangs on nothing");

    // The worktree went meanwhile. The pull request does not take its place.
    for name in ["branch:gone", "path:/c/moon/gone"] {
        let gone = Action { on: Some(name.into()), ..here.clone() };
        let (heard, hear) = ear();
        host.run(Some(&Desk::pull("branch:moon")), &gone, &Values::new(), hear);
        assert!(matches!(&heard.held()[..], [Event::Done(Err(_))]), "the plugin heard nothing");
    }
}

// spec: docs/specs/previews.md#7
#[test]
fn items_of_a_preview_are_real_ones() {
    let (_, host) = desk();
    let tree = host.catalog().entries[0].item.clone();
    let tab = host.all_tabs(&tree).remove(0);
    host.preview(&tree, &tab, |_| {});
    let catalog = host.catalog();
    let pull = catalog.get(&ItemId::new("pull:1")).expect("the catalog knows it");
    assert!(pull.item.aside, "the list does not");
    assert_eq!(pull.item.above, ["moon"]);
    host.mark(&pull.item.id, |mark| mark.tags = Some(vec!["soon".to_string()])).expect("it saves");
    assert_eq!(host.catalog().get(&ItemId::new("pull:1")).expect("still").item.tags, ["soon"]);
    assert_eq!(host.kind("pull").name, "Pull request");
    assert_eq!(host.kind("tide").name, "Tide");
}

// spec: docs/specs/plugins.md#6
#[test]
fn a_plugin_that_is_off_does_nothing() {
    let (_, host) = desk();
    let tree = host.catalog().entries[0].item.clone();
    host.set("off", "off", &json!(["desk"])).expect("valid");
    assert!(host.catalog().entries.is_empty());
    assert!(host.actions(&tree).is_empty() && host.all_tabs(&tree).is_empty());
    assert!(host.plugins().any(|info| info.id == "desk"), "the settings still show it");
    host.set("off", "off", &json!([])).expect("valid");
    assert_eq!(names(&host), ["moon"]);
}

// spec: docs/specs/freshness.md#13
#[test]
fn a_look_that_finds_the_same_builds_no_new_list() {
    let scene = Scene::new(ONE, [fake("fake", &["reef", "tide"])]);
    scene.work();
    let version = || scene.host.catalog().version;
    let before = version();
    scene.host.refresh_plugin("fake");
    scene.work();
    assert_eq!(version(), before);
    scene.fakes[0].bring(&["reef", "whale"]);
    scene.host.refresh_plugin("fake");
    scene.work();
    assert!(version() > before);
    assert_eq!(names(&scene.host), ["reef", "whale"]);
}

// spec: docs/specs/freshness.md#13
#[test]
fn a_look_that_finds_the_same_still_ends_the_loading_and_the_problem() {
    let scene = Scene::new(ONE, [fake("fake", &["reef"])]);
    let source = || scene.host.catalog().sources[0].clone();
    // The list says that it loads, and then the look finds nothing new.
    scene.host.renew();
    scene.host.rebuild();
    assert!(source().loading);
    scene.work();
    assert!(!source().loading);
    // The items stay the same, but not what is wrong with them.
    scene.fakes[0].bring(&[]);
    scene.host.refresh_plugin("fake");
    scene.work();
    assert!(source().problem.is_some());
    scene.fakes[0].bring(&["reef", "half"]);
    scene.host.refresh_plugin("fake");
    scene.work();
    assert!(source().problem.is_none());
}

// spec: docs/specs/freshness.md#15
#[test]
fn a_rule_with_a_time_counts_from_now() {
    let rule = |when: &str| format!("{ONE}[[rules]]\nwhen = \"{when}\"\nhide = true\n");
    for (when, again) in [("!opened:<1d", true), ("is:archived", false)] {
        let scene = Scene::new(&rule(when), [fake("fake", &["reef"])]);
        scene.host.opened(&id("reef")).expect("it saves");
        scene.work();
        let list = || {
            scene.host.refresh_plugin("fake");
            scene.work();
            let list = scene.host.catalog();
            (list.version, list.entries[0].hidden.is_some())
        };
        let (before, hidden) = list();
        assert!(!hidden);
        assert_eq!(list(), (before, false), "it was built just now");
        scene.clock.fetch_add(2 * 86_400, SeqCst);
        let (after, hidden) = list();
        assert_eq!((after > before, hidden), (again, again), "{when}");
    }
}

/// What comes while a list is built is in the next one, and that one stays.
#[test]
fn an_older_list_never_replaces_a_newer_one() {
    let scene = Scene::new(ONE, [fake("fake", &["reef"])]);
    std::thread::scope(|threads| {
        for _ in 0..4 {
            threads.spawn(|| (0..200).for_each(|_| scene.host.rebuild()));
        }
        for bring in [&["tide"][..], &["whale", "tide"]].repeat(100) {
            scene.fakes[0].bring(bring);
            scene.host.refresh_plugin("fake");
            scene.work();
            assert_eq!(names(&scene.host).len(), bring.len());
        }
    });
    let state = scene.host.state.held().version;
    assert_eq!(scene.host.catalog().version, state);
}

/// It says something as soon as someone listens.
struct Buoy(Mutex<Option<Base>>);

impl Plugin for Buoy {
    fn info(&self) -> Info {
        let settings = json!({ "properties": { "on": {}, "text": {} }, "order": ["on", "text"] });
        Info { id: "buoy".to_string(), popup: true, settings: Some(settings), ..Info::default() }
    }
    fn follow(&self, base: Base) {
        *self.0.held() = Some(base);
    }
    fn sample(&self, settings: &serde_json::Value) -> Vec<crate::popup::Popup> {
        assert!(settings.get("size").is_none(), "that is of the host");
        let text = settings["text"].as_str().map(str::to_string);
        text.map(|text| crate::popup::Popup { text, ..Default::default() }).into_iter().collect()
    }
}

// spec: docs/specs/popup.md#1,14
#[test]
fn a_plugin_that_is_off_shows_no_popup() {
    use crate::popup::{Ask, Popup};
    let config = "[[sources]]\nplugin = \"buoy\"\n";
    let world = Memory::new(|job| job()).with(Place::Config, crate::config::FILE, config);
    let buoy = Arc::new(Buoy(Mutex::default()));
    let host = Host::start(Arc::new(world), vec![Arc::clone(&buoy) as Arc<dyn Plugin>]);
    host.follow();
    let base = buoy.0.held().clone().expect("the host told it");
    let (heard, hear) = ear();
    host.on_popup(move |plugin, ask, style| hear((plugin.to_string(), ask, style.size)));
    let show = Ask::Show(Popup { text: "tide".to_string(), ..Popup::default() });
    let said = |ask: &Ask| {
        base.popup(ask.clone());
        std::mem::take(&mut *heard.held())
    };
    assert_eq!(said(&show), [("buoy".to_string(), show.clone(), 100)]);
    host.write_config(&format!("{config}[plugins.buoy]\nsize = 150\n")).expect("valid");
    assert_eq!(said(&show)[0].2, 150);
    assert_eq!(said(&Ask::Ready).len(), 1);
    host.write_config(&format!("off = [\"buoy\"]\n{config}")).expect("valid");
    assert!(said(&show).is_empty() && said(&Ask::Ready).is_empty());
    assert_eq!(said(&Ask::Done).len(), 1, "it can always take back what it has");
    // The user can also try what is off.
    host.sample("buoy", &json!({ "text": "reef" }));
    host.sample("buoy", &json!({}));
    host.sample("buoy", &json!({ "text": "reef", "size": 5 }));
    let tried = std::mem::take(&mut *heard.held());
    let [(_, Ask::Sample(all), _)] = &tried[..] else { panic!("one sample") };
    assert_eq!((&*all[0].text, all.len() > 12), ("reef", true), "enough for every number of them");
    // When the user changes what shows, the sample has that as a whole.
    host.sample("buoy", &json!({ "text": "tide" }));
    let tried = std::mem::take(&mut *heard.held());
    assert!(matches!(&tried[..], [(_, Ask::Sample(all), _)] if all.len() == 1));
}

// spec: docs/specs/popup.md#12
#[test]
fn each_popup_has_the_same_settings() {
    let host = |own: &str| {
        let world = Memory::new(|job| job()).with(Place::Config, FILE, own);
        Host::start(Arc::new(world), vec![Arc::new(Buoy(Mutex::default()))])
    };
    let info = host("").plugins().find(|info| info.id == "buoy").expect("it is there");
    let order = info.settings.expect("settings")["order"].clone();
    assert_eq!((&order[0], &order[1], &order[2]), (&json!("on"), &json!("text"), &json!("place")));
    for (own, why) in [
        ("size = 5", Some("size is 5, and can be from 50 to 400")),
        ("sise = 50", Some("There is no setting \"sise\"")),
        ("place = \"moon\"", Some("moon")),
        ("size = 50\ntext = \"reef\"", None),
    ] {
        let heard = news(&host(&format!("[plugins.buoy]\n{own}\n")));
        let heard = heard.held();
        match (&heard[..], why) {
            ([Change::Trouble(problem)], Some(why)) => {
                let text = problem.to_string();
                assert!(text.contains("[plugins.buoy]") && text.contains(why), "{text}");
            }
            ([], None) => {}
            _ => panic!("{own}: {heard:?}"),
        }
    }
}
