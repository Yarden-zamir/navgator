use super::*;
use navgator_core::{
    flow::{Flow, Job},
    plugin::{Cancel, Event},
};
use navgator_product::PRODUCT;

struct Desk {
    _folder: tempfile::TempDir,
    world: Arc<Mac>,
    clipboard: Clipboard,
}

fn desk() -> Desk {
    let folder = tempfile::tempdir().expect("a folder");
    let at = |name: &str| folder.path().join(name);
    let world = Arc::new(Mac::at(
        &PRODUCT,
        crate::first::text,
        at("home"),
        at("config"),
        at("user"),
        at("cache"),
    ));
    let clipboard = Clipboard::open(&world);
    Desk { _folder: folder, world, clipboard }
}

impl Desk {
    fn copy(&self, text: &str, at: i64) {
        let body = Body::Text(text.to_string());
        let put = |store: &mut Store| {
            store.put(body, None, self.world.now() - 1000 + at);
            Ok(())
        };
        self.clipboard.shelf.change(put).expect("saved");
    }

    fn items(&self) -> Vec<Item> {
        let items = Arc::new(Mutex::new(Vec::new()));
        let put = Arc::clone(&items);
        let sink = Sink::new(Cancel::default(), move |event| {
            if let Event::Item(Batch::Put(items)) = event {
                put.held().extend(items);
            }
        });
        self.clipboard.scan(&Scan::default(), sink);
        let items = items.held().clone();
        items
    }

    fn act(&self, item: &Item, action: &str) -> Outcome {
        self.clipboard.act(item, action).expect("it works")
    }
}

#[test]
fn the_newest_copy_is_found_by_what_it_holds() {
    let desk = desk();
    desk.copy("high tide\nat noon", 1);
    desk.copy("https://github.com/ferry/tide?utm_source=mail", 2);
    let items = desk.items();
    let [shelf, link, text] = &items[..] else {
        panic!("a shelf and two clips: {items:?}");
    };
    assert_eq!(shelf.kind, kind::SHELF);
    assert_eq!(text.name, "high tide");
    assert!(text.facts["holds"].contains("noon"));
    assert_eq!(link.facts["what"], "link");
    assert!(!link.site.as_ref().expect("a website").trusted, "it asks first");
    let labels = desk.clipboard.actions(link).into_iter().map(|one| one.id);
    let labels = labels.collect::<Vec<_>>();
    assert_eq!(labels[0], "paste");
    assert!(labels.contains(&"clone".to_string()));
    assert_eq!(
        desk.act(link, "as:clean").then,
        Some(Effect::Hand {
            what: Hand::Text("https://github.com/ferry/tide".to_string()),
            paste: true
        })
    );
    let Some(Effect::Action(clone)) = desk.act(link, "clone").then else {
        panic!("it goes on with git");
    };
    assert_eq!(clone.values[git::ADDRESS], "https://github.com/ferry/tide");
}

// spec: docs/specs/clipboard.md#3
#[test]
fn what_is_forgotten_is_gone_from_the_disk() {
    let desk = desk();
    desk.copy("moon", 1);
    desk.copy("tide", 2);
    let items = desk.items();
    desk.act(&items[1], "forget");
    let file = desk.world.folder(Place::User).join("clipboard/clips.json");
    let text = std::fs::read_to_string(&file).expect("the file");
    assert!(!text.contains("tide") && text.contains("moon"), "{text}");
    desk.act(&items[2], "keep");
    desk.act(&items[0], "forget-all");
    assert_eq!(desk.items().len(), 2, "the shelf and what the user keeps");
    assert!(desk.clipboard.act(&items[1], "paste").is_err());
}

// spec: docs/specs/clipboard.md#2
#[test]
fn only_the_user_can_read_it() {
    use std::os::unix::fs::PermissionsExt;
    let desk = desk();
    desk.copy("moon", 1);
    let name = store::save_picture(&desk.clipboard.shelf.folder, b"tide").expect("saved");
    let mode = |name: &str| {
        let about = std::fs::metadata(desk.clipboard.shelf.folder.join(name));
        about.expect("it is there").permissions().mode() & 0o077
    };
    // Nobody else gets into the folder, so the modes inside matter less.
    assert_eq!(mode(""), 0);
    assert_eq!(mode(&name), 0);
}

