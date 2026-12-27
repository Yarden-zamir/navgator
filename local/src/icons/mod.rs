//! Pictures for items, actions and tabs: the logo in a project, the favicon of
//! a site, an avatar, the icon of an app.
//!
//! [`Icons::get`] is for drawing code: it answers from memory and starts the
//! slow part in the background. The cache folder keeps each picture at the size
//! in which it shows.

mod fetch;
mod picture;
mod project;

pub use picture::{Picture, Shade};

use crate::{address, apps, files::paths};
use fetch::Miss;
use navgator_core::{
    item::{kind, Icon, Item},
    world::World,
};
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSString;
use picture::Drawn;
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap, HashMap},
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime},
};

const DAY: u64 = 24 * 60 * 60;
/// Look for a newer version of a picture of the web after this time.
const FRESH: Duration = Duration::from_secs(7 * DAY);
/// Ask again for a picture that did not exist.
const GONE: Duration = Duration::from_secs(DAY);
/// Forget pictures that nobody made again for this long.
const OLD: Duration = Duration::from_secs(90 * DAY);
/// Seconds until the next try after a miss while the app runs.
const RETRY: i64 = 5 * 60;
/// More is no picture for a preview.
const LARGEST: u64 = 32 << 20;
/// Pictures in memory. What nobody asked for the longest goes first, and comes
/// back from the disk.
const MOST_BYTES: usize = 64 << 20;

/// Something that has a picture.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Want {
    /// An address of a picture.
    Url(String),
    /// The icon of a website, from its address.
    Favicon(String),
    /// A picture file. For another file, the icon that Finder shows.
    File(PathBuf),
    /// A bundle id, a name or a path.
    App(String),
    /// The logo in the folder of a project.
    Project(PathBuf),
    /// A picture that the user looks at, by its address or path. It keeps its
    /// shape, and `px` is the most that it may be wide.
    Photo(String),
    /// The same in a text, which a stranger can have written: of the files on
    /// this disk, it may only show those in this folder.
    InText(String, Option<PathBuf>),
}

impl Want {
    /// `None` for a glyph, which is text.
    pub fn icon(icon: &Icon) -> Option<Self> {
        match icon {
            Icon::Glyph(_) => None,
            Icon::Url(url) => Some(Self::Url(url.clone())),
            Icon::File(path) => Some(Self::File(apps::full_path(path))),
            Icon::App(app) => Some(Self::App(app.clone())),
        }
    }

    /// What can stand for an item, best first. An item with a glyph of its own
    /// has none.
    pub fn item(item: &Item) -> Vec<Self> {
        let own = item.icon.as_ref().map(Self::icon);
        // An avatar shows who made it, which is less than its own logo.
        let avatar = match &own {
            None => None,
            Some(Some(Self::Url(url)))
                if address::web(url).is_some_and(|url| fetch::is_avatar(&url)) =>
            {
                own.flatten()
            }
            Some(icon) => return icon.iter().cloned().collect(),
        };
        let mut wants = Vec::new();
        if item.kind != kind::GROUP && item.kind != kind::FILE {
            wants.extend(item.path.as_ref().map(|path| Self::Project(path.into())));
            // Asking a site tells it who we are, so only ask trusted ones.
            let site = item.site.as_ref().filter(|site| site.trusted);
            wants.extend(site.map(|site| Self::Favicon(site.url.clone())));
        }
        wants.extend(avatar);
        wants
    }

    /// It keeps its shape, and can be large.
    pub fn is_photo(&self) -> bool {
        matches!(self, Self::Photo(_) | Self::InText(..))
    }

    /// Comes from this Mac, so it is here in a moment.
    fn is_near(&self) -> bool {
        !matches!(self, Self::Url(_) | Self::Favicon(_))
    }
}

enum Known {
    /// Someone works on it.
    Busy,
    Here {
        picture: Arc<Picture>,
        /// The turn of the last question for it.
        used: u64,
    },
    /// There was none at this time.
    Missing(i64),
}

