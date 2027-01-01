use super::*;
use crate::desk::Desk;
use navgator_core::{
    item::{ItemId, Site},
    memory,
    world::Job,
};
use std::sync::atomic::{AtomicUsize, Ordering};

const RED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" viewBox="0 0 40 20"><rect width="40" height="20" fill="#e02020"/></svg>"##;

/// A folder with pictures and the icons of it. Jobs run when told, so a test
/// sees each moment.
struct Room {
    desk: Desk,
    icons: Arc<Icons>,
    jobs: Arc<Mutex<Vec<Job>>>,
    news: Arc<AtomicUsize>,
}

impl Room {
    /// One on a desk of before is a new start of the app.
    fn at(desk: Desk) -> Self {
        let jobs = Arc::<Mutex<Vec<Job>>>::default();
        let news = Arc::<AtomicUsize>::default();
        let (todo, told) = (Arc::clone(&jobs), Arc::clone(&news));
        let world = Arc::new(memory::Memory::new(move |job| todo.held().push(job)));
        let icons = Icons::new(world, &desk.path("cache"), move || {
            told.fetch_add(1, Ordering::SeqCst);
        });
        Self { desk, icons, jobs, news }
    }

    /// Ask, let the jobs run, and ask again.
    fn get(&self, want: &Want, px: u32) -> Option<Arc<Picture>> {
        let want = std::slice::from_ref(want);
        self.icons.get(want, px).or_else(|| {
            self.work();
            self.icons.get(want, px)
        })
    }

