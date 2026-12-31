use super::*;
use navgator_core::plugin::{Cancel, Event};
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
        change(
            &self.clipboard.store,
            &*self.world,
            &self.clipboard.folder,
            Limits::default(),
            |store| {
                store.put(body, None, self.world.now() - 1000 + at);
                Ok(())
            },
        )
        .expect("saved");
    }

    fn items(&self) -> Vec<Item> {
        let items = Arc::new(Mutex::new(Vec::new()));
        let put = Arc::clone(&items);
        let sink = Sink::new(Cancel::default(), move |event| {
            if let Event::Item(Batch::Put(items)) = event {
                lock(&put).extend(items);
            }
        });
        self.clipboard.scan(&Scan::default(), sink);
        let items = lock(&items).clone();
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
    let name = store::save_picture(&desk.clipboard.folder, b"tide").expect("saved");
    let mode = |name: &str| {
        let about = std::fs::metadata(desk.clipboard.folder.join(name));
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
    let own = &desk.clipboard.folder;
    let name = store::save_picture(own, b"a picture").expect("saved");
    let text = own.join(&name).with_extension("txt");
    let put = |name: &str| {
        let body = Body::Picture { name: name.to_string(), width: 9, height: 9 };
        change(&desk.clipboard.store, &*desk.world, own, Limits::default(), |store| {
            store.put(body, None, desk.world.now());
            Ok(())
        })
        .expect("saved");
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