#[derive(Default)]
struct Memory {
    all: HashMap<Want, BTreeMap<u32, Known>>,
    turn: u64,
    /// Of all pictures.
    bytes: usize,
}

impl Memory {
    fn put(&mut self, want: Want, px: u32, known: Known) {
        self.remove(&want, px);
        if let Known::Here { picture, .. } = &known {
            self.bytes += picture.rgba.len();
        }
        self.all.entry(want).or_default().insert(px, known);
        while self.bytes > MOST_BYTES && self.forget_oldest() {}
    }

    fn remove(&mut self, want: &Want, px: u32) {
        let Some(sizes) = self.all.get_mut(want) else {
            return;
        };
        if let Some(Known::Here { picture, .. }) = sizes.remove(&px) {
            self.bytes -= picture.rgba.len();
        }
        if sizes.is_empty() {
            self.all.remove(want);
        }
    }

    fn forget_oldest(&mut self) -> bool {
        let sizes = self.all.iter();
        let all = sizes.flat_map(|(want, sizes)| sizes.iter().map(move |(px, at)| (want, *px, at)));
        let here = all.filter_map(|(want, px, known)| match known {
            Known::Here { used, .. } => Some((*used, want, px)),
            _ => None,
        });
        let oldest = here.min_by_key(|(used, ..)| *used);
        let oldest = oldest.map(|(_, want, px)| (want.clone(), px));
        if let Some((want, px)) = &oldest {
            self.remove(want, *px);
        }
        oldest.is_some()
    }
}

pub struct Icons {
    world: Arc<dyn World>,
    folder: PathBuf,
    known: Mutex<Memory>,
    /// A picture arrived: draw again.
    news: Box<dyn Fn() + Send + Sync>,
}

impl Icons {
    /// `cache` is the cache folder of navgator. `news` runs on a worker thread
    /// each time that a new picture is there.
    pub fn new(
        world: Arc<dyn World>,
        cache: &Path,
        news: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        let folder = cache.join("icons");
        let old = folder.clone();
        world.spawn(false, Box::new(move || forget_old(&old)));
        Arc::new(Self {
            world,
            folder,
            known: Mutex::default(),
            news: Box::new(news),
        })
    }

