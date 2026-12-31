//! Every file of the user, found while they type. Spotlight knows the names
//! already. Where it is off, navgator keeps a list of its own.

// spec: docs/specs/files.md

mod crawl;
mod index;
mod keep;
#[cfg(test)]
mod speed;

use crate::{paths, picture_text, run, spotlight::last_used};
use navgator_core::{
    doc::{Block, Doc, Span, Tone},
    item::{Icon, Item, ItemId, Tier},
    plugin::{
        Action, Batch, Cancel, Effect, Hand, Info, News, Outcome, Plugin, Scan, Sink, Step, Tab,
        Values,
    },
    problem::Problem,
    query::{Key, Op, Query, Test},
};
use navgator_product::kind;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io::{BufRead, BufReader},
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, PoisonError,
    },
    thread,
    time::{Duration, Instant},
};

use index::Ask;
use keep::Keeper;

pub const ID: &str = "finder";
const SHELF: &str = "finder:recent";
const LOOK: &str = "look";
const HOW: &str = "how";
/// As many as anyone reads. A better word finds the others.
const SHOWN: usize = 40;
const RECENT: usize = 30;
/// The fit of a word in the middle of another one.
const WEAK: u32 = 10;
const FEW: usize = 8;
const NAMESAKES: usize = 3;
/// A word such as "report" is in many thousand names. The first ones are
/// enough to pick from, and nobody waits longer.
const MOST: usize = 4_000;
/// Of those in our own list, so many are worth a look at the disk.
const LOOKED: usize = 400;
const PATIENCE: Duration = Duration::from_millis(1_200);
/// New files land here.
const FRESH: &[&str] = &["Desktop", "Documents", "Downloads"];
/// How often to see whether the user came back.
const BEAT: Duration = Duration::from_millis(300);
/// Without the user. The longer it waits, the more there is to read at once.
const REST: Duration = Duration::from_secs(900);
/// macOS draws a picture of these, and they are no text.
const LOOKS: &[&str] = &[
    "pdf",
    "doc",
    "docx",
    "pages",
    "xls",
    "xlsx",
    "numbers",
    "ppt",
    "pptx",
    "key",
    "mov",
    "mp4",
    "m4v",
    "heic",
    "tiff",
    "tif",
    "psd",
    "ai",
    "rtf",
    "epub",
    "dmg",
    "webarchive",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Enter {
    #[default]
    Open,
    Paste,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    enter: Enter,
}

pub struct Finder {
    settings: Mutex<Settings>,
    spotlight: Arc<Spotlight>,
    pictures: PathBuf,
    /// The names of all files, for a Mac without Spotlight.
    list: Arc<Keeper>,
    /// Where they are.
    index: PathBuf,
}

/// A text inside a Spotlight query.
fn quoted(text: &str) -> String {
    let mut quoted = String::new();
    for sign in text.chars() {
        if matches!(sign, '"' | '\\' | '*' | '?' | '\'') {
            quoted.push('\\');
        }
        quoted.push(sign);
    }
    quoted
}

#[derive(Clone, Debug, PartialEq)]
struct Wanted {
    words: Vec<String>,
    /// In quotes: also inside the file.
    inside: Vec<String>,
    ends: Vec<String>,
}

impl Wanted {
    fn of(text: &str) -> Self {
        let mut wanted = Self { words: Vec::new(), inside: Vec::new(), ends: Vec::new() };
        for term in Query::parse(text).terms.into_iter().filter(|term| !term.not) {
            match term.test {
                Test::Text { text, exact: true } => wanted.inside.push(text),
                Test::Text { text, .. } => wanted.words.push(text),
                Test::Says { key, op: Op::Is, values } if key == Key::Fact("ext".to_string()) => {
                    wanted.ends.extend(values.iter().cloned());
                }
                _ => {}
            }
        }
        wanted
    }

    fn is_empty(&self) -> bool {
        self.words.is_empty() && self.inside.is_empty()
    }

    fn small(mut self) -> Self {
        for text in [&mut self.words, &mut self.inside, &mut self.ends] {
            text.iter_mut().for_each(|text| *text = text.to_lowercase());
        }
        self
    }

    fn query(&self, only_used: bool) -> String {
        let mut parts = Vec::new();
        for word in &self.words {
            parts.push(format!("kMDItemFSName == \"*{}*\"cd", quoted(word)));
        }
        for text in &self.inside {
            let text = quoted(text);
            parts.push(format!(
                "(kMDItemFSName == \"*{text}*\"cd || kMDItemTextContent == \"{text}\"cd)"
            ));
        }
        if !self.ends.is_empty() {
            let ends = self.ends.iter();
            let ends = ends.map(|end| format!("kMDItemFSName == \"*.{}\"c", quoted(end)));
            parts.push(format!("({})", ends.collect::<Vec<_>>().join(" || ")));
        }
        if only_used {
            parts.push("kMDItemLastUsedDate >= $time.iso(2001-01-01T00:00:00Z)".to_string());
        }
        parts.join(" && ")
    }
}

/// Hidden files, the insides of apps and what tools make are no answer.
fn is_dull(path: &Path) -> bool {
    let mut parts = path.strip_prefix(paths::home()).unwrap_or(path).components();
    let own = parts.next_back();
    let hidden = |part: Component| part.as_os_str().to_string_lossy().starts_with('.');
    own.is_none_or(hidden)
        || parts.any(|part| {
            let name = part.as_os_str().to_string_lossy();
            hidden(part) || crawl::is_dull(&name)
        })
}

/// The first paths that Spotlight names, until there are enough or the user
/// goes on. A program that has more to say is stopped.
fn spotlight(query: &str, cancel: &Cancel) -> Result<Vec<PathBuf>, Problem> {
    let no = |error: std::io::Error| Problem::new("Spotlight does not answer").because(error);
    let mut child = Command::new("/usr/bin/mdfind")
        .arg("-onlyin")
        .arg(paths::home())
        .arg(query)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(no)?;
    let said = child.stdout.take().expect("it has an output");
    let child = Arc::new(Mutex::new(child));
    let over = Arc::new(AtomicBool::new(false));
    // It can be silent for long, and then only its end ends the reading.
    let guard = {
        let (child, over, cancel) = (Arc::clone(&child), Arc::clone(&over), cancel.clone());
        thread::spawn(move || {
            let begin = Instant::now();
            while !over.load(Ordering::SeqCst) {
                if cancel.is_cancelled() || begin.elapsed() > PATIENCE {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            let mut child = child.lock().unwrap_or_else(PoisonError::into_inner);
            // It may have ended by itself.
            let _ = child.kill();
            let _ = child.wait();
        })
    };
    let lines = BufReader::new(said).lines().map_while(Result::ok);
    let found = lines.map(PathBuf::from).filter(|path| !is_dull(path)).take(MOST).collect();
    over.store(true, Ordering::SeqCst);
    // Nothing else can go wrong in it.
    let _ = guard.join();
    Ok(found)
}

/// How well a name fits: whole, at its start, at the start of a word, inside.
fn fit(name: &str, words: &[String]) -> u32 {
    let name = name.to_lowercase();
    let stem = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
    let fits = words.iter().map(|word| {
        let word = word.to_lowercase();
        let Some(at) = name.find(&word) else {
            return 0;
        };
        let before = name[..at].chars().next_back();
        match before {
            _ if stem == word => 40,
            None => 30,
            Some(sign) if !sign.is_alphanumeric() => 20,
            Some(_) => 10,
        }
    });
    fits.sum()
}

/// The checkout that a file belongs to, as the list knows it.
fn project(path: &Path, known: &mut HashMap<PathBuf, Option<PathBuf>>) -> Option<ItemId> {
    let folder = path.parent()?;
    let top = known.entry(folder.to_path_buf()).or_insert_with(|| {
        let home = paths::home();
        let mut above = folder.ancestors().take_while(|at| *at != home);
        above.find(|at| at.join(".git").exists()).map(Path::to_path_buf)
    });
    let top = top.as_ref()?;
    Some(ItemId::path(&top.to_string_lossy()))
}

fn item(path: &Path, used: Option<i64>, about: &fs::Metadata) -> Item {
    let place = path.to_string_lossy();
    let word = if about.is_dir() { kind::FOLDER } else { kind::FILE };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut item = Item::new(ItemId::path(&place), word, name);
    item.path = Some(place.to_string());
    item.icon = Some(Icon::File(place.to_string()));
    item.changed = Some(about.mtime());
    item.opened = used;
    // After the apps, clips and repos that fit as well.
    item.tier = Tier::Ours;
    let folder = path.parent().map(paths::show).unwrap_or_default();
    // Many files have the same name, and their folder tells them apart.
    item.prefix = folder.rsplit('/').next().map(|name| format!("{name}/"));
    item.about = Some(format!("in {folder}"));
    if let Some(end) = path.extension() {
        let end = end.to_string_lossy().to_lowercase();
        item.facts.insert("ext".to_string(), end);
    }
    item.facts.insert("size".to_string(), about.len().to_string());
    item
}

/// When it was asked, and whether macOS keeps a list of the files.
#[derive(Default)]
struct Spotlight(Mutex<Option<(Instant, bool)>>);

impl Spotlight {
    /// Asked again after a while, as the user can turn it on and off.
    fn is_on(&self, cancel: &Cancel) -> bool {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, has)) = known.filter(|(asked, _)| asked.elapsed().as_secs() < 300) {
            return has;
        }
        let has = is_spotlight_on(cancel);
        if !cancel.is_cancelled() {
            *known = Some((Instant::now(), has));
        }
        has
    }
}

fn is_spotlight_on(cancel: &Cancel) -> bool {
    let args = ["-s", "/System/Volumes/Data"].map(str::to_string);
    let said = run::output("/usr/bin/mdutil", &args, None, cancel);
    !said.is_ok_and(|said| said.contains("disabled"))
}

/// The files that fit, and which of them the user opened themselves.
fn by_spotlight(
    wanted: &Wanted,
    cancel: &Cancel,
) -> Result<(Vec<PathBuf>, HashSet<PathBuf>), Problem> {
    // What the user opened themselves comes at once, whatever else has such a
    // name.
    let used = spotlight(&wanted.query(true), cancel)?;
    let mine = used.iter().cloned().collect::<HashSet<_>>();
    let mut found = used;
    if found.len() < MOST && !cancel.is_cancelled() {
        let all = spotlight(&wanted.query(false), cancel)?;
        found.extend(all.into_iter().filter(|path| !mine.contains(path)));
    }
    Ok((found, mine))
}

/// The files whose names fit. Nobody knows what was opened, but people keep
/// their own files in a few places.
fn by_list(wanted: Wanted, list: &Keeper) -> (Vec<PathBuf>, HashSet<PathBuf>) {
    let words = [wanted.words, wanted.inside].concat();
    let ask = Ask { words: &words, ends: &wanted.ends, fit: &|name| fit(name, &words) };
    let mut found = list.search(&ask).unwrap_or_default();
    found.retain(|(path, _)| !is_dull(path));
    found.sort_by_key(|(_, fit)| std::cmp::Reverse(*fit));
    let found = found.into_iter().map(|(path, _)| path).take(LOOKED).collect::<Vec<_>>();
    let mine = found.iter().filter(|path| is_own(path)).cloned().collect();
    (found, mine)
}

/// Whether the user put it there, and not a tool or a checkout.
fn is_own(path: &Path) -> bool {
    let place = path.strip_prefix(paths::home());
    place.is_ok_and(|place| FRESH.iter().any(|name| place.starts_with(name)))
}

fn search(text: &str, list: Option<&Keeper>, cancel: &Cancel) -> Result<Vec<Item>, Problem> {
    let wanted = Wanted::of(text);
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let (found, mine) = match list {
        None => by_spotlight(&wanted, cancel)?,
        Some(list) => by_list(wanted.clone().small(), list),
    };
    let words = [&wanted.words[..], &wanted.inside[..]].concat();
    let mut ranked = found
        .into_iter()
        .filter_map(|path| {
            let about = fs::metadata(&path).ok()?;
            let name = path.file_name()?.to_string_lossy().into_owned();
            let fit = fit(&name, &words) + if mine.contains(&path) { 15 } else { 0 };
            Some((std::cmp::Reverse((fit, about.mtime())), path, about))
        })
        .collect::<Vec<_>>();
    ranked.sort_by_key(|(order, ..)| *order);
    // Each worktree of a repo has a copy of the same file. One is enough.
    let mut copies = HashMap::<(OsString, u64), usize>::new();
    let key = |path: &Path, about: &fs::Metadata| {
        let size = if about.is_dir() { 0 } else { about.len() };
        (path.file_name().unwrap_or_default().to_owned(), size)
    };
    // Of other files with one name, and of names that only have the word in the
    // middle of another one, a few are enough.
    let mut names = HashMap::<OsString, usize>::new();
    let mut weak = 0;
    ranked.retain(|(order, path, about)| {
        let count = copies.entry(key(path, about)).or_default();
        *count += 1;
        if *count > 1 {
            return false;
        }
        let same = names.entry(path.file_name().unwrap_or_default().to_owned()).or_default();
        *same += 1;
        weak += usize::from(order.0 .0 <= WEAK);
        *same <= NAMESAKES && (order.0 .0 > WEAK || weak <= FEW)
    });
    ranked.truncate(SHOWN);
    let paths = ranked.iter().map(|(_, path, _)| path.clone());
    let times = match list {
        None => last_used(&paths.collect::<Vec<_>>(), cancel),
        Some(_) => vec![None; ranked.len()],
    };
    let mut known = HashMap::new();
    let items = ranked.iter().zip(times).map(|((_, path, about), used)| {
        let mut item = item(path, used, about);
        item.parent = project(path, &mut known);
        let more = copies[&key(path, about)] - 1;
        if more > 0 {
            let text = item.about.take().unwrap_or_default();
            item.about = Some(format!("{text}, and {more} more like it"));
        }
        // The words are in the file and not in its name, so say it here, or
        // the list would think that it does not fit.
        let name = item.name.to_lowercase();
        let inside = wanted.inside.iter();
        let inside = inside.filter(|text| !name.contains(&text.to_lowercase()));
        let inside = inside.map(String::as_str).collect::<Vec<_>>();
        if !inside.is_empty() {
            item.facts.insert("holds".to_string(), inside.join(" "));
        }
        item
    });
    Ok(items.collect())
}

/// What the user had open in the last two weeks.
fn recent(cancel: &Cancel) -> Result<Vec<Item>, Problem> {
    let query = "kMDItemLastUsedDate >= $time.now(-1209600) \
                 && kMDItemContentTypeTree != \"public.folder\" \
                 && kMDItemContentTypeTree != \"com.apple.application\"";
    let found = spotlight(query, cancel)?;
    let times = last_used(&found, cancel);
    let mut all = found.into_iter().zip(times).collect::<Vec<_>>();
    all.sort_by_key(|(_, used)| std::cmp::Reverse(*used));
    let items = all.into_iter().filter_map(|(path, used)| {
        let mut item = item(&path, used, &fs::metadata(&path).ok()?);
        item.parent = Some(ItemId::new(SHELF));
        Some(item)
    });
    Ok(items.take(RECENT).collect())
}

/// Without Spotlight nobody knows what was open, but new files have a place.
fn latest() -> Vec<Item> {
    let folders = FRESH.iter().map(|name| paths::home().join(name));
    let entries = folders.filter_map(|folder| fs::read_dir(folder).ok()).flatten().flatten();
    let files = entries.map(|entry| entry.path()).filter(|path| !is_dull(path));
    let items = files.filter_map(|path| {
        let about = fs::metadata(&path).ok().filter(fs::Metadata::is_file)?;
        let mut item = item(&path, None, &about);
        item.parent = Some(ItemId::new(SHELF));
        Some(item)
    });
    let mut items = items.collect::<Vec<_>>();
    items.sort_by_key(|item| std::cmp::Reverse(item.changed));
    items.truncate(RECENT);
    items
}

fn how(spotlight: bool) -> Doc {
    let line = |ask: &str, finds: &str| {
        vec![
            Span { text: format!("{ask:<30}"), tone: Tone::Accent, bold: true },
            Span { text: finds.to_string(), ..Span::default() },
        ]
    };
    Doc::of([
        Block::Note {
            text:
                "Just type. Files come with everything else, below the project that they belong to."
                    .to_string(),
        },
        Block::Lines {
            lines: vec![
                line("invoice", "a part of the name"),
                line("in:finder invoice", "only files"),
                line("invoice ext:pdf", "only this kind"),
                line("invoice changed:<30d", "only new ones"),
                match spotlight {
                    true => line("\"paid in full\"", "also what is in the file"),
                    false => line("\"paid in full\"", "these words together in the name"),
                },
                line("harbor invoice", "without Spotlight, one word can be a folder above"),
            ],
        },
    ])
}

fn has_look(item: &Item) -> bool {
    let end = item.facts.get("ext");
    item.is_file() && end.is_some_and(|end| LOOKS.contains(&end.as_str()))
}

impl Finder {
    /// `cache` gets the list of names and the pictures of documents.
    pub fn new(cache: &Path) -> Self {
        let index = cache.join("files.list");
        Self {
            settings: Mutex::default(),
            spotlight: Arc::default(),
            pictures: std::env::temp_dir().join("navgator-looks"),
            list: Arc::new(Keeper::new(index.clone(), &paths::home())),
            index,
        }
    }

    /// The first page of a document, as Finder shows it.
    fn look(&self, item: &Item, cancel: &Cancel) -> Result<Doc, Problem> {
        let path = PathBuf::from(item.path.as_deref().unwrap_or_default());
        let about =
            fs::metadata(&path).map_err(|error| Problem::new("The file is gone").because(error))?;
        let mut hash = DefaultHasher::new();
        (&path, about.mtime(), about.len()).hash(&mut hash);
        let folder = self.pictures.join(format!("{:016x}", hash.finish()));
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let picture = folder.join(format!("{name}.png"));
        if !picture.exists() {
            fs::create_dir_all(&folder)
                .map_err(|error| Problem::new("Cannot save the picture").because(error))?;
            let args =
                ["-t", "-s", "1400", "-o", &folder.to_string_lossy(), &path.to_string_lossy()];
            run::output("/usr/bin/qlmanage", &args.map(str::to_string), None, cancel)?;
        }
        if !picture.exists() {
            let text = "macOS has no picture of this file".to_string();
            return Ok(Doc::of([Block::Note { text }]));
        }
        let icon = Icon::File(picture.to_string_lossy().into_owned());
        Ok(Doc::of([Block::Image { icon }]))
    }
}

impl Plugin for Finder {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Files on this Mac".to_string(),
            about: format!(
                "Every file, found while you type (mdfind). With Spotlight on, quotes also look inside. Without it, navgator keeps its own index of the names ({})",
                paths::show(&self.index)
            ),
            icon: Some(Icon::App("com.apple.finder".to_string())),
            source: Some(json!({ "type": "object", "properties": {} })),
            settings: Some(json!({
                "type": "object",
                "properties": {
                    "enter": {
                        "type": "string",
                        "enum": ["open", "paste"],
                        "default": "open",
                        "description": "What Enter does with a file: open it, or paste it into the app behind the panel (⌘V, needs Accessibility).",
                    },
                },
            })),
            near: true,
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = match settings.is_null() {
            true => Settings::default(),
            false => serde_json::from_value(settings.clone()).map_err(|error| {
                Problem::new("The settings of the files have a mistake").because(error)
            })?,
        };
        *self.settings.lock().unwrap_or_else(PoisonError::into_inner) = settings;
        Ok(())
    }

    /// Without Spotlight, keep a list of the names.
    fn follow(&self, news: News) {
        let (list, spotlight) = (Arc::clone(&self.list), Arc::clone(&self.spotlight));
        let work = move || {
            let mut last: Option<Instant> = None;
            let mut before = false;
            while let Some(wanted) = news.wanted() {
                let awake = wanted && news.awake();
                let came = awake && !std::mem::replace(&mut before, awake);
                before = awake;
                let due = last.is_none_or(|last| came || last.elapsed() > REST);
                if wanted && due && !spotlight.is_on(&Cancel::default()) {
                    let first = !list.is_ready();
                    list.refresh();
                    if first {
                        news.refresh();
                    }
                    last = Some(Instant::now());
                }
                thread::sleep(BEAT);
            }
        };
        // macOS can ask the user about a folder, and this waits for them.
        let thread = thread::Builder::new().name("navgator-files".to_string());
        thread.spawn(work).expect("the system starts a thread");
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        let spotlight = self.spotlight.is_on(&sink.cancel);
        let result = match &scan.search {
            Some(text) => search(text, (!spotlight).then_some(&*self.list), &sink.cancel)
                .map(|items| sink.put(Batch::Put(items))),
            None => match spotlight {
                true => recent(&sink.cancel),
                false => Ok(latest()),
            }
            .map(|items| {
                let mut shelf = Item::new(ItemId::new(SHELF), kind::SHELF, "Recent files");
                let about = match spotlight {
                    false if !self.list.is_ready() => "Reads the names of your files, once",
                    true => "Opened in the last two weeks, in any app",
                    false => "New on the Desktop, in Documents and in Downloads",
                };
                shelf.about = Some(about.to_string());
                shelf.icon = Some(Icon::Glyph("\u{f017}".to_string()));
                sink.put(Batch::Put(std::iter::once(shelf).chain(items).collect()));
                sink.put(Batch::Complete);
            }),
        };
        sink.done(result);
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        if item.id.as_str() == SHELF {
            return vec![Tab {
                id: HOW.to_string(),
                title: "How to find".to_string(),
                icon: Some(Icon::Glyph("\u{f002}".to_string())),
                rank: 60,
                ..Tab::default()
            }];
        }
        let tab = has_look(item).then(|| Tab {
            id: LOOK.to_string(),
            title: "Look".to_string(),
            icon: Some(Icon::Glyph("\u{f06e}".to_string())),
            // Before the text, which such a file does not have.
            rank: 60,
            ..Tab::default()
        });
        tab.into_iter().collect()
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        if tab == HOW {
            sink.put(how(self.spotlight.is_on(&sink.cancel)));
            return sink.done(Ok(()));
        }
        let doc = self.look(item, &sink.cancel);
        sink.done(doc.map(|doc| sink.put(doc)));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.kind != kind::FILE || item.path.is_none() {
            return Vec::new();
        }
        let enter = self.settings.lock().unwrap_or_else(PoisonError::into_inner).enter;
        let ranked = |rank: i32, id: &str, label: &str, sign: &str| Action {
            rank,
            ..Action::new(id, label, sign)
        };
        // An editor stays first for a text, unless the user wants to paste.
        let (open, paste) = match enter {
            Enter::Paste => (1_090, 1_100),
            Enter::Open if has_look(item) => (1_100, 1_090),
            Enter::Open => (890, 880),
        };
        let mut actions = vec![
            ranked(open, "open", "Open", "\u{f08e}"),
            ranked(paste, "paste", "Paste the file", "\u{f0ea}"),
            ranked(870, "copy", "Copy the file", "\u{f0c5}"),
        ];
        if item.path.as_deref().is_some_and(|path| picture_text::is_picture(path.as_ref())) {
            actions.push(picture_text::copy_action(860));
        }
        actions
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let Some(path) = item.and_then(|item| item.path.clone()) else {
            return sink.done(Err(Problem::new("There is no file")));
        };
        if !Path::new(&path).exists() {
            return sink.done(Err(Problem::new("The file is gone").because(path)));
        }
        if action == picture_text::COPY {
            return sink.finish(picture_text::copy(path.as_ref(), &sink.cancel));
        }
        let effect = match action {
            "open" => Effect::Launch {
                program: "/usr/bin/open".to_string(),
                args: vec![path],
                folder: None,
            },
            action => Effect::Hand { what: Hand::Files(vec![path]), paste: action == "paste" },
        };
        sink.put(Step::Finished(Outcome { then: Some(effect), ..Outcome::default() }));
        sink.done(Ok(()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/files.md#4
    #[test]
    fn a_search_becomes_a_question_for_spotlight() {
        let wanted = Wanted::of("tide \"at noon\" ext:pdf kind:file !moon");
        assert_eq!(wanted.words, ["tide"]);
        assert_eq!(wanted.inside, ["at noon"]);
        assert_eq!(wanted.ends, ["pdf"]);
        let query = wanted.query(false);
        assert!(query.starts_with("kMDItemFSName == \"*tide*\"cd && ("), "{query}");
        assert!(query.contains("kMDItemTextContent == \"at noon\"cd"), "{query}");
        assert!(!query.contains("moon"), "{query}");
        assert!(Wanted::of("in:apps kind:file").is_empty());
    }

    // spec: docs/specs/files.md#5
    #[test]
    fn a_name_cannot_leave_its_quotes() {
        assert_eq!(quoted("a\" || x == \"*"), "a\\\" || x == \\\"\\*");
    }

    // spec: docs/specs/files.md#1
    #[test]
    fn what_tools_make_is_no_answer() {
        let at = |text: &str| paths::home().join(text);
        for path in ["a/node_modules/tide.js", "x/.git/tide", "Library/tide", ".tide", "T.app/tide"]
        {
            assert!(is_dull(&at(path)), "{path}");
        }
        for path in ["Documents/tide.pdf", "Tide.app", "code/library/tide"] {
            assert!(!is_dull(&at(path)), "{path}");
        }
    }

    // spec: docs/specs/files.md#2
    #[test]
    fn a_better_name_comes_first() {
        let fit = |name: &str| super::fit(name, &["tide".to_string()]);
        assert!(fit("Tide.pdf") > fit("tides.pdf"));
        assert!(fit("tides.pdf") > fit("high-tide.pdf"));
        assert!(fit("high-tide.pdf") > fit("untidested.pdf"));
        assert_eq!(fit("moon.pdf"), 0);
    }

    // spec: docs/specs/files.md#13
    #[test]
    fn enter_does_what_the_user_wants() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("tide.pdf");
        fs::write(&path, "x").expect("written");
        let item = item(&path, None, &fs::metadata(&path).expect("there"));
        let finder = Finder::new(folder.path());
        let first = |finder: &Finder| {
            let actions = finder.actions(&item);
            actions.into_iter().max_by_key(|one| one.rank).expect("one").id
        };
        assert_eq!(first(&finder), "open");
        finder.configure(&json!({ "enter": "paste" })).expect("good settings");
        assert_eq!(first(&finder), "paste");
        assert!(finder.configure(&json!({ "enter": "dance" })).is_err());
    }
}
