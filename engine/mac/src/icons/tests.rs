use super::*;
use navgator_core::{
    item::{ItemId, Site},
    memory,
    world::Job,
};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

const RED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" viewBox="0 0 40 20"><rect width="40" height="20" fill="#e02020"/></svg>"##;

/// A folder with pictures and the icons of it. Jobs run when told, so a test
/// sees each moment.
struct Room {
    folder: tempfile::TempDir,
    icons: Arc<Icons>,
    jobs: Arc<Mutex<Vec<Job>>>,
    news: Arc<AtomicUsize>,
}

impl Room {
    fn new() -> Self {
        Self::at(tempfile::tempdir().expect("a folder"))
    }

    fn at(folder: tempfile::TempDir) -> Self {
        let jobs = Arc::<Mutex<Vec<Job>>>::default();
        let news = Arc::<AtomicUsize>::default();
        let (todo, told) = (Arc::clone(&jobs), Arc::clone(&news));
        let world = Arc::new(memory::Memory::new(move |job| todo.held().push(job)));
        let icons = Icons::new(world, &folder.path().join("cache"), move || {
            told.fetch_add(1, Ordering::SeqCst);
        });
        Self { folder, icons, jobs, news }
    }

    /// The same cache after a new start of the app.
    fn again(self) -> Self {
        Self::at(self.folder)
    }

    fn put(&self, name: &str, text: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        fs::create_dir_all(path.parent().expect("a folder")).expect("ours");
        fs::write(&path, text).expect("writable");
        path
    }

    fn work(&self) {
        let jobs = std::mem::take(&mut *self.jobs.held());
        jobs.into_iter().for_each(|job| job());
    }

    /// Ask, let the jobs run, and ask again.
    fn get(&self, want: &Want, px: u32) -> Option<Arc<Picture>> {
        let want = std::slice::from_ref(want);
        self.icons.get(want, px).or_else(|| {
            self.work();
            self.icons.get(want, px)
        })
    }
}

fn url(path: &Path) -> String {
    url::Url::from_file_path(path).expect("a path").to_string()
}

#[test]
fn a_picture_arrives_with_the_news_and_stays() {
    let room = Room::new();
    let want = [Want::File(room.put("logo.svg", RED))];
    assert_eq!(room.icons.get(&want, 32), None);
    assert_eq!(room.icons.get(&want, 32), None, "one job is enough");
    room.work();
    assert_eq!(room.news.load(Ordering::SeqCst), 1);
    let picture = room.icons.get(&want, 32).expect("the logo");
    assert_eq!((picture.width, picture.rgba.len()), (32, 32 * 32 * 4));
    let at = |x: usize, y: usize| &picture.rgba[(y * 32 + x) * 4..][..4];
    assert_eq!(at(16, 2)[3], 0, "a wide logo has air above it");
    assert!(matches!(at(16, 16), [200..=255, 0..60, _, 255]));
    // A zoom keeps the old size until the new one is there.
    let width = || room.icons.get(&want, 48).map(|picture| picture.width);
    assert_eq!(width(), Some(32));
    room.work();
    assert_eq!(width(), Some(48));
}

#[test]
fn a_site_is_asked_for_its_favicon_once_unless_it_is_in_trouble() {
    const PAGE: &str = "<link rel=icon href=/none.png sizes=32x32><link rel=icon href=/i.svg?v=2>";
    const ICON: &[(&str, &str)] =
        &[("/", PAGE), ("/none.png", "<html>no picture"), ("/i.svg?v=2", RED)];
    const NONE: &[(&str, &str)] = &[("/", "<html>")];
    // For each start of the app: is there an icon? Then the calls in all.
    for (pages, there, calls) in [(ICON, true, 2), (NONE, false, 2), (&[], false, 3)] {
        let (site, asked) = fetch::tests::server(move |path| {
            let page = pages.iter().find(|(have, _)| *have == path).map(|(_, body)| *body);
            match page {
                Some(body) => ("200 OK", body.to_string()),
                None if pages.is_empty() => ("503 Busy", String::new()),
                None => ("404 Not Found", String::new()),
            }
        });
        let want = Want::Favicon(site);
        let mut room = Room::new();
        for run in 0..3 {
            assert_eq!(room.get(&want, 32).is_some(), there, "{pages:?} {run}");
            room = room.again();
        }
        assert_eq!(asked.load(Ordering::SeqCst), calls, "{pages:?}");
    }
}

#[test]
fn an_app_has_its_icon() {
    let room = Room::new();
    for (app, there) in [("com.apple.finder", true), ("Safari", true), ("No Such App", false)] {
        assert_eq!(room.get(&Want::App(app.to_string()), 32).is_some(), there, "{app}");
    }
}

// spec: docs/specs/look.md#1
#[test]
fn the_next_best_waits_only_for_near_pictures() {
    let room = Room::new();
    let last = Want::File(room.put("a.svg", RED));
    room.get(&last, 32);
    let near = [Want::Project(room.folder.path().join("nothing")), last.clone()];
    let far = [Want::Favicon("http://127.0.0.1:1".to_string()), last];
    assert_eq!(room.icons.get(&near, 32), None);
    assert!(room.icons.get(&far, 32).is_some());
    room.work();
    assert!(room.icons.get(&near, 32).is_some(), "there is no logo");
}

