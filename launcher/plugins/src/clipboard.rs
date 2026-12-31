//! What the user copied: find it again, see what it is, and paste it, also in
//! another form.

// spec: docs/specs/clipboard.md

mod board;
mod store;
mod swatch;
mod tinycast;
mod what;

use crate::{
    files::text,
    paths,
    picture_text::{self, Texts, Wanted},
    world::Mac,
};
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Tone},
    item::{Icon, Item, ItemId, Site},
    plugin::{
        Action, Batch, Effect, Hand, Info, Kind, News, Outcome, Plugin, Scan, Sink, Step, Tab,
        Values,
    },
    problem::Problem,
    world::{Place, World},
};
use navgator_product::{flag, git, kind};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
    thread,
    time::Duration,
};
use store::{Body, Clip, Limits, Store};
use what::What;

pub const ID: &str = "clipboard";
const SHELF: &str = "clipboard:all";
const CLIP: &str = "clip:";
const TAB: &str = "clip";
/// macOS tells nobody of a copy, so everyone who wants to know asks. It is a
/// question for one number.
const BEAT: Duration = Duration::from_millis(400);
/// Of a long text, so much can be found.
const FINDABLE: usize = 4_000;
const NAME: usize = 120;

type Shared = Arc<Mutex<Option<Store>>>;

pub struct Clipboard {
    world: Weak<Mac>,
    folder: PathBuf,
    swatches: PathBuf,
    /// Read when someone asks for it first.
    store: Shared,
    limits: Arc<Mutex<Limits>>,
    /// Tells the list of a change, once the app runs.
    news: OnceLock<News>,
    names: Mutex<HashMap<String, Option<String>>>,
    texts: Arc<Texts>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn with<T>(
    store: &Shared,
    world: &dyn World,
    work: impl FnOnce(&mut Store) -> Result<T, Problem>,
) -> Result<T, Problem> {
    let mut store = lock(store);
    if store.is_none() {
        *store = Some(Store::read(world)?);
    }
    work(store.as_mut().expect("it was just read"))
}

/// Change it and save it. What cannot be saved did not happen.
fn change<T>(
    store: &Shared,
    world: &dyn World,
    folder: &Path,
    limits: Limits,
    work: impl FnOnce(&mut Store) -> Result<T, Problem>,
) -> Result<T, Problem> {
    let result = with(store, world, |store| {
        store::prepare(folder)
            .map_err(|error| Problem::new("Cannot save what you copied").because(error))?;
        let result = work(store)?;
        store.trim(world.now(), limits);
        store.write(world)?;
        store.sweep(folder);
        Ok(result)
    });
    if result.is_err() {
        // The disk knows what is true.
        *lock(store) = None;
    }
    result
}

fn short(text: &str, most: usize) -> String {
    let mut signs = text.chars();
    let start = signs.by_ref().take(most).collect::<String>();
    match signs.next() {
        Some(_) => format!("{}…", start.trim_end()),
        None => start,
    }
}

fn file_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

fn name_of(body: &Body) -> String {
    match body {
        Body::Text(text) => {
            let line = text.lines().find(|line| !line.trim().is_empty());
            let line = line.unwrap_or_default();
            let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
            short(&words, NAME)
        }
        Body::Files(files) => match &files[..] {
            [one] => file_name(one).to_string(),
            all => {
                let names = all.iter().map(|one| file_name(one)).collect::<Vec<_>>();
                short(&format!("{} files: {}", all.len(), names.join(", ")), NAME)
            }
        },
        Body::Picture { width, height, .. } => format!("Picture {width} × {height}"),
    }
}

fn glyph(sign: &str) -> Icon {
    Icon::Glyph(sign.to_string())
}

/// The form in which a paste hands it over.
fn hand(clip: &Clip, folder: &Path) -> Hand {
    match &clip.body {
        Body::Text(text) => Hand::Text(text.clone()),
        Body::Files(files) => Hand::Files(files.clone()),
        Body::Picture { name, .. } => Hand::Picture(full(folder, name)),
    }
}

/// A picture has the name of what is in it, and so has its text.
fn key(name: &str) -> Option<&str> {
    name.strip_suffix(".png")
}

fn full(folder: &Path, name: &str) -> String {
    folder.join(name).to_string_lossy().into_owned()
}

impl Clipboard {
    pub fn open(world: &Arc<Mac>) -> Self {
        let folder = store::folder(world.folder(Place::User));
        Self {
            texts: Texts::new(folder.clone()),
            swatches: folder.join(store::SWATCHES),
            world: Arc::downgrade(world),
            folder,
            store: Shared::default(),
            limits: Arc::default(),
            news: OnceLock::new(),
            names: Mutex::default(),
        }
    }