    fn known(&self) -> MutexGuard<'_, Memory> {
        self.known.lock().expect("no thread panics with the lock")
    }

    /// The best picture that is in memory. It never waits; what is missing
    /// comes with the news. `px` is the size on the screen: twice the points.
    pub fn get(self: &Arc<Self>, wants: &[Want], px: u32) -> Option<Arc<Picture>> {
        self.find(wants, px).map(|(_, picture)| picture)
    }

    /// As [`Self::get`], with the place in `wants` of the one that it shows.
    pub fn find(self: &Arc<Self>, wants: &[Want], px: u32) -> Option<(usize, Arc<Picture>)> {
        let now = self.world.now();
        let mut start = Vec::new();
        let mut found = None;
        let mut known = self.known();
        known.turn += 1;
        let turn = known.turn;
        for (at, want) in wants.iter().enumerate() {
            let sizes = known.all.entry(want.clone()).or_default();
            let ask = match sizes.get_mut(&px) {
                Some(Known::Here { picture, used }) => {
                    *used = turn;
                    found = Some((at, Arc::clone(picture)));
                    break;
                }
                Some(Known::Missing(at)) if now - *at < RETRY => continue,
                Some(Known::Busy) => false,
                Some(Known::Missing(_)) | None => true,
            };
            if ask {
                sizes.insert(px, Known::Busy);
                start.push(want.clone());
            }
            // After a zoom, the old size is better than nothing.
            let other = sizes.values().find_map(|known| match known {
                Known::Here { picture, .. } => Some(Arc::clone(picture)),
                _ => None,
            });
            // Do not show the second best for the blink until this one is here.
            if other.is_some() || want.is_near() {
                found = other.map(|picture| (at, picture));
                break;
            }
        }
        drop(known);
        for want in start {
            let icons = Arc::clone(self);
            self.world
                .spawn(false, Box::new(move || icons.load(want, px)));
        }
        found
    }

    /// The caller keeps the picture itself from now on. The next question reads
    /// it from the disk.
    pub fn release(&self, want: &Want, px: u32) {
        self.known().remove(want, px);
    }

    /// Look again for everything that had no picture.
    pub fn retry(&self) {
        for sizes in self.known().all.values_mut() {
            sizes.retain(|_, known| !matches!(known, Known::Missing(_)));
        }
    }

    fn load(&self, want: Want, px: u32) {
        // A panic in a decoder must not leave the entry busy for ever.
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            autoreleasepool(|_| self.make(&want, px))
        }));
        let picture = made.unwrap_or_default();
        self.learn(want, px, picture);
    }

    fn learn(&self, want: Want, px: u32, picture: Option<Picture>) {
        let mut memory = self.known();
        let known = match picture {
            Some(picture) => Known::Here {
                picture: Arc::new(picture),
                used: memory.turn,
            },
            None => Known::Missing(self.world.now()),
        };
        memory.put(want, px, known);
        drop(memory);
        // A miss is news too: the next best can show now.
        (self.news)();
    }

    fn make(&self, want: &Want, px: u32) -> Option<Picture> {
        match want {
            Want::File(path) => self.file(path, px),
            Want::Project(path) => {
                let logo = project::find(path)?;
                self.kept(&logo, px, || {
                    let drawn =
                        picture::from_bytes(&paths::read(&logo, project::LARGEST).ok()?, px)?;
                    (!drawn.is_banner).then_some(drawn)
                })
            }
            Want::App(app) => self.system_icon(&apps::find(app)?, px),
            Want::Url(_) | Want::Favicon(_) => self.web(want, px),
            Want::Photo(address) => match photo_file(address) {
                Some(path) => self.photo(&path, px),
                None => self.web(want, px),
            },
            Want::InText(address, folder) => match photo_file(address) {
                Some(path) => self.photo(&paths::inside(folder.as_ref()?, &path)?, px),
                None => self.web(want, px),
            },
        }
    }

    fn photo(&self, path: &Path, px: u32) -> Option<Picture> {
        self.kept(path, px, || {
            picture::photo(&paths::read(path, LARGEST).ok()?, px)
        })
    }

    fn file(&self, path: &Path, px: u32) -> Option<Picture> {
        let picture = ["png", "svg", "ico", "icns", "jpg", "jpeg", "webp", "gif"];
        let ending = path.extension()?.to_str()?.to_ascii_lowercase();
        if !picture.contains(&ending.as_str()) {
            return self.system_icon(path, px);
        }
        self.kept(path, px, || {
            picture::from_bytes(&paths::read(path, LARGEST).ok()?, px)
        })
    }

    fn system_icon(&self, path: &Path, px: u32) -> Option<Picture> {
        self.kept(path, px, || {
            let name = NSString::from_str(path.to_str()?);
            picture::draw(&NSWorkspace::sharedWorkspace().iconForFile(&name), px)
        })
    }

    /// Make the picture of a file once, and again when the file changes.
    fn kept(&self, path: &Path, px: u32, make: impl Fn() -> Option<Drawn>) -> Option<Picture> {
        let about = fs::metadata(path).ok()?;
        let place = self.place(&(path, about.modified().ok(), about.len()), px);
        if let Some(picture) = read(&place) {
            return Some(picture);
        }
        let drawn = make()?;
        write(&place, &drawn.png);
        Some(drawn.picture)
    }

    fn web(&self, want: &Want, px: u32) -> Option<Picture> {
        let place = self.place(want, px);
        let age = fs::metadata(&place)
            .and_then(|about| about.modified())
            .ok()
            .map(|at| SystemTime::now().duration_since(at).unwrap_or_default());
        let had = read(&place);
        match (&had, age) {
            (Some(_), Some(age)) if age < FRESH => return had,
            // An empty file says that there is none.
            (None, Some(age)) if age < GONE => return None,
            // Show the old one while the new one loads.
            (Some(old), _) => self.learn(want.clone(), px, Some(old.clone())),
            _ => {}
        }
        let draw = |bytes: &[u8]| picture::from_bytes(bytes, px);
        let drawn = match want {
            Want::Favicon(site) => fetch::favicon(site, px, draw),
            Want::Url(url) => {
                fetch::picture(url, px).and_then(|bytes| draw(&bytes).ok_or(Miss::Gone))
            }
            Want::Photo(address) | Want::InText(address, _) => address::web(address)
                .ok_or(Miss::Gone)
                .and_then(|url| fetch::photo(&url))
                .and_then(|bytes| picture::photo(&bytes, px).ok_or(Miss::Gone)),
            _ => Err(Miss::Gone),
        };
        match drawn {
            Ok(drawn) => {
                write(&place, &drawn.png);
                Some(drawn.picture)
            }
            Err(Miss::Gone) if had.is_none() => {
                write(&place, b"");
                None
            }
            // An old picture is better than none.
            Err(_) => had,
        }
    }

    fn place(&self, key: &impl Hash, px: u32) -> PathBuf {
        // A new Rust may hash in another way; then the cache fills again.
        let mut hash = DefaultHasher::new();
        key.hash(&mut hash);
        self.folder.join(format!("{:016x}@{px}.png", hash.finish()))
    }
}