// spec: docs/specs/clipboard.md#6
#[test]
fn a_text_stays_a_text() {
    let Block::Markdown { text, .. } = fence("text", "a\n````\nb") else {
        panic!("Markdown");
    };
    assert!(text.starts_with("`````text\n"), "{text}");
}

// spec: docs/specs/clipboard.md#8
#[test]
fn a_pause_says_so_and_ends() {
    let desk = desk();
    desk.copy("high tide", 1);
    let shelf = |desk: &Desk| desk.items()[0].clone();
    let before = shelf(&desk);
    assert_eq!(desk.act(&before, "pause").say, "Nothing new is kept");
    let paused = shelf(&desk);
    assert!(paused.is("paused") && paused.about.unwrap().starts_with("Paused"));
    assert_eq!(desk.items().len(), 2, "what is there stays");
    desk.act(&before, "resume");
    assert_eq!(shelf(&desk), before);
}

// spec: docs/specs/clipboard.md#10,11
#[test]
fn a_copied_picture_is_found_by_its_text_only_if_the_user_wants() {
    let desk = desk();
    let own = &desk.clipboard.shelf.folder;
    let name = store::save_picture(own, b"a picture").expect("saved");
    let text = own.join(&name).with_extension("txt");
    let put = |name: &str| {
        let body = Body::Picture { name: name.to_string(), width: 9, height: 9 };
        let put = |store: &mut Store| {
            store.put(body, None, desk.world.now());
            Ok(())
        };
        desk.clipboard.shelf.change(put).expect("saved");
    };
    put(&name);
    let write = || std::fs::write(&text, "a lantern").expect("written");
    write();
    desk.clipboard.configure(&Value::Null).expect("valid");
    assert!(!text.exists(), "off is the start, and nothing is kept");
    assert!(desk.items()[1].inside.is_none());
    let actions = desk.clipboard.actions(&desk.items()[1]);
    assert!(actions.iter().any(|one| one.id == picture_text::COPY), "it reads when asked");
    write();
    desk.clipboard.configure(&json!({ "text": true })).expect("valid");
    let clip = desk.items().remove(1);
    assert_eq!(clip.inside.as_ref().expect("its words").text(), "a lantern");
    desk.act(&clip, "forget");
    assert!(!text.exists() && !own.join(&name).exists(), "both are gone");
}

// spec: docs/specs/clipboard.md#13
#[test]
fn an_old_clip_goes_without_a_new_copy() {
    let desk = desk();
    // The clock did not jump.
    let seen = json!({ "clips": [], "seen": desk.world.now() }).to_string();
    desk.world.write(Place::User, "clipboard/clips.json", &seen).expect("written");
    desk.copy("a lantern", -100 * 86_400);
    desk.copy("#ff8800", 1);
    let swatch = desk.clipboard.shelf.folder.join("swatches/ff8800ff.png");
    // Kept longer than the start allows.
    let shelf = &desk.clipboard.shelf;
    let usual = std::mem::replace(&mut shelf.limits.held().days, 0);
    let old = Body::Text("an old anchor".to_string());
    let bring = |store: &mut Store| {
        store.take_in([Clip { id: "old".to_string(), at: 5, from: None, kept: false, body: old }]);
        Ok(())
    };
    shelf.change(bring).expect("saved");
    shelf.limits.held().days = usual;
    let file = desk.clipboard.shelf.folder.join("clips.json");
    let read = || std::fs::read_to_string(&file).expect("the file");
    assert!(read().contains("anchor") && !read().contains("lantern"));
    let items = desk.items();
    assert_eq!(items.len(), 2, "the shelf and the color: {items:?}");
    assert!(!read().contains("anchor"));
    assert!(swatch.exists());
    desk.act(&items[1], "forget");
    assert!(!swatch.exists(), "its name says the color");
}