    fn world(&self) -> Result<Arc<Mac>, Problem> {
        let gone = || Problem::new("navgator ends");
        self.world.upgrade().ok_or_else(gone)
    }

    fn clip(&self, item: &Item) -> Result<Clip, Problem> {
        let id = item.id.as_str().strip_prefix(CLIP).unwrap_or_default();
        let world = self.world()?;
        with(&self.store, &*world, |store| {
            let gone = || Problem::new("This is not in the history any more");
            store.get(id).cloned().ok_or_else(gone)
        })
    }

    fn app_name(&self, id: &str) -> Option<String> {
        let mut names = lock(&self.names);
        let name = names.entry(id.to_string());
        name.or_insert_with(|| board::app_name(id)).clone()
    }

    fn item(&self, clip: &Clip) -> Item {
        let id = ItemId::new(format!("{CLIP}{}", clip.id));
        let mut item = Item::new(id, kind::CLIP, name_of(&clip.body));
        item.parent = Some(ItemId::new(SHELF));
        item.changed = Some(clip.at);
        if clip.kept {
            item.flags.insert(flag::KEPT.to_string());
        }
        let mut fact = |key: &str, value: String| item.facts.insert(key.to_string(), value);
        let app = clip.from.as_ref().and_then(|from| self.app_name(from));
        let (what, size) = match &clip.body {
            Body::Text(text) => {
                let found: String = text.chars().take(FINDABLE).collect();
                fact("holds", found);
                let lines = text.trim().lines().count();
                let size = match lines {
                    0 | 1 => paths::count(text.split_whitespace().count(), "word"),
                    _ => paths::count(lines, "line"),
                };
                let what = What::of(text);
                match &what {
                    What::Link(url) => {
                        item.url = Some(url.to_string());
                        // Whoever wrote the link is a stranger, so it asks.
                        item.site = Some(Site { url: url.to_string(), trusted: false });
                        item.icon = Some(glyph(what.sign()));
                    }
                    What::Color(color) => {
                        let picture = swatch::save(&self.swatches, *color).ok();
                        item.icon = Some(picture.map_or_else(
                            || glyph(what.sign()),
                            |path| Icon::File(path.to_string_lossy().into_owned()),
                        ));
                    }
                    What::Text => {}
                    _ => item.icon = Some(glyph(what.sign())),
                }
                (what.word(), size)
            }
            Body::Files(files) => {
                fact("holds", files.join("\n"));
                item.icon = files.first().cloned().map(Icon::File);
                ("files", paths::count(files.len(), "file"))
            }
            Body::Picture { name, width, height } => {
                item.icon = Some(Icon::File(full(&self.folder, name)));
                item.inside = key(name)
                    .filter(|_| lock(&self.limits).text)
                    .and_then(|key| self.texts.get(key));
                ("picture", format!("{width} × {height}"))
            }
        };
        if item.icon.is_none() {
            // A plain text looks like the app where it comes from.
            let from = clip.from.clone().filter(|_| app.is_some());
            item.icon = Some(from.map_or_else(|| glyph(What::Text.sign()), Icon::App));
        }
        let mut fact = |key: &str, value: String| item.facts.insert(key.to_string(), value);
        fact("what", what.to_string());
        fact("size", size.clone());
        if let Some(app) = &app {
            fact("from", app.clone());
        }
        item.about = Some(match app {
            Some(app) => format!("{what} from {app}, {size}"),
            None => format!("{what}, {size}"),
        });
        item
    }

