use super::{items::PATIENCE, *};
use crate::{
    catalog::Mark,
    config::{Source, FILE},
    doc::{Block, Doc},
    item::{kind, Item, ItemId},
    plugin::{Action, Batch, Event, Scan, Step, Tab, Values},
    world::Job,
};
use marks::Kept;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicUsize, Ordering},
        MutexGuard,
    },
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.held()
}

/// Runs every job at once or when told, and keeps files in memory.
#[derive(Default)]
struct Desk {
    files: Mutex<HashMap<(Place, String), String>>,
    jobs: Mutex<Vec<Job>>,
    full: AtomicBool,
    /// Seconds since the start of the test.
    later: AtomicUsize,
}

impl Desk {
    fn work(&self) {
        loop {
            let jobs = std::mem::take(&mut *lock(&self.jobs));
            if jobs.is_empty() {
                return;
            }
            for job in jobs {
                job();
            }
        }
    }
}

impl World for Desk {
    fn now(&self) -> i64 {
        1_000 + self.later.load(Ordering::SeqCst) as i64
    }
    fn spawn(&self, _: bool, job: Job) {
        lock(&self.jobs).push(job);
    }
    fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
        Ok(lock(&self.files).get(&(place, name.to_string())).cloned())
    }
    fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
        if self.full.load(Ordering::SeqCst) {
            return Err(Problem::new("The disk is full"));
        }
        lock(&self.files).insert((place, name.to_string()), text.to_string());
        Ok(())
    }
}

/// Brings the names in `names`, or fails when there are none.
#[derive(Default)]
struct Fake {
    names: Mutex<Vec<&'static str>>,
    /// Full looks so far.
    looks: AtomicUsize,
    folder: Option<String>,
}

impl Plugin for Fake {
    fn info(&self) -> Info {
        Info { id: "fake".to_string(), folder: self.folder.clone(), paths: true, ..Info::default() }
    }
    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if !scan.trial && scan.search.is_none() && scan.changed.is_empty() {
            self.looks.fetch_add(1, Ordering::SeqCst);
        }
        let item = |name: &str| Item::new(ItemId::new(format!("fake:{name}")), "repo", name);
        if let Some(text) = &scan.search {
            sink.put(Batch::Put(vec![item(text)]));
            return sink.done(Ok(()));
        }
        let names = lock(&self.names).clone();
        if names.is_empty() {
            sink.put(Batch::Put(vec![item("half")]));
            return sink.done(Err(Problem::new("No network")));
        }
        sink.put(Batch::Put(names.into_iter().map(item).collect()));
        sink.put(Batch::Complete);
        sink.done(Ok(()));
    }
    fn tabs(&self, _: &Item) -> Vec<Tab> {
        vec![Tab {
            id: "about".to_string(),
            title: "About".to_string(),
            icon: None,
            rank: 0,
            ..Tab::default()
        }]
    }
    fn creators(&self, _: Option<&Item>) -> Vec<Action> {
        let mut action = Action::new("clone", "Clone", "x");
        action.fields =
            vec![crate::plugin::Field { id: "address".to_string(), ..Default::default() }];
        vec![action]
    }
    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        let count = lock(&self.names).len();
        if count == 0 {
            return sink.done(Ok(()));
        }
        let text = format!("{} {count}", item.name);
        sink.put(Doc::of([Block::Note { text }]));
        sink.done(Ok(()));
    }
}

fn host(desk: &Arc<Desk>, fake: &Arc<Fake>) -> Arc<Host> {
    lock(&desk.files)
        .entry((Place::Config, FILE.to_string()))
        .or_insert_with(|| "[[sources]]\nplugin = \"fake\"\n".to_string());
    let host = Host::start(Arc::clone(desk) as _, vec![Arc::clone(fake) as _]);
    desk.work();
    host
}

fn names(host: &Host) -> Vec<String> {
    let catalog = host.catalog();
    let entries = catalog.entries.iter();
    entries.map(|entry| entry.item.name.clone()).collect()
}

