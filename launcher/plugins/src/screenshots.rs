//! The screenshots and screen recordings of the user, the newest first.
//!
//! macOS names them in the language of the user and marks each file, so the
//! mark says what is one. Spotlight is not asked: it can be off.

// spec: docs/specs/screenshots.md

use crate::{
    awake::Awake,
    paths,
    picture_text::{self, Texts, Wanted},
    tools::{hands, shelf, unknown},
};
use navgator_core::{
    item::{Icon, Item, ItemId, Tier},
    plugin::{
        self, Action, Base, Batch, Effect, Hand, Info, Kind, Plugin, Scan, Sink, Step, Values,
    },
    problem::Problem,
    sync::Held,
};
use navgator_product::flag;
use objc2::{rc::autoreleasepool, AnyThread};
use objc2_foundation::{NSString, NSUserDefaults};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    ffi::{CStr, CString},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

const ID: &str = "screenshots";
const SHELF: &str = "screenshots:all";
const SHOT: &str = "screenshot";
const RECORDING: &str = "recording";
/// An older one is found by its name, as every file.
const MOST: usize = 200;
/// While the panel shows. It is a question for the date of one folder.
const BEAT: Duration = Duration::from_secs(1);
/// macOS writes a file and its marks in several steps.
const SETTLE: Duration = Duration::from_secs(3);
/// On each picture.
const IS_SHOT: &CStr = c"com.apple.metadata:kMDItemIsScreenCapture";
/// On pictures and recordings: a window, a part or all of a screen.
const HOW: &CStr = c"com.apple.metadata:kMDItemScreenCaptureType";

#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    #[schemars(title = "Find screenshots by the text in them (OCR)")]
    text: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { text: true }
    }
}

pub struct Screenshots {
    /// Of the last scan. `None` when it failed.
    last: Arc<Mutex<Option<Vec<Item>>>>,
    awake: Awake,
    settings: Mutex<Settings>,
    texts: Arc<Texts>,
}

impl Screenshots {
    /// `user` is the folder for what is private.
    pub fn new(user: &Path) -> Self {
        Self {
            last: Arc::default(),
            awake: Awake::default(),
            settings: Mutex::default(),
            texts: Texts::new(user.join(ID)),
        }
    }

    /// Give each picture its words, and have the others read.
    fn with_text(&self, mut items: Vec<Item>) -> Vec<Item> {
        if !self.settings.held().text {
            return items;
        }
        let mut wanted = Vec::new();
        for item in items.iter_mut().filter(|item| item.kind == SHOT) {
            let (Some(path), key) = (&item.path, key(item)) else { continue };
            item.inside = self.texts.get(&key);
            wanted.push(Wanted { key, path: PathBuf::from(path) });
        }
        self.texts.want(wanted);
        items
    }
}

/// Another one as soon as something else can be in the picture.
fn key(item: &Item) -> String {
    let mut hash = DefaultHasher::new();
    (&item.path, item.changed, item.created, item.fact("size")).hash(&mut hash);
    format!("{:016x}", hash.finish())
}

/// Where macOS puts them: the folder that the user chose, else the Desktop.
fn place() -> PathBuf {
    let own = autoreleasepool(|_| {
        let name = NSString::from_str("com.apple.screencapture");
        let settings = NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&name))?;
        settings.stringForKey(&NSString::from_str("location")).map(|text| text.to_string())
    });
    let own = own.and_then(|text| paths::full(&text)).filter(|path| path.is_dir());
    own.unwrap_or_else(|| paths::home().join("Desktop"))
}

fn mark(path: &Path, name: &CStr) -> Option<Vec<u8>> {
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut bytes = vec![0_u8; 256];
    // SAFETY: both texts end with a zero, and it writes no more than there is
    // room for.
    let size = unsafe {
        libc::getxattr(path.as_ptr(), name.as_ptr(), bytes.as_mut_ptr().cast(), bytes.len(), 0, 0)
    };
    bytes.truncate(usize::try_from(size).ok()?);
    Some(bytes)
}

