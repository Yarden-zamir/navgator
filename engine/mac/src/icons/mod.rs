//! Pictures for items, actions and tabs: the logo in a project, the favicon of
//! a site, an avatar, the icon of an app.
//!
//! [`Icons::get`] is for drawing code: it answers from memory and starts the
//! slow part in the background. The cache folder keeps each picture at the size
//! in which it shows.

// spec: docs/specs/look.md

mod fetch;
mod picture;
mod project;

pub use picture::{Picture, Shade};

use crate::{address, bundles, paths};
use fetch::Miss;
use navgator_core::{
    item::{kind, Icon, Item},
    sync::Held,
    world::World,
};
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSString;
use picture::Drawn;
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap, HashMap},
    ffi::OsStr,
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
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
            Icon::File(path) => Some(Self::File(bundles::full_path(path))),
            Icon::App(app) => Some(Self::App(app.clone())),
        }
    }

    /// What can stand for an item, best first. An item with a glyph of its own
    /// has none.
    pub fn item(item: &Item) -> Vec<Self> {
        let own = item.icon.as_ref().and_then(Self::icon);
        // An avatar shows who made it, which is less than its own logo.
        let is_avatar = matches!(&item.icon, Some(Icon::Url(url))
            if address::web(url).is_some_and(|url| fetch::is_avatar(&url)));
        if item.icon.is_some() && !is_avatar {
            return own.into_iter().collect();
        }
        let mut wants = Vec::new();
        if item.kind != kind::GROUP && !item.is_file() {
            wants.extend(item.path.as_ref().map(|path| Self::Project(path.into())));
            // Asking a site tells it who we are, so only ask trusted ones.
            let site = item.site.as_ref().filter(|site| site.trusted);
            wants.extend(site.map(|site| Self::Favicon(site.url.clone())));
        }
        wants.extend(own);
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

impl Known {
    fn picture(&self) -> Option<&Arc<Picture>> {
        match self {
            Self::Here { picture, .. } => Some(picture),
            _ => None,
        }
    }

    fn bytes(&self) -> usize {
        self.picture().map_or(0, |picture| picture.rgba.len())
    }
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
        self.bytes += known.bytes();
        self.all.entry(want).or_default().insert(px, known);
        while self.bytes > MOST_BYTES {
            let Some((want, px)) = self.oldest() else { return };
            self.remove(&want, px);
        }
    }

    fn remove(&mut self, want: &Want, px: u32) {
        let Some(sizes) = self.all.get_mut(want) else { return };
        self.bytes -= sizes.remove(&px).map_or(0, |known| known.bytes());
        if sizes.is_empty() {
            self.all.remove(want);
        }
    }

    fn oldest(&self) -> Option<(Want, u32)> {
        let all = self.all.iter().flat_map(|(want, sizes)| {
            sizes.iter().filter_map(move |(px, known)| match known {
                Known::Here { used, .. } => Some((*used, want, *px)),
                _ => None,
            })
        });
        let (_, want, px) = all.min_by_key(|(used, ..)| *used)?;
        Some((want.clone(), px))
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
    /// `cache` is the cache folder. `news` runs on a worker thread
    /// each time that a new picture is there.
    pub fn new(
        world: Arc<dyn World>,
        cache: &Path,
        news: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        let folder = cache.join("drawn");
        // Older versions also kept small copies of the files of the user, under
        // names that do not tell which.
        let (own, before) = (folder.clone(), cache.join("icons"));
        let work = move || {
            // Without it, there is nothing to forget.
            let _ = fs::remove_dir_all(before);
            forget_old(&own);
        };
        world.spawn(false, Box::new(work));
        Arc::new(Self { world, folder, known: Mutex::default(), news: Box::new(news) })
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
        let mut known = self.known.held();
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
            let other = sizes.values().find_map(Known::picture).cloned();
            // Do not show the second best for the blink until this one is here.
            if other.is_some() || want.is_near() {
                found = other.map(|picture| (at, picture));
                break;
            }
        }
        drop(known);
        for want in start {
            let icons = Arc::clone(self);
            self.world.spawn(false, Box::new(move || icons.load(want, px)));
        }
        found
    }

    /// The caller keeps the picture itself from now on. The next question reads
    /// it from the disk.
    pub fn release(&self, want: &Want, px: u32) {
        self.known.held().remove(want, px);
    }

    /// Look again for everything that had no picture.
    pub fn retry(&self) {
        for sizes in self.known.held().all.values_mut() {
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
        let mut memory = self.known.held();
        let known = match picture {
            Some(picture) => Known::Here { picture: Arc::new(picture), used: memory.turn },
            None => Known::Missing(self.world.now()),
        };
        memory.put(want, px, known);
        drop(memory);
        // A miss is news too: the next best can show now.
        (self.news)();
    }

    fn make(&self, want: &Want, px: u32) -> Option<Picture> {
        match want {
            Want::File(path) => match is_picture(path.extension()?) {
                true => shown(path, px, picture::from_bytes),
                false => system_icon(path, px).map(|drawn| drawn.picture),
            },
            Want::Project(path) => {
                let logo = project::find(path)?;
                self.once(&logo, px, || {
                    let bytes = paths::read(&logo, project::LARGEST).ok()?;
                    picture::from_bytes(&bytes, px).filter(|drawn| !drawn.is_banner)
                })
            }
            Want::App(app) => {
                let app = bundles::find(app)?;
                self.once(&app, px, || system_icon(&app, px))
            }
            Want::Url(_) | Want::Favicon(_) => self.web(want, px),
            Want::Photo(address) | Want::InText(address, _) => {
                let Some(mut path) = photo_file(address) else { return self.web(want, px) };
                if let Want::InText(_, folder) = want {
                    path = paths::inside(folder.as_ref()?, &path)?;
                }
                shown(&path, px, picture::photo)
            }
        }
    }

    /// Make the picture of a file once, and again when the file changes.
    fn once(&self, path: &Path, px: u32, make: impl Fn() -> Option<Drawn>) -> Option<Picture> {
        let about = fs::metadata(path).ok()?;
        let place = self.place(&(path, about.modified().ok(), about.len()), px);
        read(&place).or_else(|| {
            let drawn = make()?;
            write(&place, &drawn.png);
            Some(drawn.picture)
        })
    }

    fn web(&self, want: &Want, px: u32) -> Option<Picture> {
        let place = self.place(want, px);
        let had = read(&place);
        match (&had, age(&place)) {
            (Some(_), Some(age)) if age < FRESH => return had,
            // An empty file says that there is none.
            (None, Some(age)) if age < GONE => return None,
            // Show the old one while the new one loads.
            (Some(old), _) => self.learn(want.clone(), px, Some(old.clone())),
            _ => {}
        }
        let icon = |bytes: &[u8]| picture::from_bytes(bytes, px).ok_or(Miss::Gone);
        let drawn = match want {
            Want::Favicon(site) => fetch::favicon(site, px, icon),
            Want::Url(url) => fetch::picture(url, px).and_then(|bytes| icon(&bytes)),
            Want::Photo(url) | Want::InText(url, _) => {
                fetch::photo(url).and_then(|bytes| picture::photo(&bytes, px).ok_or(Miss::Gone))
            }
            Want::File(_) | Want::App(_) | Want::Project(_) => Err(Miss::Gone),
        };
        match drawn {
            Ok(drawn) => {
                write(&place, &drawn.png);
                return Some(drawn.picture);
            }
            Err(Miss::Gone) if had.is_none() => write(&place, b""),
            Err(_) => {}
        }
        // An old picture is better than none.
        had
    }

    fn place(&self, key: &impl Hash, px: u32) -> PathBuf {
        // A new Rust may hash in another way; then the cache fills again.
        let mut hash = DefaultHasher::new();
        key.hash(&mut hash);
        self.folder.join(format!("{:016x}@{px}.png", hash.finish()))
    }
}

fn system_icon(path: &Path, px: u32) -> Option<Drawn> {
    let name = NSString::from_str(path.to_str()?);
    picture::draw(&NSWorkspace::sharedWorkspace().iconForFile(&name), px)
}

/// A file of the user. It can be private, such as a copied picture, and it can
/// go. So no copy of it is kept, and the file itself is read again.
fn shown(path: &Path, px: u32, draw: impl Fn(&[u8], u32) -> Option<Drawn>) -> Option<Picture> {
    draw(&paths::read(path, LARGEST).ok()?, px).map(|drawn| drawn.picture)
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
        Err(_) => Some(bundles::full_path(address)).filter(|path| path.is_absolute()),
    }
}

/// Everything else gets the icon that Finder shows.
fn is_picture(ending: &OsStr) -> bool {
    let known = ["png", "svg", "ico", "icns", "jpg", "jpeg", "webp", "gif"];
    known.iter().any(|known| ending.eq_ignore_ascii_case(known))
}

/// A picture that cannot be kept is made again next time.
fn write(place: &Path, bytes: &[u8]) {
    let _ = paths::replace(place, bytes);
}

/// Of a file. One from the future is new.
fn age(file: &Path) -> Option<Duration> {
    let changed = fs::metadata(file).and_then(|about| about.modified()).ok()?;
    Some(changed.elapsed().unwrap_or_default())
}

fn forget_old(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if age(&entry.path()).is_some_and(|age| age > OLD) {
            // Another process may have been quicker.
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests;