#[test]
fn a_failed_look_loses_nothing() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef", "tide"];
    let first = host(&desk, &fake);
    assert_eq!(names(&first), ["reef", "tide"]);

    // The next start has no network. It shows the last list and says why.
    lock(&fake.names).clear();
    let second = host(&desk, &fake);
    assert_eq!(names(&second), ["half", "reef", "tide"]);
    let status = &second.catalog().sources[0];
    assert!(!status.loading && status.problem.is_some());

    *lock(&fake.names) = vec!["tide"];
    second.refresh(&[]);
    desk.work();
    assert_eq!(names(&second), ["tide"], "a complete list removes the rest");
    *lock(&fake.names) = vec!["reef"];
    second.refresh(&["/one/path".to_string()]);
    desk.work();
    assert_eq!(names(&second), ["reef", "tide"], "a small look removes nothing");
    assert!(second.catalog().sources[0].problem.is_none());
}

#[test]
fn a_small_look_without_news_is_quiet() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let host = host(&desk, &fake);
    let version = host.catalog().version;
    let look = || {
        host.refresh(&["/one/path".to_string()]);
        desk.work();
        host.catalog().version
    };
    assert_eq!(look(), version);
    lock(&fake.names).push("tide");
    assert!(look() > version);
    assert_eq!(names(&host), ["reef", "tide"]);
    let again = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&fake) as _]);
    assert_eq!(names(&again), ["reef", "tide"], "it was saved");
}

#[test]
fn what_a_scan_could_not_see_stays() {
    let (desk, slow) = (Arc::new(Desk::default()), Arc::new(Slow::default()));
    let config = "[[sources]]\nplugin = \"slow\"\n".to_string();
    lock(&desk.files).insert((Place::Config, FILE.to_string()), config);
    let host = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&slow) as _]);
    let item = |id: &str, parent: Option<&str>| {
        let mut item = Item::new(ItemId::new(id), "folder", id);
        item.parent = parent.map(ItemId::new);
        item
    };
    let all = [
        item("a", None),
        item("a/b", Some("a")),
        item("a/b/c", Some("a/b")),
        item("d", None),
        item("e", Some("e")),
    ];
    let look = |batches: Vec<Batch>| {
        host.refresh(&[]);
        desk.work();
        let (_, sink) = lock(&slow.0).pop().expect("it looks");
        batches.into_iter().chain([Batch::Complete]).for_each(|batch| sink.put(batch));
        sink.done(Ok(()));
        desk.work();
        names(&host)
    };
    assert_eq!(look(vec![Batch::Put(all.to_vec())]).len(), 5);
    let seen = || Batch::Put(vec![all[0].clone()]);
    assert_eq!(look(vec![seen(), Batch::Unsure(vec![ItemId::new("a")])]), ["a", "a/b", "a/b/c"]);
    assert_eq!(look(vec![seen()]), ["a"]);
}

#[test]
fn the_last_list_shows_before_any_plugin_ran() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    host(&desk, &fake);
    let again = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&fake) as _]);
    assert_eq!(names(&again), ["reef"]);
    assert_eq!(again.catalog().sources[0].items, 1);
}

#[test]
fn marks_survive_and_need_a_disk() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let id = ItemId::new("fake:reef");
    let first = host(&desk, &fake);
    first.mark(&id, |mark| mark.tags = Some(vec!["sea".to_string()])).expect("it saves");
    first.opened(&id).expect("it saves");
    let second = host(&desk, &fake);
    let catalog = second.catalog();
    let item = &catalog.get(&id).expect("it is there").item;
    assert_eq!((item.tags.as_slice(), item.opened), (&["sea".to_string()][..], Some(1_000)));

    desk.full.store(true, Ordering::SeqCst);
    assert!(second.mark(&id, |mark| mark.tags = None).is_err());
    assert!(second.marked(&id).tags.is_some(), "nothing changed");
}

#[test]
fn a_live_search_joins_and_leaves() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let host = host(&desk, &fake);
    host.search("whale");
    host.search("shark");
    assert!(host.searching());
    desk.work();
    assert!(!host.searching());
    assert_eq!(names(&host), ["reef", "shark"], "only the last search counts");
    host.search("");
    desk.work();
    assert_eq!(names(&host), ["reef"]);

    // Those of the last search stay until the new one has its answer.
    host.search("whale");
    desk.work();
    host.search("shark");
    host.rebuild();
    assert_eq!(names(&host), ["reef", "whale"]);
    assert_eq!(host.live(), HashSet::from([ItemId::new("fake:whale")]));
    desk.work();
    assert_eq!(names(&host), ["reef", "shark"]);
    host.search("");
    desk.work();

    // What the user opened stays, also after a restart.
    host.search("whale");
    desk.work();
    host.opened(&ItemId::new("fake:whale")).expect("it saves");
    host.search("");
    desk.work();
    assert_eq!(names(&host), ["reef", "whale"]);
    let again = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&fake) as _]);
    assert_eq!(names(&again), ["reef", "whale"]);
}