    fn work(&self) {
        let jobs = std::mem::take(&mut *self.jobs.held());
        jobs.into_iter().for_each(|job| job());
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

// spec: docs/specs/look.md#1
#[test]
fn a_picture_arrives_with_the_news_and_stays() {
    let room = Room::at(Desk::new());
    let want = [Want::File(room.desk.put("logo.svg", RED))];
    let width = |wants: &[Want], px| room.icons.get(wants, px).map(|picture| picture.width);
    assert_eq!((width(&want, 32), width(&want, 32)), (None, None));
    room.work();
    assert_eq!((width(&want, 32), room.news.load(Ordering::SeqCst)), (Some(32), 1), "one job");
    // A zoom keeps the old size until the new one is there.
    assert_eq!(width(&want, 48), Some(32));
    room.work();
    assert_eq!(width(&want, 48), Some(48));
    // The next best waits only for what is near.
    let near = [Want::Project(room.desk.path("nothing")), want[0].clone()];
    let far = [Want::Favicon("http://127.0.0.1:1".to_string()), want[0].clone()];
    assert_eq!((width(&near, 32), width(&far, 32)), (None, Some(32)));
    room.work();
    assert_eq!(width(&near, 32), Some(32), "there is no logo");
}

// spec: docs/specs/look.md#10
#[test]
fn each_kind_of_picture_has_its_shape_and_no_copy_of_a_file_is_kept() {
    let room = Room::at(Desk::new());
    for (color, shade) in [("#111", Shade::Dark), ("#fff", Shade::Light), ("#e02020", Shade::Any)] {
        let file = room.desk.put(&format!("{shade:?}.svg"), RED.replace("#e02020", color));
        let picture = room.get(&Want::File(file.clone()), 32).unwrap();
        let at = |x: usize, y: usize| picture.rgba[(y * 32 + x) * 4 + 3];
        // A wide logo has air above it.
        assert_eq!((picture.width, picture.height, at(16, 2), at(16, 16)), (32, 32, 0, 255));
        assert_eq!(picture.shade, shade);
        let photo = Want::Photo(text(&file));
        let size = room.get(&photo, 60).map(|photo| (photo.width, photo.height));
        assert_eq!(size, Some((60, 30)));
        room.icons.release(&photo, 60);
        assert_eq!(room.icons.get(&[photo], 60), None);
    }
    assert!(room.get(&Want::File(room.desk.put("tide.txt", "x")), 32).is_some());
    assert!(paths::entries(&room.desk.path("cache/drawn")).unwrap().is_empty());
    for (app, there) in [("com.apple.finder", true), ("Safari", true), ("No Such App", false)] {
        assert_eq!(room.get(&Want::App(app.to_string()), 32).is_some(), there, "{app}");
    }
    let logo = Want::Project(room.desk.path("acorn"));
    room.desk.put("acorn/logo.svg", RED);
    assert_eq!(room.get(&logo, 32), None, "a banner");
    room.desk.put("acorn/logo.svg", RED.replace("40", "20"));
    assert_eq!(room.get(&logo, 32), None, "it was looked for a moment ago");
    assert!(Room::at(room.desk).get(&logo, 32).is_some(), "a new start looks again");
}

#[test]
fn a_site_is_asked_for_its_favicon_once_unless_it_is_in_trouble() {
    const PAGE: &str = "<link rel=icon href=/none.png sizes=32x32><link rel=icon href=/i.svg?v=2>";
    // For each start of the app: is there an icon? Then the calls in all.
    for (page, ok, there, calls) in
        [(PAGE, "200 OK", true, 2), ("", "200 OK", false, 2), ("", "503 Busy", false, 3)]
    {
        let (site, asked) = fetch::tests::server(move |path| match path {
            "/" => (ok, page.to_string()),
            "/i.svg?v=2" => ("200 OK", RED.to_string()),
            _ => ("404 Not Found", String::new()),
        });
        let (want, mut desk) = (Want::Favicon(site), Desk::new());
        for _ in 0..3 {
            let room = Room::at(desk);
            assert_eq!(room.get(&want, 32).is_some(), there, "{ok} {page}");
            desk = room.desk;
        }
        assert_eq!(asked.load(Ordering::SeqCst), calls, "{ok} {page}");
    }
}

// spec: docs/specs/look.md#1
#[test]
fn an_item_prefers_its_own_logo_to_the_avatar_of_its_owner() {
    let avatar = "https://avatars.githubusercontent.com/u/1?v=4".to_string();
    let site = "https://acorn.example".to_string();
    let (logo, favicon) = (Want::Project("/x/acorn".into()), Want::Favicon(site.clone()));
    let (face, app) = (Want::Url(avatar.clone()), Want::App("Safari".to_string()));
    for (icon, trusted, wants) in [
        (Some(Icon::Url(avatar.clone())), false, &[logo.clone(), face.clone()][..]),
        (Some(Icon::Url(avatar)), true, &[logo.clone(), favicon, face]),
        (None, false, &[logo]),
        (Some(Icon::App("Safari".to_string())), true, &[app]),
        (Icon::glyph("x"), true, &[]),
    ] {
        let site = Some(Site { url: site.clone(), trusted });
        let item = Item::new(ItemId::path("/x/acorn"), "repo", "acorn");
        assert_eq!(Want::item(&Item { path: Some("/x/acorn".into()), site, icon, ..item }), wants);
    }
}

// spec: docs/specs/strangers.md#4,5
#[test]
fn a_text_shows_only_normal_files_of_its_own_folder() {
    let room = Arc::new(Room::at(Desk::new()));
    let (inside, outside) = (room.desk.put("acorn/a b.svg", RED), room.desk.put("out.svg", RED));
    let mine = Some(room.desk.path("acorn"));
    let url = |path: &Path| url::Url::from_file_path(path).unwrap().to_string();
    let (pipe, huge) = (room.desk.path("a.png"), room.desk.put("b.svg", RED));
    paths::pipe(&pipe);
    // It has no blocks on the disk.
    fs::File::options().write(true).open(&huge).unwrap().set_len(LARGEST + 1).unwrap();
    for (want, shows) in [
        (Want::InText(text(&inside), mine.clone()), true),
        (Want::InText(url(&inside), mine.clone()), true),
        (Want::InText(text(&inside.with_file_name("../out.svg")), mine.clone()), false),
        (Want::InText(url(&outside), mine), false),
        // A README of GitHub has no folder.
        (Want::InText(url(&inside), None), false),
        (Want::InText(text(&inside), None), false),
        (Want::Photo(url(&outside)), true),
        (Want::Photo(text(&pipe)), false),
        (Want::File(pipe), false),
        (Want::Photo(text(&huge)), false),
        (Want::File(huge), false),
    ] {
        let (send, done) = std::sync::mpsc::channel();
        let (room, asked) = (Arc::clone(&room), want.clone());
        std::thread::spawn(move || send.send(room.get(&asked, 60)));
        let picture = done.recv_timeout(Duration::from_secs(20)).expect("it ends");
        assert_eq!(picture.is_some(), shows, "{want:?}");
    }
}

#[test]
fn the_memory_for_pictures_has_an_end() {
    let Room { icons, .. } = Room::at(Desk::new());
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
    assert!(!known.all.contains_key(&want(1)) && known.all.contains_key(&want(room + 9)));
}