fn is_shot(path: &Path) -> bool {
    // A property list with the one value "true".
    mark(path, IS_SHOT).is_some_and(|value| value.starts_with(b"bplist00\x09"))
        || mark(path, HOW).is_some()
}

fn ending(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn item(path: &Path) -> Option<Item> {
    let name = path.file_name()?.to_string_lossy();
    // One that macOS still writes has a dot.
    if name.starts_with('.') || !is_shot(path) {
        return None;
    }
    let about = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
    let end = ending(path);
    let (word, what, words) = match end.as_str() {
        "mov" | "mp4" => (RECORDING, "recording", "screen recording"),
        _ => (SHOT, "picture", "screenshot"),
    };
    let place = path.to_string_lossy().into_owned();
    let mut item = Item::new(ItemId::path(&place), word, name);
    item.icon = Some(Icon::File(place.clone()));
    item.path = Some(place);
    item.flags.insert(flag::FILE.to_string());
    item.changed = Some(about.mtime());
    item.created = about.created().ok().and_then(|time| {
        let time = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        i64::try_from(time.as_secs()).ok()
    });
    // After the apps and repos with such a name, before the other files.
    item.tier = Tier::Mine;
    // As the other files have it, so that a row looks the same with both sources.
    item.prefix = path.parent().and_then(Path::file_name).map(|name| {
        let name = name.to_string_lossy();
        format!("{name}/")
    });
    item.about = Some(format!("in {}", path.parent().map(paths::show).unwrap_or_default()));
    let size = about.len().to_string();
    for (key, value) in [("ext", &*end), ("what", what), ("holds", words), ("size", &size)] {
        item.add_fact(key, value);
    }
    Some(item)
}

/// The newest ones in this folder.
fn look(folder: &Path) -> io::Result<Vec<Item>> {
    let entries = paths::entries(folder)?;
    let mut items = entries.iter().filter_map(|entry| item(&entry.path())).collect::<Vec<_>>();
    items.sort_by(|a, b| (Reverse(a.changed), &a.id).cmp(&(Reverse(b.changed), &b.id)));
    items.truncate(MOST);
    Ok(items)
}

/// Whether the list is wrong by now. Between two looks at all files, the date
/// of the folder says whether one came or went.
#[derive(Default)]
struct Eye {
    folder: PathBuf,
    changed: Option<SystemTime>,
}

impl Eye {
    fn differs(&mut self, folder: PathBuf, first: bool, last: &Mutex<Option<Vec<Item>>>) -> bool {
        let changed = fs::metadata(&folder).and_then(|about| about.modified()).ok();
        let settles = changed.is_some_and(|time| time.elapsed().is_ok_and(|age| age < SETTLE));
        let same = self.folder == folder && self.changed == changed;
        (self.folder, self.changed) = (folder, changed);
        if same && !first && !settles {
            return false;
        }
        look(&self.folder).is_ok_and(|now| last.held().as_ref() != Some(&now))
    }
}

impl Plugin for Screenshots {
    fn info(&self) -> Info {
        let mut settings = json!(schemars::schema_for!(Settings));
        let which = "each of the last 200 screenshots";
        picture_text::explain(&mut settings, self.texts.folder(), which);
        let info = Info::new(ID, "Screenshots", Icon::glyph("\u{f030}"))
            .about("Your last screenshots and screen recordings, to see and paste (files that macOS marks with kMDItemIsScreenCapture)")
            .brings([
                Kind::new(SHOT, "Screenshot", "\u{f030}").itself(),
                Kind::new(RECORDING, "Screen recording", "\u{f03d}").itself(),
            ]);
        Info { settings: Some(settings), ..info }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = plugin::settings::<Settings>(ID, settings)?;
        if !settings.text {
            self.texts.forget();
        }
        *self.settings.held() = settings;
        Ok(())
    }

    fn follow(&self, base: Base) {
        self.texts.follow("navgator-text", base.clone());
        let (last, mut eye) = (Arc::clone(&self.last), Eye::default());
        let differs = move |first| eye.differs(place(), first, &last);
        self.awake.follow("navgator-screenshots", base, Some(BEAT), differs);
    }

    fn shown(&self) {
        self.awake.shown();
        self.texts.ring();
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let folder = place();
        let found = look(&folder);
        *self.last.held() = found.as_ref().ok().cloned();
        let found = found.map_err(|error| {
            Problem::new(format!("Cannot look into {}", paths::show(&folder))).because(error)
        });
        sink.list(found.map(|items| {
            let about = format!("In {}", paths::show(&folder));
            shelf(SHELF, "Screenshots", Icon::glyph("\u{f030}"), about, self.with_text(items))
        }));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if ![SHOT, RECORDING].contains(&item.kind.as_str()) {
            return Vec::new();
        }
        let mut actions = hands(1000).to_vec();
        // Only a PNG file goes to the clipboard as a picture.
        if item.fact("ext") == Some("png") {
            let label = "Paste the picture without its file";
            actions.push(Action::new("picture", label, "\u{f03e}").rank(990));
        }
        if item.kind == SHOT {
            actions.push(picture_text::copy_action(985));
        }
        actions.push(Action::new("open", "Open", "\u{f08e}").rank(980));
        actions
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let path = item.and_then(|item| item.path.clone()).ok_or_else(unknown);
        let there = path.and_then(|path| match Path::new(&path).exists() {
            true => Ok(path),
            false => Err(Problem::new("It is not there any more").because(path)),
        });
        if action == picture_text::COPY {
            let text = there.and_then(|path| picture_text::copy(path.as_ref(), &sink.cancel));
            return sink.finish(text);
        }
        let effect = there.and_then(|path| match action {
            "paste" | "copy" => {
                Ok(Effect::Hand { what: Hand::Files(vec![path]), paste: action == "paste" })
            }
            "picture" => Ok(Effect::Hand { what: Hand::Picture(path), paste: true }),
            "open" => Ok(Effect::launch("/usr/bin/open", [path])),
            _ => Err(unknown()),
        });
        sink.finish(effect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{acts, runs};
    use navgator_core::{
        catalog,
        list::{Ask, Row, View},
    };
    use navgator_product::kind;

    const TRUE: &[u8] = b"bplist00\x09\x08";

    /// A file from so many seconds ago, with a mark.
    fn put(folder: &Path, name: &str, ago: u64, mark: &CStr, value: &[u8]) -> PathBuf {
        let path = folder.join(name);
        let file = fs::File::create(&path).expect("a file");
        let place = CString::new(path.as_os_str().as_bytes()).expect("no zero");
        // SAFETY: both texts end with a zero, and the value has this length.
        let done = unsafe {
            libc::setxattr(place.as_ptr(), mark.as_ptr(), value.as_ptr().cast(), value.len(), 0, 0)
        };
        assert_eq!(done, 0, "{}", io::Error::last_os_error());
        file.set_modified(SystemTime::now() - Duration::from_secs(ago)).expect("a date");
        path
    }

    // spec: docs/specs/screenshots.md#1,2,3,4,6,7
    #[test]
    fn the_mark_says_what_is_one_and_a_new_one_is_noticed() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path();
        let last = Mutex::new(Some(Vec::new()));
        let mut eye = Eye::default();
        let mut differs = |first| eye.differs(root.to_path_buf(), first, &last);
        assert!(!differs(true), "nothing is there");
        for (name, mark, value) in [
            ("Screenshot of a friend.png", c"reef", TRUE),
            ("no-shot.png", IS_SHOT, b"bplist00\x08\x08"),
            (".Screenshot-half.png", IS_SHOT, TRUE),
        ] {
            put(root, name, 1, mark, value);
        }
        assert!(!differs(false), "none of them is a screenshot");
        put(root, "Bildschirmfoto.png", 900, IS_SHOT, TRUE);
        let newest = put(root, "tide.jpg", 10, IS_SHOT, TRUE);
        put(root, "lantern.mov", 30, HOW, b"bplist00");
        fs::create_dir(root.join("reef")).expect("a folder");
        assert!(differs(false));
        let items = look(root).expect("readable");
        *last.held() = Some(items.clone());
        assert!(!differs(true), "the list has them");
        fs::remove_file(newest).expect("gone");
        assert!(differs(false));
        assert!(look(&root.join("missing")).expect("no folder, nothing in it").is_empty());

        // One of them was only copied, and another source has a file too.
        let clip = |id: &str, what: &str| {
            let mut clip = Item::new(ItemId::new(id), kind::CLIP, id);
            clip.changed = Some(paths::now() - 100);
            clip.add_fact("what", what);
            clip
        };
        let clips =
            shelf("clips", "clips", None, "", [clip("copied", "picture"), clip("x", "text")]);
        let mut file = Item::new(items[0].id.clone(), kind::FILE, "tide.jpg");
        file.tier = Tier::Ours;
        let shots = shelf(SHELF, "shots", None, "", items);
        let all = clips.iter().map(|item| ("clipboard", item)).chain([("finder", &file)]);
        let all = all.chain(shots.iter().map(|item| (ID, item)));
        let catalog = catalog::build(all, &Default::default(), &[], paths::now());
        for (text, wanted) in [
            ("in:screenshots kind:screenshot", "tide.jpg Bildschirmfoto.png"),
            ("in:screenshots kind:recording", "lantern.mov"),
            ("in:finder", "tide.jpg"),
            ("in:screenshots screenshot", "tide.jpg Bildschirmfoto.png"),
            ("in:screenshots|clipboard what:picture", "tide.jpg copied Bildschirmfoto.png"),
        ] {
            let ask = Ask { text: text.to_string(), now: paths::now(), ..Ask::default() };
            let rows = View::of(&catalog, &ask).rows.into_iter().map(|row| match row {
                Row::Item(row) => catalog.entries[row.entry].item.name.as_str(),
                other => panic!("{other:?}"),
            });
            assert_eq!(rows.collect::<Vec<_>>().join(" "), wanted, "{text}");
        }
    }

    // spec: docs/specs/screenshots.md#5,8,9
    #[test]
    fn enter_pastes_and_the_text_is_kept_until_the_user_does_not_want_it() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = put(folder.path(), "tide.png", 1, IS_SHOT, TRUE);
        let file = path.to_string_lossy().into_owned();
        let shot = item(&path).expect("a screenshot");
        let film = item(&put(folder.path(), "reef.mov", 1, HOW, b"bplist00")).expect("a film");
        let plugin = Screenshots::new(folder.path());
        assert_eq!(acts(&plugin, &film), "paste copy open");
        assert_eq!(acts(&plugin, &shot), "paste copy picture copy-text open");
        let hand = |what, paste| Effect::Hand { what, paste };
        for (id, effect) in [
            ("paste", hand(Hand::Files(vec![file.clone()]), true)),
            ("copy", hand(Hand::Files(vec![file.clone()]), false)),
            ("picture", hand(Hand::Picture(file.clone()), true)),
            ("open", Effect::launch("/usr/bin/open", [file])),
        ] {
            assert_eq!(runs(&plugin, Some(&shot), id).expect("it works").then, Some(effect));
        }
        fs::remove_file(&path).expect("gone");
        assert!(runs(&plugin, Some(&shot), "paste").is_err());

        let own = folder.path().join(ID);
        fs::create_dir(&own).expect("a folder");
        for item in [&shot, &film] {
            fs::write(own.join(format!("{}.txt", key(item))), "a lantern").expect("written");
        }
        let words = || {
            let items = plugin.with_text(vec![shot.clone(), film.clone()]).into_iter();
            items.map(|item| item.inside.map(|one| one.text().to_string())).collect::<Vec<_>>()
        };
        plugin.configure(&Value::Null).expect("valid");
        assert_eq!(words(), [Some("a lantern".to_string()), None], "nobody reads a film");
        plugin.configure(&json!({ "text": false })).expect("valid");
        assert_eq!((words(), fs::read_dir(own).expect("a folder").count()), (vec![None, None], 0));
    }
}