#[test]
fn an_opened_branch_does_not_outlive_its_use() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef", "tide"];
    let id = ItemId::new("branch:whale");
    let mut whale = Item::new(id.clone(), kind::BRANCH, "whale");
    whale.parent = Some(ItemId::new("fake:reef"));
    let kept = Kept::from([(id.clone(), ("fake".to_string(), whale))]);
    let kept = serde_json::to_string(&kept).expect("our own types are JSON");
    lock(&desk.files).insert((Place::User, KEPT.to_string()), kept);
    let host = host(&desk, &fake);
    host.opened(&id).expect("it saves");
    desk.work();
    assert_eq!(names(&host), ["reef", "tide"], "it has a checkout now");

    let tag = |mark: &mut Mark| mark.tags = Some(vec!["sea".to_string()]);
    host.mark(&id, tag).expect("it saves");
    desk.work();
    assert_eq!(names(&host), ["reef", "tide", "whale"]);

    *lock(&fake.names) = vec!["tide"];
    host.refresh(&[]);
    desk.work();
    assert_eq!(names(&host), ["tide"], "its repo is gone");
}

#[test]
fn the_closest_level_says_which_previews_show() {
    use crate::{config::Arrangement, host::layout::Level};
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef", "tide"];
    let host = host(&desk, &fake);
    let item = |name: &str| Item::new(ItemId::new(format!("fake:{name}")), "repo", name);
    let (reef, tide) = (item("reef"), item("tide"));
    let off = |key: &str| Arrangement { off: vec![key.to_string()], ..Arrangement::default() };
    let level = |item: &Item| host.layout(item).0;
    assert_eq!(level(&reef), Level::All);
    host.set_layout(&reef, &Level::Item, Some(off("fake/about"))).expect("it saves");
    desk.work();
    assert!(host.tabs(&reef).is_empty() && host.tabs(&tide).len() == 1);
    let [_, (like, name), _] = host.levels(&reef);
    assert_eq!(name, "Repos elsewhere");
    // A wider level takes over: the item says nothing any more.
    host.use_level(&reef, &like, Some(off("fake/about"))).expect("it saves");
    desk.work();
    assert_eq!((level(&reef), level(&tide)), (like.clone(), like.clone()));
    assert!(host.tabs(&tide).is_empty());
    let config = lock(&desk.files)[&(Place::Config, FILE.to_string())].clone();
    assert!(config.contains("[[preview.layouts]]"), "{config}");
    let mut folder = tide.clone();
    folder.kind = "folder".to_string();
    assert_eq!(level(&folder), Level::All);
    host.use_level(&reef, &Level::All, None).expect("it saves");
    desk.work();
    assert_eq!(level(&tide), Level::All);
    assert_eq!(host.tabs(&tide).len(), 1);
}

#[test]
fn the_user_turns_a_preview_off() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let host = host(&desk, &fake);
    let item = host.catalog().entries[0].item.clone();
    assert_eq!(host.tabs(&item).len(), 1);
    let off = serde_json::json!(["fake/about"]);
    host.set_config("preview.off", &off).expect("valid");
    assert!(host.tabs(&item).is_empty());
    assert_eq!(host.all_tabs(&item).len(), 1);
}

#[test]
fn a_preview_shows_what_it_knew_first() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let host = host(&desk, &fake);
    let item = host.catalog().entries[0].item.clone();
    let tab = host.tabs(&item).remove(0);
    let look = || {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let put = Arc::clone(&seen);
        host.preview(&item, &tab, move |answer| {
            if let Preview::Doc { doc, fresh } = answer {
                let Block::Note { text } = &doc.blocks[0] else {
                    panic!("a note");
                };
                lock(&put).push((text.clone(), fresh));
            }
        });
        desk.work();
        let seen = lock(&seen).clone();
        seen
    };
    assert_eq!(look(), [("reef 1".to_string(), true)]);
    lock(&fake.names).push("tide");
    assert_eq!(look(), [("reef 1".to_string(), false), ("reef 2".to_string(), true)]);
}