// spec: docs/specs/look.md#1
#[test]
fn an_item_prefers_its_own_logo_to_the_avatar_of_its_owner() {
    let avatar = "https://avatars.githubusercontent.com/u/1?v=4".to_string();
    let site = |trusted| Some(Site { url: "https://acorn.example".to_string(), trusted });
    let mut item = Item {
        path: Some("/x/acorn".to_string()),
        site: site(false),
        icon: Some(Icon::Url(avatar.clone())),
        ..Item::new(ItemId::path("/x/acorn"), "repo", "acorn")
    };
    let (logo, avatar) = (Want::Project("/x/acorn".into()), Want::Url(avatar));
    assert_eq!(Want::item(&item), [logo.clone(), avatar.clone()]);
    item.site = site(true);
    let favicon = Want::Favicon("https://acorn.example".to_string());
    assert_eq!(Want::item(&item), [logo, favicon, avatar]);
    item.icon = Some(Icon::App("Safari".to_string()));
    assert_eq!(Want::item(&item), [Want::App("Safari".to_string())]);
    item.icon = Icon::glyph("x");
    assert_eq!(Want::item(&item), []);
}

#[test]
fn a_photo_keeps_its_shape() {
    let mut room = Room::new();
    let want = Want::Photo(url(&room.put("a shot.svg", RED)));
    for run in 0..2 {
        let photo = room.get(&want, 60).expect("the photo");
        assert_eq!((photo.width, photo.height), (60, 30), "run {run}");
        room.icons.release(&want, 60);
        assert_eq!(room.icons.get(std::slice::from_ref(&want), 60), None);
        room = room.again();
    }
}

#[test]
fn a_banner_is_no_logo() {
    let room = Room::new();
    let want = Want::Project(room.folder.path().to_path_buf());
    room.put("logo.svg", RED);
    assert_eq!(room.get(&want, 32), None);
    room.put("logo.svg", &RED.replace("40", "20"));
    assert_eq!(room.get(&want, 32), None, "it was looked for a moment ago");
    assert!(room.again().get(&want, 32).is_some(), "a new start looks again");
}

#[test]
fn a_black_logo_says_so() {
    let room = Room::new();
    for (color, shade) in [("#111", Shade::Dark), ("#fff", Shade::Light), ("#e02020", Shade::Any)] {
        let file = room.put(&format!("{shade:?}.svg"), &RED.replace("#e02020", color));
        assert_eq!(room.get(&Want::File(file), 32).expect("a picture").shade, shade);
    }
}

// spec: docs/specs/strangers.md#4
#[test]
fn a_text_shows_only_files_of_its_own_folder() {
    let room = Room::new();
    let (inside, outside) = (room.put("acorn/in.svg", RED), room.put("out.svg", RED));
    let mine = room.folder.path().join("acorn");
    let text = |path: &Path| path.to_string_lossy().into_owned();
    for (address, folder, shows) in [
        (text(&inside), Some(&mine), true),
        (url(&inside), Some(&mine), true),
        (text(&mine.join("../out.svg")), Some(&mine), false),
        (url(&outside), Some(&mine), false),
        // A README of GitHub has no folder.
        (url(&inside), None, false),
        (text(&inside), None, false),
    ] {
        let want = Want::InText(address, folder.cloned());
        assert_eq!(room.get(&want, 60).is_some(), shows, "{want:?}");
    }
}

// spec: docs/specs/strangers.md#5
#[test]
fn a_pipe_or_a_huge_file_is_no_picture() {
    let room = Arc::new(Room::new());
    let (pipe, huge) = (room.folder.path().join("a.png"), room.put("b.svg", RED));
    paths::pipe(&pipe);
    let file = fs::OpenOptions::new().write(true).open(&huge);
    // It has no blocks on the disk.
    file.and_then(|file| file.set_len(LARGEST + 1)).expect("it grows");
    let (send, done) = std::sync::mpsc::channel();
    for path in [pipe, huge] {
        for want in [Want::Photo(path.to_string_lossy().into_owned()), Want::File(path)] {
            let (room, send) = (Arc::clone(&room), send.clone());
            std::thread::spawn(move || send.send(room.get(&want, 32)));
            let picture = done.recv_timeout(Duration::from_secs(20));
            assert_eq!(picture.expect("it ends"), None);
        }
    }
}

#[test]
fn the_memory_for_pictures_has_an_end() {
    let Room { icons, .. } = Room::new();
    let want = |n: usize| Want::App(n.to_string());
    let one = Picture { width: 512, height: 512, rgba: vec![0; 512 * 512 * 4], shade: Shade::Any };
    let room = MOST_BYTES / one.rgba.len();
    for n in 0..room + 10 {
        icons.learn(want(n), 512, Some(one.clone()));
        // Someone looks at the first one all the time.
        assert!(icons.get(&[want(0)], 512).is_some(), "{n}");
    }
    let known = icons.known.held();
    assert_eq!((known.all.len(), known.bytes), (room, MOST_BYTES));
    assert!(!known.all.contains_key(&want(1)));
    assert!(known.all.contains_key(&want(room + 9)));
}

// spec: docs/specs/look.md#10
#[test]
fn no_copy_of_a_file_of_the_user_is_kept() {
    let room = Room::new();
    let old = room.put("cache/icons/a@64.png", "an older version");
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="#f80"/></svg>"##;
    let path = room.put("tide.svg", svg);
    let text = room.put("tide.txt", "x");
    let address = path.to_string_lossy().into_owned();
    for want in [Want::File(path), Want::File(text), Want::Photo(address)] {
        assert!(room.get(&want, 32).is_some(), "{want:?}");
    }
    assert!(!old.exists());
    let kept = fs::read_dir(room.folder.path().join("cache/drawn"));
    assert_eq!(kept.map_or(0, Iterator::count), 0);
}