    fn doc(&self, item: &Item, clip: &Clip) -> Doc {
        let mut facts = Vec::new();
        let known = |key: &str| item.facts.get(key).cloned();
        let mut fact = |sign: &str, text: Option<String>| {
            facts.extend(text.map(|text| Fact { icon: Some(glyph(sign)), text }));
        };
        fact("\u{f02b}", known("what"));
        fact("\u{f0c9}", known("size"));
        fact("\u{f108}", known("from"));
        fact("\u{f017}", Some(paths::ago(clip.at)));
        fact("\u{f08d}", clip.kept.then(|| "kept".to_string()));
        let mut blocks = vec![Block::Facts { facts }];
        match &clip.body {
            Body::Text(text) => blocks.extend(self.text(text)),
            Body::Picture { name, .. } => {
                blocks.push(Block::Image { icon: Icon::File(full(&self.folder, name)) })
            }
            Body::Files(files) => {
                for file in files.iter().take(12) {
                    let path = Path::new(file);
                    let place = paths::show(path);
                    blocks.push(Block::Title { text: file_name(file).to_string() });
                    match path.is_file().then(|| text::of(path)) {
                        Some(Ok(doc)) => blocks.extend(doc.blocks),
                        Some(Err(problem)) => {
                            blocks.push(Block::Note { text: problem.to_string() })
                        }
                        None => blocks.push(Block::Note {
                            text: match path.exists() {
                                true => format!("A folder at {place}"),
                                false => format!("It is not at {place} any more"),
                            },
                        }),
                    }
                }
            }
        }
        Doc::of(blocks)
    }

    fn pictures(&self, clips: &[Clip]) -> Vec<Wanted> {
        let pictures = clips.iter().filter_map(|clip| match &clip.body {
            Body::Picture { name, .. } => {
                Some(Wanted { key: key(name)?.to_string(), path: self.folder.join(name) })
            }
            _ => None,
        });
        pictures.collect()
    }

    /// What the history holds, by its sorts, and the last ones.
    fn overview(&self) -> Result<Doc, Problem> {
        const LAST: usize = 12;
        let world = self.world()?;
        let (clips, paused) =
            with(&self.store, &*world, |store| Ok((store.clips.clone(), store.paused)))?;
        let items = clips.iter().map(|clip| self.item(clip)).collect::<Vec<_>>();
        let mut counts = BTreeMap::<&str, usize>::new();
        for item in &items {
            let what = item.facts.get("what").map_or("text", String::as_str);
            *counts.entry(what).or_default() += 1;
        }
        let mut counts = counts.into_iter().collect::<Vec<_>>();
        counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let facts = counts
            .into_iter()
            .map(|(what, count)| Fact { icon: None, text: format!("{count} what:{what}") });
        let rows = items.iter().take(LAST).map(|item| Row {
            icon: item.icon.clone(),
            text: item.name.clone(),
            about: item.changed.map(paths::ago),
            tone: Tone::Plain,
            to: Some(Link::Item(item.id.clone())),
        });
        let note = match paused {
            true => "Paused: nothing new is kept until you go on.",
            false => "It stays on this Mac. What a password manager marks as secret is never kept.",
        };
        Ok(Doc::of([
            Block::Facts { facts: facts.collect() },
            Block::Rows { title: Some("Copied last".to_string()), rows: rows.collect() },
            Block::Note { text: note.to_string() },
        ]))
    }