/// Every file below a folder whose name or content has one of these.
fn traces(folder: &Path, words: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let content = std::fs::read(&path).unwrap_or_default();
        let text = String::from_utf8_lossy(&content);
        if words.iter().any(|word| name.contains(word) || text.contains(word)) {
            found.push(path.to_string_lossy().into_owned());
        }
        if path.is_dir() {
            found.extend(traces(&path, words));
        }
    }
    found
}

// spec: docs/specs/clipboard.md#12,13
#[test]
fn a_secret_that_was_copied_is_nowhere_but_in_the_store() {
    use navgator_core::{host::Host, plugin::Plugin};
    use navgator_mac::icons::{Icons, Want};

    const WORDS: &[&str] = &["hunter2lantern", "12ab34", "p1c7ure"];
    let desk = desk();
    let picture = desk.clipboard.shelf.folder.join("p1c7ure.png");
    std::fs::create_dir_all(&desk.clipboard.shelf.folder).expect("a folder");
    desk.copy("password hunter2lantern", 1);
    desk.copy("https://tides.example.com/?key=hunter2lantern", 2);
    desk.copy("#12ab34", 3);
    // A copy sweeps out the pictures that no clip has.
    crate::picture_text::tests::draw(&picture, "Lantern");
    let body = Body::Picture { name: "p1c7ure.png".to_string(), width: 9, height: 9 };
    let put = |store: &mut Store| {
        store.put(body, None, desk.world.now());
        Ok(())
    };
    desk.clipboard.shelf.change(put).expect("saved");
    let config = "[[sources]]\nplugin = \"clipboard\"\n";
    desk.world.write(Place::Config, "config.toml", config).expect("written");
    let cache = desk.world.folder(Place::Cache).to_path_buf();
    // What older versions left.
    let old = json!({ "source": { "plugin": "clipboard" }, "items": [], "x": "hunter2lantern" });
    desk.world.write(Place::Cache, "items/old.json", &old.to_string()).expect("written");
    desk.world.write(Place::Cache, "swatches/12ab34ff.png", "x").expect("written");
    desk.world.write(Place::Cache, "previews/x.json", "hunter2lantern").expect("written");

    // Everything that shows something of an item, not only the clipboard.
    let plugins = crate::plugins(&desk.world).into_iter();
    let shows = ["clipboard", "files", "web", "finder", "git", "dev", "apps"];
    let plugins = plugins.filter(|one| shows.contains(&one.info().id.as_str()));
    let host = Host::start(Arc::clone(&desk.world) as _, plugins.collect::<Vec<Arc<dyn Plugin>>>());
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let end = std::time::Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(std::time::Instant::now() < end, "{what}: {:?}", traces(&cache, WORDS));
            thread::sleep(Duration::from_millis(20));
        }
    };
    let clips = || {
        let catalog = host.catalog();
        let items = catalog.entries.iter().map(|entry| Item::clone(&entry.item));
        items.filter(|item| item.kind == kind::CLIP).collect::<Vec<_>>()
    };
    wait("the clips are there", &|| clips().len() == 4);
    let icons = Icons::new(Arc::clone(&desk.world) as _, &cache, || {});
    let photo = Want::Photo(picture.to_string_lossy().into_owned());
    wait("a picture", &|| icons.get(std::slice::from_ref(&photo), 200).is_some());
    let ended = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut asked = 0;
    for item in clips() {
        let wants = Want::item(&item);
        wait("an icon", &|| wants.is_empty() || icons.get(&wants, 32).is_some());
        for tab in host.all_tabs(&item) {
            asked += 1;
            let ended = Arc::clone(&ended);
            host.preview(&item, &tab, move |said| {
                if let navgator_core::host::Preview::Done(_) = said {
                    ended.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
            });
        }
        host.opened(&item.id).expect("it saves");
    }
    assert!(asked > 4, "the link has a website too");
    wait("the previews", &|| ended.load(std::sync::atomic::Ordering::SeqCst) == asked);
    wait("nothing in the cache", &|| traces(&cache, WORDS).is_empty());
    assert!(!traces(&desk.clipboard.shelf.folder, WORDS).is_empty(), "the store has them");

    // Forgotten, and nowhere at all, also not that it was used.
    let ids = clips().into_iter().map(|clip| clip.id.to_string()).collect::<Vec<_>>();
    for clip in clips() {
        let action = host.actions(&clip).into_iter().find(|one| one.id == "forget");
        let job = Job::new(action.expect("it can go"), Some(Arc::new(clip)));
        Flow::new(job, &host.config()).run(&host, |_| {});
    }
    let all = desk._folder.path();
    wait("they are gone", &|| traces(all, WORDS).is_empty());
    host.refresh_plugin(ID);
    let ids = ids.iter().map(String::as_str).collect::<Vec<_>>();
    wait("no note of them", &|| clips().is_empty() && traces(all, &ids).is_empty());
}