#[test]
fn a_preview_that_is_gone_does_not_come_back() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let host = host(&desk, &fake);
    let item = host.catalog().entries[0].item.clone();
    let tab = host.tabs(&item).remove(0);
    let look = || {
        let count = Arc::new(Mutex::new(0));
        let seen = Arc::clone(&count);
        host.preview(&item, &tab, move |answer| {
            *lock(&seen) += usize::from(matches!(answer, Preview::Doc { .. }));
        });
        desk.work();
        let count = *lock(&count);
        count
    };
    assert_eq!(look(), 1);
    lock(&fake.names).clear();
    assert_eq!(look(), 1, "the last known state");
    assert_eq!(look(), 0);
}

#[test]
fn what_came_before_a_failure_is_kept_and_a_small_look_hides_no_problem() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    let first = host(&desk, &fake);
    assert!(first.catalog().sources[0].problem.is_some());
    let again = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&fake) as _]);
    assert_eq!(names(&again), ["half"], "it shows before any plugin ran");
    assert!(again.catalog().sources[0].loading);
    desk.work();
    *lock(&fake.names) = vec!["reef"];
    again.refresh(&["/one/path".to_string()]);
    desk.work();
    assert_eq!(names(&again), ["half", "reef"]);
    assert!(again.catalog().sources[0].problem.is_some());
}

#[test]
fn a_short_action_gets_its_fields() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    let host = host(&desk, &fake);
    let mut short =
        Action { id: "clone".to_string(), plugin: "fake".to_string(), ..Action::default() };
    short.values = [("address", "x/y"), ("more", "1")]
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .into();
    let whole = host.complete(None, &short).expect("the plugin offers it");
    assert_eq!((whole.label.as_str(), whole.fields.len()), ("Clone", 1));
    assert_eq!(whole.fields[0].value, "x/y");
    assert_eq!(whole.values.len(), 1, "a field is no fixed value");
    short.id = "other".to_string();
    assert!(host.complete(None, &short).is_none());
}

#[test]
fn only_a_new_source_is_looked_at() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let host = host(&desk, &fake);
    let looks = |change: &str| {
        let text = format!("{change}\n[[sources]]\nplugin = \"fake\"\n");
        host.write_config(&text).expect("valid");
        desk.work();
        fake.looks.swap(0, Ordering::SeqCst)
    };
    looks("");
    assert_eq!(looks("[look]\nsize = 20\n"), 0, "a theme brings no items");
    assert_eq!(looks("[plugins.fake]\ndeep = true\n"), 1);
    assert_eq!(looks("[[sources]]\nplugin = \"fake\"\nname = \"two\"\n"), 2);
    host.reload_config().expect("valid");
    desk.work();
    assert_eq!(fake.looks.load(Ordering::SeqCst), 0, "nothing is new");
}

#[test]
fn a_source_on_trial_changes_nothing() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef", "tide"];
    let host = host(&desk, &fake);
    host.write_config("sources = []\n").expect("valid");
    desk.work();
    let found = Arc::new(Mutex::new((0, false)));
    let seen = Arc::clone(&found);
    let source = Source {
        plugin: "fake".to_string(),
        name: None,
        off: false,
        options: serde_json::Map::new(),
    };
    host.try_source(&source, move |event| match event {
        Event::Item(items) => lock(&seen).0 += items.len(),
        Event::Done(result) => lock(&seen).1 = result.is_ok(),
    });
    desk.work();
    assert_eq!(*lock(&found), (2, true));
    assert!(names(&host).is_empty());
}

#[test]
fn a_plugin_from_a_folder_can_change() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let at = Some("/plugins/fake".to_string());
    let first = Arc::new(Fake { folder: at.clone(), ..Fake::default() });
    *lock(&first.names) = vec!["reef"];
    let host = host(&desk, &first);
    assert_eq!(names(&host), ["reef"]);
    let news = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&news);
    host.on_change(move |change| lock(&heard).push(change.clone()));
    let next = Arc::new(Fake { folder: at, ..Fake::default() });
    *lock(&next.names) = vec!["tide"];
    host.use_folder_plugins(vec![next]);
    desk.work();
    assert_eq!(names(&host), ["tide"]);
    assert!(lock(&news).contains(&Change::Plugins));
    assert_eq!(host.plugins().filter(|info| info.id == "fake").count(), 1);
    host.use_folder_plugins(Vec::new());
    desk.work();
    assert!(host.catalog().sources[0].problem.is_some());
    assert_eq!(names(&host), ["tide"], "what it brought stays");
}