    fn text(&self, text: &str) -> Vec<Block> {
        let what = What::of(text);
        let mut blocks = Vec::new();
        match &what {
            What::Color(color) => {
                blocks.extend(swatch::save(&self.swatches, *color).ok().map(|path| Block::Image {
                    icon: Icon::File(path.to_string_lossy().into_owned()),
                }));
            }
            What::Json(value) => {
                let tidy = serde_json::to_string_pretty(value).unwrap_or_default();
                blocks.push(fence("json", &tidy));
            }
            What::Code => blocks.push(fence("", text)),
            What::Path(path) => {
                blocks.push(Block::Title { text: path.clone() });
                let full = paths::full(path).filter(|path| path.exists());
                match full {
                    Some(full) if full.is_file() => match text::of(&full) {
                        Ok(doc) => blocks.extend(doc.blocks),
                        Err(problem) => blocks.push(Block::Note { text: problem.to_string() }),
                    },
                    Some(_) => {
                        blocks.push(Block::Note { text: "This folder is on this Mac".to_string() })
                    }
                    None => blocks.push(Block::Note { text: "Nothing is there now".to_string() }),
                }
            }
            _ => blocks.push(fence("", text)),
        }
        // Enter on a row pastes it so.
        let ways = what.ways(text).into_iter().map(|(id, label, way)| Row {
            icon: Some(glyph("\u{f0d0}")),
            text: match name_of(&Body::Text(way)) {
                short if matches!(what, What::Link(_) | What::Color(_)) => short,
                _ => label.to_string(),
            },
            about: matches!(what, What::Link(_) | What::Color(_)).then(|| label.to_string()),
            tone: Tone::Plain,
            to: Some(Link::Action(Box::new(Action::new(&format!("as:{id}"), label, "\u{f0d0}")))),
        });
        let rows = ways.collect::<Vec<_>>();
        if !rows.is_empty() {
            blocks.push(Block::Rows { title: Some("Or paste it as".to_string()), rows });
        }
        blocks
    }
}

/// A text as it is, whatever signs it has.
fn fence(language: &str, text: &str) -> Block {
    const MOST: usize = 60_000;
    let text = short(text, MOST);
    let mut ticks = "```".to_string();
    while text.contains(&ticks) {
        ticks.push('`');
    }
    Block::Markdown {
        text: format!("{ticks}{language}\n{}\n{ticks}", text.trim_end()),
        base: None,
        pictures: None,
    }
}

impl Plugin for Clipboard {
    fn info(&self) -> Info {
        let mut settings = json!(schemars::schema_for!(Limits));
        picture_text::explain(&mut settings, self.texts.folder(), "each copied picture");
        Info {
            id: ID.to_string(),
            name: "Clipboard".to_string(),
            about: format!(
                "What you copied, on this Mac only (NSPasteboard, asked every {} ms, kept in {}). What a password manager marks as secret (org.nspasteboard.ConcealedType) is never kept.",
                BEAT.as_millis(),
                crate::paths::show(&self.folder)
            ),
            icon: Some(glyph("\u{f0ea}")),
            source: Some(json!({ "type": "object", "properties": {} })),
            settings: Some(settings),
            kinds: vec![Kind::new(kind::CLIP, "Copied", "\u{f0ea}").itself()],
            private: true,
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let limits = serde_json::from_value::<Option<Limits>>(settings.clone())
            .map_err(|error| Problem::new("[plugins.clipboard] is wrong").because(error))?;
        let limits = limits.unwrap_or_default();
        *lock(&self.limits) = limits;
        if !limits.text {
            self.texts.forget();
        }
        Ok(())
    }

    /// Keep what the user copies.
    fn follow(&self, news: News) {
        // Only the app calls this, and once.
        let _ = self.news.set(news.clone());
        self.texts.follow("navgator-copied-text", news.clone());
        let (store, limits) = (Arc::clone(&self.store), Arc::clone(&self.limits));
        let (folder, world) = (self.folder.clone(), Weak::clone(&self.world));
        let work = move || {
            let mut before = None;
            while let Some(wanted) = news.wanted() {
                thread::sleep(BEAT);
                let Some(world) = world.upgrade() else { return };
                if !wanted {
                    before = None;
                    continue;
                }
                let now = board::turn();
                // What was there before the app is not asked for.
                if before.replace(now).is_none_or(|before| before == now) {
                    continue;
                }
                let paused = with(&store, &*world, |store| Ok(store.paused));
                if paused.unwrap_or(true) {
                    continue;
                }
                let Some((body, from)) = board::read(&folder) else {
                    continue;
                };
                let limits = *lock(&limits);
                let kept = change(&store, &*world, &folder, limits, |store| {
                    store.put(body, from, world.now());
                    Ok(())
                });
                match kept {
                    Ok(()) => news.refresh(),
                    Err(problem) => news.trouble(problem),
                }
            }
        };
        let thread = thread::Builder::new().name("navgator-clipboard".to_string());
        thread.spawn(work).expect("the system starts a thread");
    }

    fn shown(&self) {
        self.texts.ring();
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let result = self.world().and_then(|world| {
            // Older versions had the colors in the cache.
            let _ = std::fs::remove_dir_all(world.folder(Place::Cache).join(store::SWATCHES));
            let limits = *lock(&self.limits);
            // Also when nobody copies anything, an old one goes in time.
            if with(&self.store, &*world, |store| Ok(store.is_due(world.now(), limits)))? {
                change(&self.store, &*world, &self.folder, limits, |_| Ok(()))?;
            }
            with(&self.store, &*world, |store| Ok((store.clips.clone(), store.paused)))
        });
        sink.done(result.map(|(clips, paused)| {
            if lock(&self.limits).text {
                self.texts.want(self.pictures(&clips));
            }
            let mut shelf = Item::new(ItemId::new(SHELF), kind::SHELF, "Clipboard");
            shelf.icon = Some(glyph("\u{f0ea}"));
            shelf.about = Some(match paused {
                true => "Paused: nothing new is kept".to_string(),
                false => "What you copied, on this Mac only".to_string(),
            });
            if paused {
                shelf.flags.insert("paused".to_string());
            }
            let clips = clips.iter().map(|clip| self.item(clip));
            sink.put(Batch::Put(std::iter::once(shelf).chain(clips).collect()));
            sink.put(Batch::Complete);
        }));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let fits = item.kind == kind::CLIP || item.id.as_str() == SHELF;
        let tab = fits.then(|| Tab {
            id: TAB.to_string(),
            title: "Copied".to_string(),
            icon: Some(glyph("\u{f0ea}")),
            rank: 80,
            ..Tab::default()
        });
        tab.into_iter().collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        if item.id.as_str() == SHELF {
            return sink.done(self.overview().map(|doc| sink.put(doc)));
        }
        let clip = self.clip(item);
        sink.done(clip.map(|clip| sink.put(self.doc(item, &clip))));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let ranked = |rank: i32, id: &str, label: &str, sign: &str| Action {
            rank,
            ..Action::new(id, label, sign)
        };
        let stays = |action: Action| Action { stay: true, ..action };
        if item.id.as_str() == SHELF {
            let paused = item.is("paused");
            let mut actions = vec![stays(match paused {
                true => ranked(90, "resume", "Keep what I copy again", "\u{f04b}"),
                false => ranked(90, "pause", "Pause: keep nothing for now", "\u{f04c}"),
            })];
            if tinycast::file().is_file() {
                actions.push(stays(Action {
                    confirm: Some(
                        "Copy the clipboard history of Tinycast into navgator? Tinycast keeps its own."
                            .to_string(),
                    ),
                    ..ranked(80, "tinycast", "Bring the history of Tinycast", "\u{f019}")
                }));
            }
            actions.push(stays(Action {
                confirm: Some("Forget everything you copied, except what you keep?".to_string()),
                ..ranked(70, "forget-all", "Forget everything", "\u{f1f8}")
            }));
            return actions;
        }
        if item.kind != kind::CLIP {
            return Vec::new();
        }
        let mut actions = vec![
            ranked(1000, "paste", "Paste", "\u{f0ea}"),
            ranked(980, "copy", "Copy again", "\u{f0c5}"),
        ];
        if let Some(url) = item.url.as_deref().and_then(|url| url::Url::parse(url).ok()) {
            actions.push(ranked(970, "link", "Open the link", "\u{f08e}"));
            if what::repo(&url).is_some() {
                actions.push(ranked(960, "clone", "Clone this repo", "\u{f019}"));
            }
        }
        let holds = item.facts.get("holds").map(String::as_str).unwrap_or_default();
        // A longer text is cut there, so its JSON is no JSON. `run` has it all.
        if item.facts.get("what").is_some_and(|what| what != "files") {
            let ways = What::of(holds).ways(holds);
            for (at, (id, label, _)) in ways.into_iter().enumerate() {
                actions.push(ranked(950 - at as i32, &format!("as:{id}"), label, "\u{f0d0}"));
            }
        }
        if item.fact("what") == Some("picture") {
            actions.push(picture_text::copy_action(940));
        }
        if matches!(item.facts.get("what").map(String::as_str), Some("files" | "path")) {
            actions.push(ranked(930, "open", "Open it", "\u{f08e}"));
            actions.push(ranked(920, "reveal", "Show in Finder", "\u{f07b}"));
        }
        actions.push(stays(match item.is(flag::KEPT) {
            true => ranked(300, "let-go", "Do not keep it any more", "\u{f08d}"),
            false => ranked(300, "keep", "Keep it at the top", "\u{f08d}"),
        }));
        actions.push(stays(ranked(200, "forget", "Forget it", "\u{f1f8}")));
        actions
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let result =
            item.ok_or_else(|| Problem::new("There is nothing to paste")).and_then(|item| {
                match action {
                    picture_text::COPY => match self.clip(item)?.body {
                        Body::Picture { name, .. } => {
                            picture_text::copy(&self.folder.join(name), &sink.cancel)
                        }
                        _ => Err(Problem::new("This is no picture")),
                    },
                    _ => self.act(item, action),
                }
            });
        sink.done(result.map(|outcome| sink.put(Step::Finished(outcome))));
    }
}

impl Clipboard {
    fn act(&self, item: &Item, action: &str) -> Result<Outcome, Problem> {
        let then = |effect| Ok(Outcome { then: Some(effect), ..Outcome::default() });
        let said = |text: String| {
            if let Some(news) = self.news.get() {
                news.refresh();
            }
            Ok(Outcome { say: text, ..Outcome::default() })
        };
        let world = self.world()?;
        let limits = *lock(&self.limits);
        let change = |work: &mut dyn FnMut(&mut Store) -> Result<(), Problem>| {
            change(&self.store, &*world, &self.folder, limits, work)
        };
        match action {
            "pause" | "resume" => {
                change(&mut |store| {
                    store.paused = action == "pause";
                    Ok(())
                })?;
                return said(match action {
                    "pause" => "Nothing new is kept".to_string(),
                    _ => "It keeps what you copy".to_string(),
                });
            }
            "forget-all" => {
                change(&mut |store| {
                    store.clips.retain(|clip| clip.kept);
                    Ok(())
                })?;
                return said("Forgotten".to_string());
            }
            "tinycast" => {
                let mut clips = tinycast::read(&self.folder, limits.most)?;
                let mut count = 0;
                change(&mut |store| {
                    count = store.take_in(std::mem::take(&mut clips));
                    Ok(())
                })?;
                return said(format!("{} came over", paths::count(count, "clip")));
            }
            _ => {}
        }
        let clip = self.clip(item)?;
        let text = match &clip.body {
            Body::Text(text) => text.as_str(),
            _ => "",
        };
        let no = || Problem::new("This does not fit what you copied");
        let mark = |kept: bool| {
            change(&mut |store| {
                let mut clips = store.clips.iter_mut();
                clips.find(|have| have.id == clip.id).ok_or_else(no)?.kept = kept;
                Ok(())
            })
        };
        match action {
            "paste" | "copy" => {
                then(Effect::Hand { what: hand(&clip, &self.folder), paste: action == "paste" })
            }
            "link" => match What::of(text) {
                What::Link(url) => then(Effect::OpenUrl(url.to_string())),
                _ => Err(no()),
            },
            "clone" => match What::of(text) {
                What::Link(url) => {
                    let address = what::repo(&url).ok_or_else(no)?;
                    then(Effect::Action(Box::new(Action {
                        plugin: git::PLUGIN.to_string(),
                        values: Values::from([(git::ADDRESS.to_string(), address)]),
                        ..Action::new(git::CLONE, "Clone", "\u{f019}")
                    })))
                }
                _ => Err(no()),
            },
            "open" | "reveal" => {
                let paths = match &clip.body {
                    Body::Files(files) => files.iter().map(PathBuf::from).collect(),
                    _ => paths::full(text).into_iter().collect::<Vec<_>>(),
                };
                if let Some(gone) = paths.iter().find(|path| !path.exists()) {
                    return Err(Problem::new("It is not there any more").because(paths::show(gone)));
                }
                let mut args = Vec::new();
                args.extend((action == "reveal").then(|| "-R".to_string()));
                args.extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
                then(Effect::Launch { program: "/usr/bin/open".to_string(), args, folder: None })
            }
            "keep" => {
                mark(true)?;
                said("It stays at the top".to_string())
            }
            "let-go" => {
                mark(false)?;
                said("It goes when it is old".to_string())
            }
            "forget" => {
                change(&mut |store| {
                    store.clips.retain(|have| have.id != clip.id);
                    Ok(())
                })?;
                said("Forgotten".to_string())
            }
            way => {
                let way = way.strip_prefix("as:").ok_or_else(no)?;
                let mut ways = What::of(text).ways(text).into_iter();
                let (_, _, text) = ways.find(|(id, _, _)| *id == way).ok_or_else(no)?;
                then(Effect::Hand { what: Hand::Text(text), paste: true })
            }
        }
    }
}

#[cfg(test)]
mod tests;