// spec: docs/specs/user-data.md#6
#[test]
fn what_is_private_is_closed_by_itself() {
    use std::{
        fs::{self, Permissions},
        os::unix::fs::PermissionsExt,
    };
    let home = tempfile::tempdir().expect("a folder");
    let folder = home.path().join("open");
    fs::create_dir(&folder).expect("made");
    let open = || fs::set_permissions(&folder, Permissions::from_mode(0o755)).expect("open");
    let mode = |path: &Path| {
        let about = fs::metadata(path).expect("it is there");
        about.permissions().mode() & 0o777
    };
    open();
    let color = swatch::save(&folder, [1, 2, 3, 4]).expect("saved");
    assert_eq!((mode(&color), mode(&folder)), (0o600, 0o700), "the color is its name");
    open();
    let picture = folder.join(store::save_picture(&folder, b"tide").expect("saved"));
    assert_eq!((mode(&picture), mode(&folder)), (0o600, 0o700));
}

/// The app runs, and `navgator run clip:… forget` is another program.
// spec: docs/specs/clipboard.md#3,8
#[test]
fn what_another_program_does_counts() {
    let app = desk();
    app.copy("moon", 1);
    app.copy("reef", 2);
    let command = Desk {
        _folder: tempfile::tempdir().expect("a folder"),
        world: Arc::clone(&app.world),
        clipboard: Clipboard::open(&app.world),
    };
    let items = command.items();
    command.act(&items[2], "forget");
    command.act(&items[1], "keep");
    command.act(&items[0], "pause");
    let file = app.world.folder(Place::User).join("clipboard/clips.json");
    let text = || std::fs::read_to_string(&file).expect("the file");
    assert!(!text().contains("moon"), "the command forgets it");
    app.copy("tide", 3);
    assert!(!text().contains("moon"), "it is back after the next copy: {}", text());
    let items = app.items();
    assert!(items[0].is("paused") && items[2].is(flag::KEPT), "{items:?}");
}

/// Both save something at once, and each has a picture without a clip for a
/// moment.
// spec: docs/specs/clipboard.md#3
#[test]
fn two_programs_lose_no_copy_of_each_other() {
    let app = desk();
    let other = Clipboard::open(&app.world);
    let folder = &app.clipboard.shelf.folder;
    let waits = store::save_picture(folder, b"the other one").expect("saved");
    std::thread::scope(|scope| {
        for (name, shelf) in [("app", &app.clipboard.shelf), ("command", &other.shelf)] {
            scope.spawn(move || {
                for at in 0..40 {
                    let put = |store: &mut Store| {
                        store.put(Body::Text(format!("{name} {at}")), None, 1_798_300_000 + at);
                        Ok(())
                    };
                    shelf.change(put).expect("saved");
                }
            });
        }
    });
    assert_eq!(app.clipboard.shelf.now().expect("it reads").clips.len(), 80);
    assert!(folder.join(waits).exists(), "it can still get its clip");
}