#[test]
fn a_cleared_cache_fills_again() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let host = host(&desk, &fake);
    lock(&desk.files).retain(|(place, _), _| *place != Place::Cache);
    host.clear_cache().expect("it clears");
    desk.work();
    let saved =
        |(place, name): &(Place, String)| *place == Place::Cache && name.starts_with("items/");
    assert!(lock(&desk.files).keys().any(saved));
}

#[test]
fn a_bad_config_changes_nothing() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let host = host(&desk, &fake);
    assert!(host.write_config("[look]\nthem = 1\n").is_err());
    assert_eq!(names(&host), ["reef"]);
    host.write_config("sources = []\n").expect("valid");
    desk.work();
    assert!(names(&host).is_empty());
}

#[test]
fn action_overrides_hide_and_reorder_plugin_actions() {
    struct Two;
    impl Plugin for Two {
        fn info(&self) -> Info {
            Info { id: "two".to_string(), ..Info::default() }
        }
        fn actions(&self, _: &Item) -> Vec<Action> {
            vec![
                Action { rank: 20, ..Action::new("first", "First", "") },
                Action { rank: 10, ..Action::new("second", "Second", "") },
            ]
        }
    }
    let desk = Arc::new(Desk::default());
    let config = r#"
[action_overrides."two:first"]
hide = true

[action_overrides."two:second"]
rank = 50
"#;
    lock(&desk.files).insert((Place::Config, FILE.to_string()), config.to_string());
    let host = Host::start(Arc::clone(&desk) as _, vec![Arc::new(Two)]);
    desk.work();
    let item = Item::new(ItemId::new("x:1"), "repo", "x");
    let visible = host.actions(&item);
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].id, "second");
    assert_eq!(visible[0].rank, 50);
    let all = host.all_actions(&item);
    assert_eq!(all.len(), 2);
    assert!(!all[0].1 && all[0].0.id == "second");
    assert!(all[1].1 && all[1].0.id == "first");
}

#[test]
fn actions_follow_what_a_plugin_looks_up_in_a_job() {
    /// Knows its action after a look.
    #[derive(Default)]
    struct Slow(Arc<AtomicBool>);
    impl Plugin for Slow {
        fn info(&self) -> Info {
            Info { id: "slow".to_string(), ..Info::default() }
        }
        fn actions(&self, _: &Item) -> Vec<Action> {
            let known = self.0.load(Ordering::SeqCst);
            let action = known.then(|| Action::new("go", "Go", ""));
            action.into_iter().collect()
        }
        fn look(&self, _: &Item) -> Option<crate::plugin::Look> {
            let known = Arc::clone(&self.0);
            Some(Box::new(move || !known.swap(true, Ordering::SeqCst)))
        }
    }
    let desk = Arc::new(Desk::default());
    let host = Host::start(Arc::clone(&desk) as _, vec![Arc::new(Slow::default())]);
    desk.work();
    let news = Arc::new(Mutex::new(0));
    let count = Arc::clone(&news);
    host.on_change(move |change| *lock(&count) += usize::from(*change == Change::Actions));
    let item = Item::new(ItemId::new("x:1"), "repo", "x");
    host.learn(&item);
    assert!(host.actions(&item).is_empty(), "it only runs in a job");
    desk.work();
    assert_eq!((host.actions(&item).len(), *lock(&news)), (1, 1));
    let done = Arc::new(AtomicBool::new(false));
    let end = Arc::clone(&done);
    host.learn_then(&item, move || end.store(true, Ordering::SeqCst));
    assert!(!done.load(Ordering::SeqCst), "one still looks");
    desk.work();
    assert!(done.load(Ordering::SeqCst));
    assert_eq!(*lock(&news), 1, "nothing is new");
}

