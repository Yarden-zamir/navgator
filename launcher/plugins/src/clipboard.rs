//! What the user copied: find it again, see what it is, and paste it, also in
//! another form.

// spec: docs/specs/clipboard.md

mod board;
mod store;
mod swatch;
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
        self, Action, Base, Batch, Effect, Hand, Info, Kind, Outcome, Plugin, Scan, Sink, Step,
        Tab, Values,
    },
    problem::Problem,
    secret::Secret,
    sync::Held,
    world::World,
};
use navgator_product::{flag, git, kind};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};
use store::{Body, Clip, Limits, Secrets, Shelf, Store};
use what::What;

pub const ID: &str = "clipboard";
const SHELF: &str = "clipboard:all";
const CLIP: &str = "clip:";
const TAB: &str = "clip";
/// macOS tells nobody of a copy, so everyone who wants to know asks. It is a
/// question for one number.
const BEAT: Duration = Duration::from_millis(400);
/// Between two looks for clips that are too old, while nobody opens the list.
const TIDY: Duration = Duration::from_secs(3_600);
/// Of a long text, so much can be found.
const FINDABLE: usize = 4_000;
const NAME: usize = 120;

pub struct Clipboard {
    shelf: Arc<Shelf>,
    swatches: PathBuf,
    /// Tells the list of a change, once the app runs.
    base: OnceLock<Base>,
    names: Mutex<HashMap<String, Option<String>>>,
    texts: Arc<Texts>,
    /// Tells other histories that what the clipboard has is a secret.
    conceal: fn(&Secret) -> Result<bool, Problem>,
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
        let shelf = Shelf::new(world);
        Self {
            texts: Texts::new(shelf.folder.clone()),
            swatches: shelf.folder.join(store::SWATCHES),
            shelf: Arc::new(shelf),
            base: OnceLock::new(),
            names: Mutex::default(),
            conceal: navgator_mac::board::conceal,
        }
    }

    fn clip(&self, item: &Item) -> Result<Clip, Problem> {
        let id = item.id.as_str().strip_prefix(CLIP).unwrap_or_default();
        let gone = || Problem::new("This is not in the history any more");
        self.shelf.now()?.get(id).cloned().ok_or_else(gone)
    }

    fn app_name(&self, id: &str) -> Option<String> {
        let mut names = self.names.held();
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
                        item.icon = Icon::glyph(what.sign());
                    }
                    What::Color(color) => {
                        let picture = swatch::save(&self.swatches, *color).ok();
                        item.icon = Some(picture.map_or_else(
                            || glyph(what.sign()),
                            |path| Icon::File(path.to_string_lossy().into_owned()),
                        ));
                    }
                    What::Text => {}
                    _ => item.icon = Icon::glyph(what.sign()),
                }
                (what.word(), size)
            }
            Body::Files(files) => {
                fact("holds", files.join("\n"));
                item.icon = files.first().cloned().map(Icon::File);
                ("files", paths::count(files.len(), "file"))
            }
            Body::Picture { name, width, height } => {
                item.icon = Some(Icon::File(full(&self.shelf.folder, name)));
                item.inside = key(name)
                    .filter(|_| self.shelf.limits.held().text)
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
            facts.extend(text.map(|text| Fact { icon: Icon::glyph(sign), text }));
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
                blocks.push(Block::Image { icon: Icon::File(full(&self.shelf.folder, name)) })
            }
            Body::Files(files) => {
                for file in files.iter().take(12) {
                    let path = Path::new(file);
                    let place = paths::show(path);
                    blocks.push(Block::Title { text: file_name(file).to_string() });
                    match path.is_file().then(|| text::of(path)) {
                        Some(Ok(doc)) => blocks.extend(doc.blocks),
                        Some(Err(problem)) => blocks.push(Block::note(problem.to_string())),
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
                Some(Wanted { key: key(name)?.to_string(), path: self.shelf.folder.join(name) })
            }
            _ => None,
        });
        pictures.collect()
    }

    /// What the history holds, by its sorts, and the last ones.
    fn overview(&self) -> Result<Doc, Problem> {
        const LAST: usize = 12;
        let store = self.shelf.now()?;
        let items = store.clips.iter().map(|clip| self.item(clip)).collect::<Vec<_>>();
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
        let note = match store.paused {
            true => "Paused: nothing new is kept until you go on.",
            false => {
                "It stays on this Mac. What a password manager or you mark as secret is never kept."
            }
        };
        Ok(Doc::of([
            Block::Facts { facts: facts.collect() },
            Block::Rows { title: Some("Copied last".to_string()), rows: rows.collect() },
            Block::note(note),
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
                        Err(problem) => blocks.push(Block::note(problem.to_string())),
                    },
                    Some(_) => blocks.push(Block::note("This folder is on this Mac")),
                    None => blocks.push(Block::note("Nothing is there now")),
                }
            }
            _ => blocks.push(fence("", text)),
        }
        // Enter on a row pastes it so.
        let ways = what.ways(text).into_iter().map(|(id, label, way)| Row {
            icon: Icon::glyph("\u{f0d0}"),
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
        settings["properties"]["days"]["enum"] = json!([7, 30, 90, 365, 0]);
        let names = ["A week", "A month", "3 months", "A year", "For ever"];
        settings["properties"]["days"]["names"] = json!(names);
        picture_text::explain(&mut settings, self.texts.folder(), "each copied picture");
        Info {
            id: ID.to_string(),
            name: "Clipboard".to_string(),
            about: format!(
                "What you copied, on this Mac only (NSPasteboard, asked every {} ms, kept in {}). What a password manager marks as secret (org.nspasteboard.ConcealedType) is never kept, and what you mark is not kept again (a keyed fingerprint of 20 bits knows it).",
                BEAT.as_millis(),
                crate::paths::show(&self.shelf.folder)
            ),
            icon: Icon::glyph("\u{f0ea}"),
            source: Info::no_options(),
            settings: Some(settings),
            kinds: vec![Kind::new(kind::CLIP, "Copied", "\u{f0ea}").itself()],
            private: true,
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let limits = plugin::settings::<Limits>(ID, settings)?;
        *self.shelf.limits.held() = limits;
        if !limits.text {
            self.texts.forget();
        }
        Ok(())
    }

    /// Keep what the user copies.
    fn follow(&self, base: Base) {
        // Only the app calls this, and once.
        let _ = self.base.set(base.clone());
        self.texts.follow("navgator-copied-text", base.clone());
        let shelf = Arc::clone(&self.shelf);
        let work = move || {
            let mut before = None;
            let mut tidied = Instant::now();
            while let Some(wanted) = base.wanted() {
                thread::sleep(BEAT);
                if !wanted {
                    before = None;
                    continue;
                }
                if tidied.elapsed() > TIDY {
                    tidied = Instant::now();
                    // The next look at the list says what is wrong.
                    let _ = shelf.tidy();
                }
                let now = board::turn();
                // What was there before the app is not asked for.
                if before.replace(now).is_none_or(|before| before == now) {
                    continue;
                }
                if shelf.now().map_or(true, |store| store.paused) {
                    continue;
                }
                let Some((body, from)) = board::read(&shelf.folder) else {
                    continue;
                };
                let Ok(world) = shelf.world() else { return };
                let kept = shelf.change(|store| {
                    store.put(body, from, world.now());
                    Ok(())
                });
                match kept {
                    Ok(()) => base.refresh(),
                    Err(problem) => base.trouble(problem),
                }
            }
        };
        crate::watch::start("navgator-clipboard", work);
    }

    fn shown(&self) {
        self.texts.ring();
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let result = self.shelf.tidy().and_then(|()| self.shelf.now());
        sink.list(result.map(|store| {
            let (clips, paused) = (&store.clips, store.paused);
            if self.shelf.limits.held().text {
                self.texts.want(self.pictures(clips));
            }
            let mut shelf = Item::new(ItemId::new(SHELF), kind::SHELF, "Clipboard");
            shelf.icon = Icon::glyph("\u{f0ea}");
            shelf.about = Some(match paused {
                true => "Paused: nothing new is kept".to_string(),
                false => "What you copied, on this Mac only".to_string(),
            });
            if paused {
                shelf.flags.insert("paused".to_string());
            }
            if !store.secrets.is_empty() {
                shelf.facts.insert("secrets".to_string(), store.secrets.len().to_string());
            }
            let clips = clips.iter().map(|clip| self.item(clip));
            std::iter::once(shelf).chain(clips).collect()
        }));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let fits = item.kind == kind::CLIP || item.id.as_str() == SHELF;
        let tab = fits.then(|| Tab::new(TAB, "Copied", "\u{f0ea}").rank(80));
        tab.into_iter().collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        if item.id.as_str() == SHELF {
            return sink.end(self.overview());
        }
        let clip = self.clip(item);
        sink.end(clip.map(|clip| self.doc(item, &clip)));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.id.as_str() == SHELF {
            let paused = item.is("paused");
            let mut actions = vec![match paused {
                true => Action::new("resume", "Keep what I copy again", "\u{f04b}").rank(90),
                false => Action::new("pause", "Pause: keep nothing for now", "\u{f04c}").rank(90),
            }];
            if let Some(secrets) = item.fact("secrets") {
                let label = format!("Forget what you marked as secret ({secrets})");
                let question = "Forget these marks (the keyed fingerprints)? What they belong to is kept again when you copy it.";
                let marks = Action::new("forget-secrets", &label, "\u{f09c}").rank(80);
                actions.push(marks.confirm(question));
            }
            let forget = Action::new("forget-all", "Forget everything", "\u{f1f8}").rank(70);
            let question = "Forget everything you copied, except what you keep?";
            actions.push(forget.confirm(question));
            return actions.into_iter().map(Action::stay).collect();
        }
        if item.kind != kind::CLIP {
            return Vec::new();
        }
        let mut actions = vec![
            Action::new("paste", "Paste", "\u{f0ea}").rank(1000),
            Action::new("copy", "Copy again", "\u{f0c5}").rank(980),
        ];
        // What you do by mistake with one key is asked when you keep it.
        let sure = |action: Action| match item.is(flag::KEPT) {
            true => action.confirm("You keep this at the top. Take it away for good?"),
            false => action,
        };
        let forget = Action::new("forget", "Forget it", "\u{f1f8}").rank(958).takes_away();
        actions.push(sure(forget).stay());
        if matches!(item.fact("what"), Some(what) if !["files", "picture"].contains(&what)) {
            let secret = Action::new("secret", "Mark as secret: forget it for good", "\u{f023}");
            actions.push(sure(secret.rank(957)).stay());
        }
        if let Some(url) = item.url.as_deref().and_then(|url| url::Url::parse(url).ok()) {
            actions.push(Action::new("link", "Open the link", "\u{f08e}").rank(970));
            if what::repo(&url).is_some() {
                actions.push(Action::new("clone", "Clone this repo", "\u{f019}").rank(960));
            }
        }
        let holds = item.facts.get("holds").map(String::as_str).unwrap_or_default();
        // A longer text is cut there, so its JSON is no JSON. `run` has it all.
        if item.facts.get("what").is_some_and(|what| what != "files") {
            let ways = What::of(holds).ways(holds);
            for (at, (id, label, _)) in ways.into_iter().enumerate() {
                actions.push(
                    Action::new(&format!("as:{id}"), label, "\u{f0d0}").rank(950 - at as i32),
                );
            }
        }
        if item.fact("what") == Some("picture") {
            actions.push(picture_text::copy_action(940));
        }
        if matches!(item.facts.get("what").map(String::as_str), Some("files" | "path")) {
            actions.push(Action::new("open", "Open it", "\u{f08e}").rank(930));
            actions.push(Action::new("reveal", "Show in Finder", "\u{f07b}").rank(920));
        }
        let keep = match item.is(flag::KEPT) {
            true => Action::new("let-go", "Do not keep it any more", "\u{f08d}"),
            false => Action::new("keep", "Keep it at the top", "\u{f08d}"),
        };
        actions.push(keep.rank(300).stay());
        actions
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let result =
            item.ok_or_else(|| Problem::new("There is nothing to paste")).and_then(|item| {
                match action {
                    picture_text::COPY => match self.clip(item)?.body {
                        Body::Picture { name, .. } => {
                            picture_text::copy(&self.shelf.folder.join(name), &sink.cancel)
                        }
                        _ => Err(Problem::new("This is no picture")),
                    },
                    _ => self.act(item, action),
                }
            });
        sink.finish(result);
    }
}

impl Clipboard {
    fn act(&self, item: &Item, action: &str) -> Result<Outcome, Problem> {
        let then = |effect| Ok(Outcome::default().then(effect));
        let said = |text: String| {
            if let Some(base) = self.base.get() {
                base.refresh();
            }
            Ok(Outcome::say(text))
        };
        let change =
            |work: &mut dyn FnMut(&mut Store) -> Result<(), Problem>| self.shelf.change(work);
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
            "forget-secrets" => {
                change(&mut |store| {
                    store.secrets = Secrets::default();
                    Ok(())
                })?;
                return said("Forgotten. What you copy is kept again".to_string());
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
            "paste" | "copy" => then(Effect::Hand {
                what: hand(&clip, &self.shelf.folder),
                paste: action == "paste",
            }),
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
                then(Effect::launch("/usr/bin/open", args))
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
            "secret" => {
                let Body::Text(text) = &clip.body else { return Err(no()) };
                let (hidden, secret) = (text.clone(), Secret::new(text.clone()));
                change(&mut |store| store.hide(&hidden))?;
                let marked = (self.conceal)(&secret);
                said(format!(
                    "Forgotten, and not kept when you copy it again (only a short keyed fingerprint stays){}",
                    match marked {
                        Ok(true) => ". The clipboard still has it, marked for other histories (org.nspasteboard.ConcealedType)",
                        Ok(false) => "",
                        Err(_) => ". macOS did not take the mark for other histories",
                    }
                ))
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