/// The file has the size already, so nothing is too wide.
fn read(place: &Path) -> Option<Picture> {
    let bytes = fs::read(place).ok().filter(|bytes| !bytes.is_empty())?;
    picture::photo(&bytes, u32::MAX).map(|drawn| drawn.picture)
}

/// The file behind an address such as `file:///x/a%20b.png` or `/x/a b.png`.
fn photo_file(address: &str) -> Option<PathBuf> {
    match url::Url::parse(address) {
        Ok(url) if url.scheme() == "file" => url.to_file_path().ok(),
        Ok(_) => None,
        Err(_) => Some(apps::full_path(address)).filter(|path| path.is_absolute()),
    }
}

/// A picture that cannot be kept is made again next time.
fn write(place: &Path, bytes: &[u8]) {
    let new = place.with_extension(format!("{:?}.new", std::thread::current().id()));
    let done = place
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&new, bytes))
        .and_then(|()| fs::rename(&new, place));
    if done.is_err() {
        let _ = fs::remove_file(&new);
    }
}

fn forget_old(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|about| about.modified())
            .ok()
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_some_and(|age| age > OLD);
        if old {
            // Another process may have been quicker.
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{
        item::{ItemId, Site},
        problem::Problem,
        world::{Job, Place},
    };
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::atomic::{AtomicUsize, Ordering},
    };

    /// Runs jobs when told, so a test sees each moment.
    #[derive(Default)]
    struct Desk(Mutex<Vec<Job>>);

    impl World for Desk {
        fn now(&self) -> i64 {
            1_000
        }
        fn spawn(&self, _: bool, job: Job) {
            self.0.lock().expect("the lock is fine").push(job);
        }
        fn read(&self, _: Place, _: &str) -> Result<Option<String>, Problem> {
            Ok(None)
        }
        fn write(&self, _: Place, _: &str, _: &str) -> Result<(), Problem> {
            Ok(())
        }
    }

    impl Desk {
        fn work(&self) {
            for job in std::mem::take(&mut *self.0.lock().expect("the lock is fine")) {
                job();
            }
        }
    }

    const RED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" viewBox="0 0 40 20"><rect width="40" height="20" fill="#e02020"/></svg>"##;

    fn icons(folder: &Path) -> (Arc<Desk>, Arc<Icons>, Arc<AtomicUsize>) {
        let (desk, count) = (Arc::new(Desk::default()), Arc::new(AtomicUsize::new(0)));
        let told = Arc::clone(&count);
        let icons = Icons::new(Arc::clone(&desk) as _, folder, move || {
            told.fetch_add(1, Ordering::SeqCst);
        });
        (desk, icons, count)
    }

    /// Serves `answers` (path, type and status, body) and counts the calls.
    fn server(answers: Vec<(&'static str, &'static str, String)>) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let url = format!("http://{}", listener.local_addr().expect("an address"));
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                count.fetch_add(1, Ordering::SeqCst);
                let mut bytes = [0; 4096];
                let read = stream.read(&mut bytes).unwrap_or(0);
                let text = String::from_utf8_lossy(&bytes[..read]).into_owned();
                let path = text.split(' ').nth(1).unwrap_or("/");
                let (status, body) = answers
                    .iter()
                    .find(|(have, _, _)| *have == path)
                    .map_or(("404 Not Found", ""), |(_, status, body)| (*status, body));
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (url, calls)
    }

    #[test]
    fn a_picture_arrives_with_the_news_and_stays() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("logo.svg");
        fs::write(&file, RED).expect("writable");
        let (desk, icons, news) = icons(folder.path());
        let want = [Want::File(file)];
        assert_eq!(icons.get(&want, 32), None);
        assert_eq!(icons.get(&want, 32), None, "one job is enough");
        desk.work();
        assert_eq!(news.load(Ordering::SeqCst), 1);
        let picture = icons.get(&want, 32).expect("the logo");
        assert_eq!((picture.width, picture.rgba.len()), (32, 32 * 32 * 4));
        let at = |x: usize, y: usize| &picture.rgba[(y * 32 + x) * 4..][..4];
        assert_eq!(at(16, 2)[3], 0, "a wide logo has air above it");
        let [red, green, _, alpha] = at(16, 16) else {
            panic!("a pixel");
        };
        assert!(*red > 200 && *green < 60 && *alpha == 255);
        // A zoom keeps the old size until the new one is there.
        assert_eq!(icons.get(&want, 48).map(|picture| picture.width), Some(32));
        desk.work();
        assert_eq!(icons.get(&want, 48).map(|picture| picture.width), Some(48));
    }

    #[test]
    fn the_favicon_of_a_site_is_kept_on_disk() {
        let folder = tempfile::tempdir().expect("a folder");
        let page = "<link rel=icon href=/none.png sizes=32x32><link rel=icon href=/i.svg?v=2>";
        let (site, calls) = server(vec![
            ("/", "200 OK", page.to_string()),
            ("/none.png", "200 OK", "<html>not a picture".to_string()),
            ("/i.svg?v=2", "200 OK", RED.to_string()),
        ]);
        let want = [Want::Favicon(site)];
        for run in 0..2 {
            let (desk, icons, _) = icons(folder.path());
            assert_eq!(icons.get(&want, 32), None);
            desk.work();
            assert!(icons.get(&want, 32).is_some(), "run {run}");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2, "the page and its icon");
    }

    #[test]
    fn a_site_without_an_icon_is_not_asked_each_time() {
        let folder = tempfile::tempdir().expect("a folder");
        let (site, calls) = server(vec![("/", "200 OK", "<html>".to_string())]);
        let want = [Want::Favicon(site)];
        for _ in 0..3 {
            let (desk, icons, _) = icons(folder.path());
            assert_eq!(icons.get(&want, 32), None);
            desk.work();
            assert_eq!(icons.get(&want, 32), None);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_server_in_trouble_is_asked_again() {
        let folder = tempfile::tempdir().expect("a folder");
        let (site, calls) = server(vec![("/", "503 Busy", String::new())]);
        let want = [Want::Favicon(site)];
        for _ in 0..2 {
            let (desk, icons, _) = icons(folder.path());
            icons.get(&want, 32);
            desk.work();
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn an_app_has_its_icon() {
        let folder = tempfile::tempdir().expect("a folder");
        let (desk, icons, _) = icons(folder.path());
        let wants = ["com.apple.finder", "Safari"].map(|app| [Want::App(app.to_string())]);
        for want in &wants {
            icons.get(want, 32);
        }
        desk.work();
        for want in &wants {
            assert!(icons.get(want, 32).is_some(), "{want:?}");
        }
        assert_eq!(icons.get(&[Want::App("No Such App".into())], 32), None);
    }

    #[test]
    fn the_next_best_waits_only_for_near_pictures() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("a.svg");
        fs::write(&file, RED).expect("writable");
        let (desk, icons, _) = icons(folder.path());
        icons.get(&[Want::File(file.clone())], 32);
        desk.work();
        let near = Want::Project(folder.path().join("nothing"));
        let far = Want::Favicon("http://127.0.0.1:1".to_string());
        let last = Want::File(file);
        assert_eq!(icons.get(&[near.clone(), last.clone()], 32), None);
        assert!(icons.get(&[far, last.clone()], 32).is_some());
        desk.work();
        assert!(icons.get(&[near, last], 32).is_some(), "there is no logo");
    }

    #[test]
    fn an_item_prefers_its_own_logo_to_the_avatar_of_its_owner() {
        let mut item = Item::new(ItemId::path("/x/acorn"), kind::REPO, "acorn");
        item.path = Some("/x/acorn".to_string());
        item.site = Some(Site {
            url: "https://acorn.example".to_string(),
            trusted: false,
        });
        let avatar = "https://avatars.githubusercontent.com/u/1?v=4";
        item.icon = Some(Icon::Url(avatar.to_string()));
        let (logo, avatar) = (Want::Project("/x/acorn".into()), Want::Url(avatar.into()));
        assert_eq!(Want::item(&item), [logo.clone(), avatar.clone()]);
        item.site.as_mut().expect("a site").trusted = true;
        let favicon = Want::Favicon("https://acorn.example".to_string());
        assert_eq!(Want::item(&item), [logo, favicon, avatar]);
        item.icon = Some(Icon::App("Safari".to_string()));
        assert_eq!(Want::item(&item), [Want::App("Safari".to_string())]);
        item.icon = Some(Icon::Glyph("x".to_string()));
        assert_eq!(Want::item(&item), []);
    }

    #[test]
    fn a_photo_keeps_its_shape() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("a shot.svg");
        fs::write(&file, RED).expect("writable");
        let address = url::Url::from_file_path(&file).expect("a path").to_string();
        for run in 0..2 {
            let (desk, icons, _) = icons(folder.path());
            let want = [Want::Photo(address.clone())];
            icons.get(&want, 60);
            desk.work();
            let photo = icons.get(&want, 60).expect("the photo");
            assert_eq!((photo.width, photo.height), (60, 30), "run {run}");
            icons.release(&want[0], 60);
            assert_eq!(icons.get(&want, 60), None);
        }
    }

    #[test]
    fn a_banner_is_no_logo() {
        let folder = tempfile::tempdir().expect("a folder");
        fs::write(folder.path().join("logo.svg"), RED).expect("writable");
        let (desk, icons, _) = icons(folder.path());
        let want = [Want::Project(folder.path().to_path_buf())];
        icons.get(&want, 32);
        desk.work();
        assert_eq!(icons.get(&want, 32), None);
        icons.retry();
        let square = RED.replace("viewBox=\"0 0 40 20\"", "viewBox=\"0 0 20 20\"");
        let square = square.replace(
            "width=\"40\" height=\"20\" view",
            "width=\"20\" height=\"20\" view",
        );
        fs::write(folder.path().join("logo.svg"), square).expect("writable");
        icons.get(&want, 32);
        desk.work();
        assert!(icons.get(&want, 32).is_some());
    }

    #[test]
    fn a_black_logo_says_so() {
        let folder = tempfile::tempdir().expect("a folder");
        for (color, shade) in [
            ("#111", Shade::Dark),
            ("#fff", Shade::Light),
            ("#e02020", Shade::Any),
        ] {
            let file = folder.path().join(format!("{shade:?}.svg"));
            fs::write(&file, RED.replace("#e02020", color)).expect("writable");
            let (desk, icons, _) = icons(folder.path());
            let want = [Want::File(file)];
            icons.get(&want, 32);
            desk.work();
            assert_eq!(icons.get(&want, 32).expect("a picture").shade, shade);
        }
    }

    #[test]
    fn a_text_shows_only_files_of_its_own_folder() {
        let all = tempfile::tempdir().expect("a folder");
        let mine = all.path().join("acorn");
        fs::create_dir(&mine).expect("a folder");
        for file in [mine.join("in.svg"), all.path().join("out.svg")] {
            fs::write(file, RED).expect("writable");
        }
        let shows = |address: String, folder: Option<&Path>| {
            let (desk, icons, _) = icons(&all.path().join("cache"));
            let want = [Want::InText(address, folder.map(Path::to_path_buf))];
            icons.get(&want, 60);
            desk.work();
            icons.get(&want, 60).is_some()
        };
        let url = |path: PathBuf| url::Url::from_file_path(path).expect("a path").to_string();
        let path = |path: PathBuf| path.to_string_lossy().into_owned();
        assert!(shows(path(mine.join("in.svg")), Some(&mine)));
        assert!(shows(url(mine.join("in.svg")), Some(&mine)));
        assert!(!shows(path(mine.join("../out.svg")), Some(&mine)));
        assert!(!shows(url(all.path().join("out.svg")), Some(&mine)));
        assert!(!shows(url(mine.join("in.svg")), None), "a README of GitHub");
        assert!(!shows(path(mine.join("in.svg")), None));
    }

    #[test]
    fn a_pipe_or_a_huge_file_is_no_picture() {
        let folder = tempfile::tempdir().expect("a folder");
        let (pipe, huge) = (folder.path().join("a.png"), folder.path().join("b.svg"));
        paths::pipe(&pipe);
        fs::write(&huge, RED).expect("writable");
        let file = fs::OpenOptions::new().write(true).open(&huge);
        // It has no blocks on the disk.
        file.and_then(|file| file.set_len(LARGEST + 1))
            .expect("it grows");
        let (desk, icons, _) = icons(&folder.path().join("cache"));
        for path in [pipe, huge] {
            let photo = Want::Photo(path.to_string_lossy().into_owned());
            for want in [photo, Want::File(path)] {
                icons.get(std::slice::from_ref(&want), 32);
                let (send, done) = std::sync::mpsc::channel();
                let desk = Arc::clone(&desk);
                std::thread::spawn(move || {
                    desk.work();
                    send.send(())
                });
                let done = done.recv_timeout(Duration::from_secs(20));
                done.unwrap_or_else(|_| panic!("{want:?} ends"));
                assert_eq!(icons.get(&[want], 32), None);
            }
        }
    }

    #[test]
    fn the_memory_for_pictures_has_an_end() {
        let folder = tempfile::tempdir().expect("a folder");
        let (_, icons, _) = icons(folder.path());
        let want = |n: usize| Want::App(n.to_string());
        let one = Picture {
            width: 512,
            height: 512,
            rgba: vec![0; 512 * 512 * 4],
            shade: Shade::Any,
        };
        let room = MOST_BYTES / one.rgba.len();
        for n in 0..room + 10 {
            icons.learn(want(n), 512, Some(one.clone()));
            // Someone looks at the first one all the time.
            assert!(icons.get(&[want(0)], 512).is_some(), "{n}");
        }
        let known = icons.known();
        assert_eq!((known.all.len(), known.bytes), (room, MOST_BYTES));
        assert!(!known.all.contains_key(&want(1)));
        assert!(known.all.contains_key(&want(room + 9)));
    }
}