#[test]
fn two_programs_keep_the_marks_of_each_other() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef", "tide"];
    let (app, shell) = (host(&desk, &fake), host(&desk, &fake));
    let (reef, tide) = (ItemId::new("fake:reef"), ItemId::new("fake:tide"));
    let tags = Some(vec!["focus".to_string()]);
    shell.mark(&reef, |mark| mark.tags.clone_from(&tags)).expect("it saves");
    app.opened(&tide).expect("it saves");
    assert_eq!(app.marked(&reef).tags, tags);
    assert_eq!(app.marked(&tide).opened, Some(1_000));
    shell.reload_user().expect("it reads");
    assert_eq!(shell.marked(&tide).opened, Some(1_000));
}

#[test]
fn marks_that_nobody_can_read_stay_and_someone_hears_of_it() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let old = "{\"fake:tide\": {\"note\": \"precious\"},}";
    let file = (Place::User, MARKS.to_string());
    lock(&desk.files).insert(file.clone(), old.to_string());
    let host = host(&desk, &fake);
    // It happened before anyone could listen.
    let heard = Arc::new(Mutex::new(Vec::new()));
    let put = Arc::clone(&heard);
    host.on_change(move |change| lock(&put).push(change.clone()));
    assert!(matches!(&lock(&heard)[..], [Change::Trouble(_)]));
    let problem = host.opened(&ItemId::new("fake:reef")).expect_err("no");
    assert!(problem.to_string().contains(MARKS), "{problem}");
    assert_eq!(lock(&desk.files)[&file], old);
}

/// Waits with every answer until the test gives it.
#[derive(Default)]
struct Slow(Mutex<Vec<(String, Sink<Batch>)>>);

impl Plugin for Slow {
    fn info(&self) -> Info {
        Info { id: "slow".to_string(), ..Info::default() }
    }
    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        let path = scan.options["path"].as_str().unwrap_or_default();
        lock(&self.0).push((path.to_string(), sink));
    }
}

impl Slow {
    fn answer(&self, desk: &Desk) {
        for (path, sink) in std::mem::take(&mut *lock(&self.0)) {
            let id = ItemId::new(format!("slow:{path}"));
            sink.put(Batch::Put(vec![Item::new(id, "repo", path)]));
            sink.put(Batch::Complete);
            sink.done(Ok(()));
        }
        desk.work();
    }
}

#[test]
fn sources_do_not_mix_when_the_config_changes_during_a_scan() {
    let (desk, slow) = (Arc::new(Desk::default()), Arc::new(Slow::default()));
    let config = |paths: &[&str]| {
        let source = |path| format!("[[sources]]\nplugin = \"slow\"\npath = \"{path}\"\n");
        paths.iter().map(source).collect::<String>()
    };
    let file = (Place::Config, FILE.to_string());
    lock(&desk.files).insert(file, config(&["a", "b", "c"]));
    let host = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&slow) as _]);
    desk.work();
    slow.answer(&desk);
    assert_eq!(names(&host), ["a", "b", "c"]);
    host.refresh(&[]);
    desk.work();
    host.write_config(&config(&["c", "b"])).expect("valid");
    desk.work();
    slow.answer(&desk);
    assert_eq!(names(&host), ["c", "b"]);
    assert!(host.catalog().sources.iter().all(|one| !one.loading));
    let again = Host::start(Arc::clone(&desk) as _, Vec::new());
    assert_eq!(names(&again), ["c", "b"], "the cache does not mix them");
}

#[test]
fn a_note_stays_when_the_clone_comes_and_goes() {
    let (desk, slow) = (Arc::new(Desk::default()), Arc::new(Slow::default()));
    let config = "[[sources]]\nplugin = \"slow\"\n";
    lock(&desk.files).insert((Place::Config, FILE.to_string()), config.to_string());
    let host = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&slow) as _]);
    desk.work();
    let item = |id: &str, tier| {
        let mut item = Item::new(ItemId::new(id), "repo", "tide");
        item.tier = tier;
        item.same_as = vec!["git:x/tide".to_string()];
        item
    };
    let page = item("github:x/tide", crate::item::Tier::Mine);
    let clone = item("path:/c/tide", crate::item::Tier::Here);
    let (_, sink) = lock(&slow.0).remove(0);
    let put = |batch| {
        sink.put(batch);
        desk.work();
    };
    put(Batch::Put(vec![page.clone()]));
    let note = Some("precious".to_string());
    host.mark(&page.id, |mark| mark.note.clone_from(&note)).expect("it saves");
    put(Batch::Put(vec![clone.clone()]));
    host.opened(&clone.id).expect("it saves");
    desk.work();
    let shown = |id: &ItemId| host.catalog().get(id).expect("it is there").note.clone();
    assert_eq!(shown(&clone.id), note);
    assert_eq!(host.marked(&clone.id).note, note);
    put(Batch::Gone(vec![clone.id.clone()]));
    assert_eq!(shown(&page.id), note);
    assert_eq!(host.marked(&page.id).opened, Some(1_000));
}

