//! The screenshots and screen recordings of the user, the newest first.
//!
//! macOS names them in the language of the user and marks each file, so the
//! mark says what is one. Spotlight is not asked: it can be off.

// spec: docs/specs/screenshots.md

use crate::{
    awake::Awake,
    paths,
    picture_text::{self, Texts, Wanted},
    tools::{hands, plain, unknown},
};
use navgator_core::{
    item::{Icon, Item, ItemId, Tier},
    plugin::{
        Action, Batch, Effect, Hand, Info, Kind, News, Outcome, Plugin, Scan, Sink, Step, Values,
    },
    problem::Problem,
    sync::Held,
};
use navgator_product::{flag, kind};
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
    item.parent = Some(ItemId::new(SHELF));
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
    let facts = [("ext", end.as_str()), ("what", what), ("holds", words), ("size", &size)];
    item.facts.extend(facts.map(|(key, value)| (key.to_string(), value.to_string())));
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
        picture_text::explain(
            &mut settings,
            self.texts.folder(),
            "each of the last 200 screenshots",
        );
        Info {
            id: ID.to_string(),
            name: "Screenshots".to_string(),
            about: "Your last screenshots and screen recordings, to see and paste (files that macOS marks with kMDItemIsScreenCapture)".to_string(),
            icon: Icon::glyph("\u{f030}"),
            source: plain(),
            settings: Some(settings),
            kinds: vec![
                Kind::new(SHOT, "Screenshot", "\u{f030}").itself(),
                Kind::new(RECORDING, "Screen recording", "\u{f03d}").itself(),
            ],
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = serde_json::from_value::<Option<Settings>>(settings.clone())
            .map_err(|error| Problem::new("[plugins.screenshots] is wrong").because(error))?
            .unwrap_or_default();
        if !settings.text {
            self.texts.forget();
        }
        *self.settings.held() = settings;
        Ok(())
    }

    fn follow(&self, news: News) {
        self.texts.follow("navgator-text", news.clone());
        let (last, mut eye) = (Arc::clone(&self.last), Eye::default());
        let differs = move |first| eye.differs(place(), first, &last);
        self.awake.follow("navgator-screenshots", news, Some(BEAT), differs);
    }

    fn shown(&self) {
        self.awake.shown();
        self.texts.ring();
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let folder = place();
        let found = look(&folder);
        *self.last.held() = found.as_ref().ok().cloned();
        let found = found.map_err(|error| {
            Problem::new(format!("Cannot look into {}", paths::show(&folder))).because(error)
        });
        sink.done(found.map(|items| {
            let mut shelf = Item::new(ItemId::new(SHELF), kind::SHELF, "Screenshots");
            shelf.icon = Icon::glyph("\u{f030}");
            shelf.about = Some(format!("In {}", paths::show(&folder)));
            let items = self.with_text(items);
            sink.put(Batch::Put(std::iter::once(shelf).chain(items).collect()));
            sink.put(Batch::Complete);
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
            "open" => Ok(Effect::Launch {
                program: "/usr/bin/open".to_string(),
                args: vec![path],
                folder: None,
            }),
            _ => Err(unknown()),
        });
        sink.finish(effect.map(|effect| Outcome::default().then(effect)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{
        catalog,
        list::{Ask, Row, View},
    };
    use std::fs::File;

    const TRUE: &[u8] = b"bplist00\x09\x08";
    const FALSE: &[u8] = b"bplist00\x08\x08";

    fn write_mark(path: &Path, name: &CStr, value: &[u8]) {
        let path = CString::new(path.as_os_str().as_bytes()).expect("no zero");
        // SAFETY: both texts end with a zero, and the value has this length.
        let done = unsafe {
            libc::setxattr(path.as_ptr(), name.as_ptr(), value.as_ptr().cast(), value.len(), 0, 0)
        };
        assert_eq!(done, 0, "{}", io::Error::last_os_error());
    }

    /// A file from so many seconds ago, with a mark.
    fn put(folder: &Path, name: &str, ago: u64, mark: Option<(&CStr, &[u8])>) -> PathBuf {
        let path = folder.join(name);
        let file = File::create(&path).expect("a file");
        if let Some((name, value)) = mark {
            write_mark(&path, name, value);
        }
        file.set_modified(SystemTime::now() - Duration::from_secs(ago)).expect("a date");
        path
    }

    fn names(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.name.as_str()).collect()
    }

    // spec: docs/specs/screenshots.md#1,2,3
    #[test]
    fn the_mark_says_what_is_one_and_the_newest_comes_first() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path();
        put(root, "Bildschirmfoto.png", 60, Some((IS_SHOT, TRUE)));
        put(root, "tide.jpg", 10, Some((IS_SHOT, TRUE)));
        put(root, "lantern.mov", 30, Some((HOW, b"bplist00")));
        put(root, "Screenshot of a friend.png", 5, None);
        put(root, "no-shot.png", 5, Some((IS_SHOT, FALSE)));
        put(root, ".Screenshot-half.png", 1, Some((IS_SHOT, TRUE)));
        fs::create_dir(root.join("reef")).expect("a folder");
        let items = look(root).expect("readable");
        assert_eq!(names(&items), ["tide.jpg", "lantern.mov", "Bildschirmfoto.png"]);
        assert_eq!([&items[0].kind, &items[1].kind], [SHOT, RECORDING]);
        assert_eq!(items[2].fact("holds"), Some("screenshot"), "found in every language");
        assert!(look(&root.join("missing")).expect("no folder, nothing in it").is_empty());
    }

    // spec: docs/specs/screenshots.md#4
    #[test]
    fn a_new_one_is_noticed_and_nothing_else() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().to_path_buf();
        let last = Mutex::new(Some(Vec::new()));
        let mut eye = Eye::default();
        assert!(!eye.differs(root.clone(), true, &last), "nothing is there");
        put(&root, "ferry.txt", 1, None);
        assert!(!eye.differs(root.clone(), false, &last), "not a screenshot");
        let path = put(&root, "tide.png", 1, Some((IS_SHOT, TRUE)));
        assert!(eye.differs(root.clone(), false, &last));
        *last.held() = Some(look(&root).expect("readable"));
        assert!(!eye.differs(root.clone(), true, &last), "the list has it");
        fs::remove_file(path).expect("gone");
        assert!(eye.differs(root, false, &last));
    }

    // spec: docs/specs/screenshots.md#5
    #[test]
    fn enter_pastes_and_the_others_copy_and_open() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = put(folder.path(), "tide.png", 1, Some((IS_SHOT, TRUE)));
        let file = path.to_string_lossy().into_owned();
        let shot = item(&path).expect("a screenshot");
        let plugin = Screenshots::new(&folder.path().join("user"));
        let effect = |id: &str| {
            let (send, steps) = std::sync::mpsc::channel();
            let sink = Sink::new(Default::default(), move |event| {
                send.send(event).expect("the test waits");
            });
            plugin.run(Some(&shot), id, &Values::new(), sink);
            match steps.recv().expect("an answer") {
                navgator_core::plugin::Event::Item(Step::Finished(done)) => done.then,
                _ => None,
            }
        };
        let ids = plugin.actions(&shot).into_iter().map(|action| action.id).collect::<Vec<_>>();
        assert_eq!(ids, ["paste", "copy", "picture", "copy-text", "open"]);
        let files = |paste| Some(Effect::Hand { what: Hand::Files(vec![file.clone()]), paste });
        assert_eq!(effect("paste"), files(true));
        assert_eq!(effect("copy"), files(false));
        let picture = Effect::Hand { what: Hand::Picture(file.clone()), paste: true };
        assert_eq!(effect("picture"), Some(picture));
        assert!(matches!(effect("open"), Some(Effect::Launch { args, .. }) if args == [file]));
        fs::remove_file(&path).expect("gone");
        assert_eq!(effect("paste"), None, "it is gone");
        let film = put(folder.path(), "reef.mov", 1, Some((HOW, b"bplist00")));
        let film = plugin.actions(&item(&film).expect("a recording"));
        assert!(film.iter().all(|one| !["picture", picture_text::COPY].contains(&one.id.as_str())));
    }

    // spec: docs/specs/screenshots.md#7
    #[test]
    fn a_file_that_another_source_has_too_stays_a_screenshot() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = put(folder.path(), "tide.png", 1, Some((IS_SHOT, TRUE)));
        let shot = item(&path).expect("a screenshot");
        let mut file = Item::new(shot.id.clone(), kind::FILE, "tide.png");
        file.tier = Tier::Ours;
        let all = [("finder", &file), (ID, &shot)];
        let catalog = catalog::build(all, &Default::default(), &[], 0);
        let [entry] = &catalog.entries[..] else { panic!("one item") };
        assert_eq!((entry.item.kind.as_str(), entry.item.sources.len()), (SHOT, 2));
    }

    // spec: docs/specs/screenshots.md#8,9
    #[test]
    fn the_text_is_kept_until_the_user_does_not_want_it() {
        let folder = tempfile::tempdir().expect("a folder");
        let shot = item(&put(folder.path(), "tide.png", 1, Some((IS_SHOT, TRUE)))).expect("one");
        let film = item(&put(folder.path(), "reef.mov", 1, Some((HOW, b"bplist00")))).expect("one");
        let plugin = Screenshots::new(folder.path());
        plugin.configure(&Value::Null).expect("valid");
        let own = folder.path().join(ID);
        fs::create_dir(&own).expect("a folder");
        for item in [&shot, &film] {
            fs::write(own.join(format!("{}.txt", key(item))), "a lantern").expect("written");
        }
        let items = plugin.with_text(vec![shot.clone(), film]);
        assert_eq!(items[0].inside.as_ref().expect("its words").text(), "a lantern");
        assert_eq!(items[1].inside, None, "nobody reads a film");
        plugin.configure(&json!({ "text": false })).expect("valid");
        assert_eq!(fs::read_dir(own).expect("a folder").count(), 0);
        assert_eq!(plugin.with_text(vec![shot])[0].inside, None);
    }

    // spec: docs/specs/screenshots.md#6
    #[test]
    fn one_search_can_also_have_the_pictures_that_were_only_copied() {
        let folder = tempfile::tempdir().expect("a folder");
        let shot = |name, ago| {
            let path = put(folder.path(), name, ago, Some((IS_SHOT, TRUE)));
            item(&path).expect("a screenshot")
        };
        let (new, old) = (shot("new.png", 10), shot("old.png", 1_000));
        let shelf = |id| Item::new(ItemId::new(id), kind::SHELF, id);
        let clip = |id: &str, what: &str| {
            let mut clip = Item::new(ItemId::new(id), kind::CLIP, id);
            clip.parent = Some(ItemId::new("clips"));
            clip.changed = Some(paths::now() - 100);
            clip.facts.insert("what".to_string(), what.to_string());
            clip
        };
        let clips = [shelf("clips"), clip("copied", "picture"), clip("words", "text")];
        let shots = [shelf(SHELF), old, new];
        let all = clips.iter().map(|item| ("clipboard", item));
        let all = all.chain(shots.iter().map(|item| (ID, item)));
        let catalog = catalog::build(all, &Default::default(), &[], paths::now());
        let list = |text: &str| {
            let ask = Ask { text: text.to_string(), now: paths::now(), ..Ask::default() };
            let rows = View::of(&catalog, &ask).rows.into_iter().map(|row| match row {
                Row::Item(row) => catalog.entries[row.entry].item.name.clone(),
                other => panic!("{other:?}"),
            });
            rows.collect::<Vec<_>>()
        };
        assert_eq!(list("in:screenshots"), ["new.png", "old.png"]);
        let both = list("in:screenshots|clipboard what:picture");
        assert_eq!(both, ["new.png", "copied", "old.png"]);
    }
}