#[test]
fn a_recipe_without_a_value_runs_nothing() {
    let desk = Arc::new(Desk::default());
    let config = "sources = []\n[[create]]\nid = \"r\"\nlabel = \"R\"\n\
                  run = [\"tool\", \"--in\", \"{path}\"]\n";
    lock(&desk.files).insert((Place::Config, FILE.to_string()), config.to_string());
    let host = Host::start(Arc::clone(&desk) as _, Vec::new());
    desk.work();
    let recipes = host.creators(None);
    let recipe = recipes.iter().find(|one| one.id == "r").expect("ours");
    let heard = Arc::new(Mutex::new(Vec::new()));
    let put = Arc::clone(&heard);
    host.run(None, recipe, &Values::new(), move |event| {
        lock(&put).push(match event {
            Event::Item(step) => format!("{step:?}"),
            Event::Done(result) => result.expect_err("no value").to_string(),
        });
    });
    desk.work();
    assert!(matches!(&lock(&heard)[..], [only] if only.contains("{path}")));
}

#[test]
fn an_action_can_ask_where_an_item_comes_from() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    *lock(&fake.names) = vec!["reef"];
    let action = |id: &str, when: &str| {
        format!("[[actions]]\nid = \"{id}\"\nlabel = \"x\"\nwhen = \"{when}\"\nrun = [\"x\"]\n")
    };
    let config = format!(
        "[[sources]]\nplugin = \"fake\"\n{}{}{}",
        action("here", "in:fake"),
        action("not-here", "in:other"),
        action("old", "opened:<7d"),
    );
    lock(&desk.files).insert((Place::Config, FILE.to_string()), config);
    let host = host(&desk, &fake);
    let ids = || {
        let item = host.catalog().entries[0].item.clone();
        let actions = host.actions(&item).into_iter();
        actions.map(|action| action.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(), ["here"]);
    host.opened(&ItemId::new("fake:reef")).expect("it saves");
    desk.work();
    assert_eq!(ids(), ["here", "old"]);
}

/// Counts its looks, and says whether it lives from files.
struct Counting {
    id: &'static str,
    paths: bool,
    looks: Mutex<Vec<Vec<String>>>,
}

impl Plugin for Counting {
    fn info(&self) -> Info {
        Info { id: self.id.to_string(), paths: self.paths, ..Info::default() }
    }
    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        lock(&self.looks).push(scan.changed.clone());
        sink.done(Ok(()));
    }
    fn run(&self, _: Option<&Item>, _: &str, _: &Values, sink: Sink<Step>) {
        sink.put(Step::Finished(crate::plugin::Outcome {
            changed: vec!["fleet:one".to_string()],
            ..Default::default()
        }));
        sink.done(Ok(()));
    }
}

#[test]
fn only_those_who_live_from_files_hear_of_the_disk() {
    let plugin = |id, paths| Arc::new(Counting { id, paths, looks: Mutex::default() });
    let (files, fleet, other) =
        (plugin("files", true), plugin("fleet", false), plugin("other", false));
    let desk = Arc::new(Desk::default());
    let config = ["files", "fleet", "other"].map(|id| format!("[[sources]]\nplugin = \"{id}\"\n"));
    lock(&desk.files).insert((Place::Config, FILE.to_string()), config.concat());
    let all = [&files, &fleet, &other];
    let host = Host::start(Arc::clone(&desk) as _, all.map(|one| Arc::clone(one) as _).to_vec());
    desk.work();
    let looks = || {
        desk.work();
        all.map(|one| std::mem::take(&mut *lock(&one.looks)).len())
    };
    assert_eq!(looks(), [1, 1, 1]);
    host.refresh(&["/code/reef".to_string()]);
    assert_eq!(looks(), [1, 0, 0]);
    // Its own action changed one of its items.
    let action = Action { plugin: "fleet".to_string(), ..Action::default() };
    host.run(None, &action, &Values::new(), |_| {});
    assert_eq!(looks(), [1, 1, 0]);

    host.due();
    assert_eq!(looks(), [0, 0, 0], "the last look is fresh");
    desk.later.store(PATIENCE as usize + 1, Ordering::SeqCst);
    host.due();
    assert_eq!(looks(), [0, 1, 1], "the watcher follows the files");
    host.due();
    assert_eq!(looks(), [0, 0, 0]);
}

#[test]
fn an_old_config_has_a_way_out() {
    let (desk, fake) = (Arc::new(Desk::default()), Arc::new(Fake::default()));
    let old = "[paths]\nindex_folders = [\"/code\"]\n[actions]\ninclude_defaults = true\n";
    let file = |name: &str| (Place::Config, name.to_string());
    lock(&desk.files).insert(file(FILE), old.to_string());
    lock(&desk.files).insert(file("config.old.toml"), "older".to_string());
    let host = Host::start(Arc::clone(&desk) as _, vec![Arc::clone(&fake) as _]);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let put = Arc::clone(&heard);
    host.on_change(move |change| lock(&put).push(change.clone()));
    let Some(Change::Trouble(problem)) = lock(&heard).first().cloned() else {
        panic!("it says so");
    };
    assert_eq!(problem.fixes[0].id, "fresh-config");
    let name = host.fresh_config().expect("it works");
    assert_eq!(name.as_deref(), Some("config.old-2.toml"));
    assert_eq!(lock(&desk.files)[&file("config.old-2.toml")], old);
    host.set_config("look.size", &serde_json::json!(20)).expect("settings work again");
}

#[test]
fn a_failed_look_is_due_again_soon() {
    // Nobody watches this source, and its plugin is not there.
    let desk = Arc::new(Desk::default());
    let config = "[[sources]]\nplugin = \"gone\"\n".to_string();
    lock(&desk.files).insert((Place::Config, FILE.to_string()), config);
    let host = Host::start(Arc::clone(&desk) as _, Vec::new());
    desk.work();
    let looks = |after: usize| {
        desk.later.store(after, Ordering::SeqCst);
        let before = host.catalog().version;
        host.due();
        desk.work();
        host.catalog().version > before
    };
    assert!(!looks(10), "not at once");
    assert!(looks(40));
    assert!(!looks(50));
}

#[test]
fn a_stopped_run_that_finished_says_so() {
    let fleet = Arc::new(Counting { id: "fleet", paths: false, looks: Mutex::default() });
    let desk = Arc::new(Desk::default());
    let host = Host::start(Arc::clone(&desk) as _, vec![fleet]);
    let action = Action { plugin: "fleet".to_string(), ..Action::default() };
    let heard = Arc::new(Mutex::new(Vec::new()));
    let put = Arc::clone(&heard);
    let cancel = host.run(None, &action, &Values::new(), move |event| {
        lock(&put).push(matches!(event, Event::Item(Step::Finished(_))));
    });
    cancel.cancel();
    desk.work();
    assert_eq!(lock(&heard)[..], [true, false]);
}

#[test]
fn a_glance_does_not_wait_again_for_a_source_with_nothing() {
    struct Empty(AtomicUsize);
    impl Plugin for Empty {
        fn info(&self) -> Info {
            Info { id: "empty".to_string(), slow: true, ..Info::default() }
        }
        fn scan(&self, _: &Scan, sink: Sink<Batch>) {
            self.0.fetch_add(1, Ordering::SeqCst);
            sink.put(Batch::Complete);
            sink.done(Ok(()));
        }
    }
    let (desk, empty) = (Arc::new(Desk::default()), Arc::new(Empty(0.into())));
    let config = "[[sources]]\nplugin = \"empty\"\n".to_string();
    lock(&desk.files).insert((Place::Config, FILE.to_string()), config);
    for _ in 0..3 {
        Host::glance(Arc::clone(&desk) as _, vec![Arc::clone(&empty) as _]);
        desk.work();
    }
    assert_eq!(empty.0.load(Ordering::SeqCst), 1);
}
