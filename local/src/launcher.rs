//! The apps of this Mac themselves: start one, go to it, or end it.

use crate::{files::paths, run};
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Tone},
    host::Host,
    item::{flag, kind, Icon, Item, ItemId},
    plugin::{Action, Batch, Cancel, Effect, Info, Outcome, Plugin, Scan, Sink, Step, Tab, Values},
    problem::Problem,
};
use objc2::rc::{autoreleasepool, Retained};
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSBundle, NSString};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

pub const ID: &str = "launcher";
const SHELF: &str = "launcher:apps";
const ABOUT: &str = "about";
/// The fact with the path of the app. It is no `path` of the item, because an
/// app is no folder to work in.
const BUNDLE: &str = "bundle";
/// Between two looks at what runs. macOS answers from memory.
const BEAT: Duration = Duration::from_secs(2);
/// How long an app gets to save its work before it starts again.
const GOODBYE: Duration = Duration::from_secs(20);

const FOLDERS: &[&str] = &[
    "/Applications",
    "~/Applications",
    "/System/Applications",
    "/System/Library/CoreServices/Finder.app",
];

#[derive(Default)]
pub struct Launcher {}

fn is_app(path: &Path) -> bool {
    path.extension().is_some_and(|end| end == "app")
}

/// Apps can lie in a folder of their maker, and no deeper.
fn bundles() -> Vec<PathBuf> {
    let mut found = BTreeSet::new();
    for folder in FOLDERS.iter().filter_map(|text| paths::full(text)) {
        if is_app(&folder) {
            found.insert(folder);
            continue;
        }
        let list = |folder: &Path| {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            entries.map(|entry| entry.path()).collect::<Vec<_>>()
        };
        for path in list(&folder) {
            if is_app(&path) {
                found.insert(path);
            } else if path.is_dir() {
                found.extend(list(&path).into_iter().filter(|path| is_app(path)));
            }
        }
    }
    found.into_iter().collect()
}

fn place(app: &NSRunningApplication) -> Option<PathBuf> {
    Some(app.bundleURL()?.path()?.to_string().into())
}

fn running() -> BTreeSet<PathBuf> {
    autoreleasepool(|_| {
        let apps = NSWorkspace::sharedWorkspace().runningApplications();
        apps.iter().filter_map(|app| place(&app)).collect()
    })
}

fn app_of(path: &Path) -> Option<Retained<NSRunningApplication>> {
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    let mut apps = apps.iter();
    apps.find(|app| place(app).as_deref() == Some(path))
}

/// Bundle id, version and category.
fn plist(path: &Path) -> [Option<String>; 3] {
    autoreleasepool(|_| {
        let bundle = NSBundle::bundleWithPath(&NSString::from_str(&path.to_string_lossy()));
        let Some(bundle) = bundle else {
            return [None, None, None];
        };
        let text = |key: &str| {
            let value = bundle.objectForInfoDictionaryKey(&NSString::from_str(key))?;
            let value = value.downcast::<NSString>().ok()?;
            Some(value.to_string()).filter(|text| !text.is_empty())
        };
        let category = text("LSApplicationCategoryType").map(|name| {
            let name = name.trim_start_matches("public.app-category.");
            name.replace('-', " ")
        });
        [
            bundle.bundleIdentifier().map(|id| id.to_string()),
            text("CFBundleShortVersionString"),
            category,
        ]
    })
}

/// `2026-12-28 14:51:47 +0000` as Unix seconds. Spotlight always says it in UTC.
pub(crate) fn time(text: &str) -> Option<i64> {
    let mut parts = text
        .split(|sign: char| !sign.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<i64>().ok());
    let mut next = || parts.next().flatten();
    let (year, month, day) = (next()?, next()?, next()?);
    let (hour, minute, second) = (next()?, next()?, next()?);
    if !(1..=12).contains(&month) {
        return None;
    }
    // Days since 1970, with a year that begins in March.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// When the user last opened each of these, as Spotlight remembers it.
pub(crate) fn last_used(paths: &[PathBuf], cancel: &Cancel) -> Vec<Option<i64>> {
    let mut args = ["-name", "kMDItemLastUsedDate", "-raw"].map(str::to_string).to_vec();
    args.extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
    let said = match paths.is_empty() {
        true => String::new(),
        // Without it, the list only has a worse order.
        false => run::output("/usr/bin/mdls", &args, None, cancel).unwrap_or_default(),
    };
    let mut times = said.split('\0').map(time).collect::<Vec<_>>();
    times.resize(paths.len(), None);
    times
}

/// The places in the Dock, from 1 for Finder as people count them.
fn dock(cancel: &Cancel) -> BTreeMap<PathBuf, usize> {
    let args = ["read", "com.apple.dock", "persistent-apps"].map(str::to_string);
    let said = run::output("/usr/bin/defaults", &args, None, cancel).unwrap_or_default();
    in_dock(&said)
}

fn in_dock(said: &str) -> BTreeMap<PathBuf, usize> {
    let urls = said.lines().filter_map(|line| {
        let (key, value) = line.split_once('=')?;
        let value = value.trim().trim_end_matches(';').trim_matches('"');
        (key.trim().trim_matches('"') == "_CFURLString").then_some(value)
    });
    let paths = urls.filter_map(|url| {
        let url = url::Url::parse(url).ok()?;
        url.to_file_path().ok()
    });
    let finder = PathBuf::from("/System/Library/CoreServices/Finder.app");
    let all = std::iter::once(finder).chain(paths);
    all.enumerate().map(|(at, path)| (path, at + 1)).collect()
}

fn item_of(path: &Path, runs: bool, used: Option<i64>, slot: Option<usize>) -> Item {
    let place = path.to_string_lossy().into_owned();
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut item = Item::new(ItemId::new(format!("app:{place}")), kind::APP, name);
    let [id, version, category] = plist(path);
    item.parent = Some(ItemId::new(SHELF));
    item.icon = Some(Icon::App(place.clone()));
    item.about = category.clone();
    item.opened = used;
    if runs {
        item.flags.insert(flag::RUNNING.to_string());
    }
    let slot = slot.map(|slot| slot.to_string());
    for (key, value) in [
        (BUNDLE, Some(place)),
        ("app-id", id),
        ("version", version),
        ("category", category),
        ("dock", slot),
    ] {
        if let Some(value) = value {
            item.facts.insert(key.to_string(), value);
        }
    }
    item
}

fn bundle_of(item: &Item) -> Option<&Path> {
    let path = item.facts.get(BUNDLE).filter(|_| item.kind == kind::APP);
    path.map(Path::new)
}

/// One process of an app: its name, memory in KB and share of a processor.
type Process = (String, u64, f32);

fn processes(said: &str, bundle: &Path) -> Vec<Process> {
    let inside = format!("{}/", bundle.display());
    let lines = said.lines().filter_map(|line| {
        let mut rest = line;
        let mut word = || {
            let start = rest.trim_start();
            let (word, after) = start.split_once(' ')?;
            rest = after;
            Some(word)
        };
        let (memory, share) = (word()?.parse().ok()?, word()?.parse().ok()?);
        let program = rest.trim_start().strip_prefix(&inside)?;
        let name = program.rsplit('/').next().unwrap_or(program);
        Some((name.to_string(), memory, share))
    });
    let mut all = lines.collect::<Vec<Process>>();
    all.sort_by_key(|(_, memory, _)| std::cmp::Reverse(*memory));
    all
}

fn megabytes(kilobytes: u64) -> String {
    match kilobytes / 1024 {
        large @ 1024.. => format!("{:.1} GB", large as f64 / 1024.),
        small => format!("{small} MB"),
    }
}

/// Only the programs, never their arguments: they can hold a secret.
fn programs(cancel: &Cancel) -> String {
    let args = ["-axo", "rss=,pcpu=,comm="].map(str::to_string);
    run::output("/bin/ps", &args, None, cancel).unwrap_or_default()
}

/// The apps that run, the largest first.
fn overview(cancel: &Cancel) -> Doc {
    let said = programs(cancel);
    let apps = running().into_iter().filter(|path| listed(path));
    let mut apps = apps
        .map(|path| {
            let all = processes(&said, &path);
            let memory = all.iter().map(|(_, memory, _)| memory).sum::<u64>();
            let share = all.iter().map(|(_, _, share)| share).sum::<f32>();
            (path, memory, share)
        })
        .collect::<Vec<_>>();
    apps.sort_by_key(|(_, memory, _)| std::cmp::Reverse(*memory));
    let all = apps.iter().map(|(_, memory, _)| memory).sum::<u64>();
    let rows = apps.iter().map(|(path, memory, share)| {
        let place = path.to_string_lossy().into_owned();
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        Row {
            icon: Some(Icon::App(place.clone())),
            text: name.into_owned(),
            about: Some(match share {
                1.0.. => format!("{share:.0} % · {}", megabytes(*memory)),
                _ => megabytes(*memory),
            }),
            tone: match memory {
                2_097_152.. => Tone::Wait,
                _ => Tone::Plain,
            },
            to: Some(Link::Item(ItemId::new(format!("app:{place}")))),
        }
    });
    let count = paths::count(apps.len(), "app");
    Doc::of([Block::Rows {
        title: Some(format!("{count} in {}", megabytes(all))),
        rows: rows.collect(),
    }])
}

impl Launcher {
    fn show(&self, item: &Item, cancel: &Cancel) -> Option<Doc> {
        const SHOWN: usize = 8;
        let bundle = bundle_of(item)?;
        let fact =
            |sign: &str, text: String| Fact { icon: Some(Icon::Glyph(sign.to_string())), text };
        let mut facts = Vec::new();
        let known = |key: &str| item.facts.get(key).cloned();
        facts.extend(known("version").map(|text| fact("\u{f02b}", text)));
        facts.extend(known("category").map(|text| fact("\u{f07c}", text)));
        facts.extend(known("dock").map(|text| fact("\u{f005}", format!("Dock {text}"))));
        let used = item.opened.map(|time| format!("opened {}", paths::ago(time)));
        facts.extend(used.map(|text| fact("\u{f017}", text)));
        let said = programs(cancel);
        let all = processes(&said, bundle);
        let mut blocks = vec![Block::Facts { facts }];
        if !all.is_empty() {
            let memory = all.iter().map(|(_, memory, _)| memory).sum::<u64>();
            let share = all.iter().map(|(_, _, share)| share).sum::<f32>();
            let heavy = memory > 2 * 1024 * 1024;
            let mut rows = vec![Row {
                icon: Some(Icon::Glyph("\u{f0e4}".to_string())),
                text: format!("{} in use", megabytes(memory)),
                about: Some(format!("{share:.0} % of a processor")),
                tone: if heavy { Tone::Wait } else { Tone::Good },
                to: None,
            }];
            rows.extend(all.iter().take(SHOWN).map(|(name, memory, share)| Row {
                icon: None,
                text: name.clone(),
                about: Some(match share {
                    0.5.. => format!("{} · {share:.0} %", megabytes(*memory)),
                    _ => megabytes(*memory),
                }),
                tone: Tone::Plain,
                to: None,
            }));
            let title = paths::count(all.len(), "running part");
            blocks.push(Block::Rows { title: Some(title), rows });
        } else {
            blocks.push(Block::Note { text: "It does not run now. Enter starts it.".to_string() });
        }
        Some(Doc::of(blocks))
    }
}

impl Plugin for Launcher {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Applications".to_string(),
            about: "The apps of this Mac: open, hide, quit".to_string(),
            icon: Some(Icon::App("com.apple.launchpad.launcher".to_string())),
            source: Some(json!({ "type": "object", "properties": {} })),
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let all = bundles();
        let (running, dock) = (running(), dock(&sink.cancel));
        let used = last_used(&all, &sink.cancel);
        let mut shelf = Item::new(ItemId::new(SHELF), kind::SHELF, "Apps");
        shelf.about = Some("The apps of this Mac".to_string());
        shelf.icon = Some(Icon::App("/System/Applications/Apps.app".to_string()));
        let apps = all.iter().zip(used).map(|(path, used)| {
            let runs = running.contains(path);
            item_of(path, runs, used, dock.get(path).copied())
        });
        sink.put(Batch::Put(std::iter::once(shelf).chain(apps).collect()));
        sink.put(Batch::Complete);
        sink.done(Ok(()));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let shelf = item.id.as_str() == SHELF;
        let tab = (shelf || bundle_of(item).is_some()).then(|| Tab {
            id: ABOUT.to_string(),
            title: if shelf { "Running" } else { "App" }.to_string(),
            icon: Some(Icon::Glyph("\u{f0e4}".to_string())),
            rank: 60,
            ..Tab::default()
        });
        tab.into_iter().collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        if item.id.as_str() == SHELF {
            sink.put(overview(&sink.cancel));
        } else if let Some(doc) = self.show(item, &sink.cancel) {
            sink.put(doc);
        }
        sink.done(Ok(()));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if bundle_of(item).is_none() {
            return Vec::new();
        }
        let runs = item.is(flag::RUNNING);
        let ranked = |rank: i32, id: &str, label: &str, icon: &str| Action {
            rank,
            ..Action::new(id, label, icon)
        };
        let open = if runs { "Go to" } else { "Open" };
        let mut actions = vec![Action {
            icon: item.icon.clone(),
            ..ranked(1000, "open", &format!("{open} {}", item.name), "")
        }];
        if runs {
            actions.push(ranked(900, "hide", "Hide its windows", "\u{f070}"));
            // Such an app starts again at once, and nothing else shows files.
            if item.name != "Finder" {
                actions.push(Action { stay: true, ..ranked(890, "quit", "Quit", "\u{f011}") });
            }
            actions.push(Action {
                stay: true,
                ..ranked(880, "restart", "Quit and open again", "\u{f021}")
            });
            actions.push(Action {
                stay: true,
                confirm: Some(format!("End {} at once? What it did not save is lost.", item.name)),
                ..ranked(500, "kill", "Force quit", "\u{f00d}")
            });
        }
        actions.push(ranked(600, "reveal", "Show in Finder", "\u{f07b}"));
        actions.push(ranked(400, "copy", "Copy path", "\u{f0c5}"));
        actions
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let Some((item, path)) = item.and_then(|item| Some((item, bundle_of(item)?))) else {
            return sink.done(Err(Problem::new("This is no app")));
        };
        sink.done(act(item, path, action).map(|outcome| sink.put(Step::Finished(outcome))));
    }
}

fn start(path: &Path) -> Result<Effect, Problem> {
    let gone =
        || Problem::new("The app is gone").because(format!("{} is not there", path.display()));
    if !path.exists() {
        return Err(gone());
    }
    let url = url::Url::from_directory_path(path).map_err(|()| gone())?;
    Ok(Effect::OpenUrl(url.to_string()))
}

fn act(item: &Item, path: &Path, action: &str) -> Result<Outcome, Problem> {
    let then = |effect| Outcome { then: Some(effect), ..Outcome::default() };
    let name = &item.name;
    let app = || app_of(path).ok_or_else(|| Problem::new(format!("{name} does not run any more")));
    let refused = |what: &str| Problem::new(format!("{name} did not {what}"));
    let say = |text: String| Outcome { say: text, ..Outcome::default() };
    match action {
        "open" => start(path).map(then),
        "hide" => match app()?.hide() {
            true => Ok(Outcome::default()),
            false => Err(refused("hide")),
        },
        // It may ask to save something first, so nobody knows yet when it ends.
        "quit" => match app()?.terminate() {
            true => Ok(say(format!("{name} quits"))),
            false => Err(refused("quit")),
        },
        "kill" => match app()?.forceTerminate() {
            true => Ok(say(format!("{name} ended"))),
            false => Err(refused("end")),
        },
        "restart" => {
            if !app()?.terminate() {
                return Err(refused("quit"));
            }
            let begin = Instant::now();
            while running().contains(path) {
                if begin.elapsed() > GOODBYE {
                    return Err(refused("quit in time")
                        .because("It may ask you to save something. Nothing was forced."));
                }
                thread::sleep(Duration::from_millis(100));
            }
            start(path).map(then)
        }
        "reveal" => Ok(then(Effect::Launch {
            program: "/usr/bin/open".to_string(),
            args: vec!["-R".to_string(), path.to_string_lossy().into_owned()],
            folder: None,
        })),
        "copy" => Ok(then(Effect::Copy(path.to_string_lossy().into_owned()))),
        _ => Err(Problem::new("An app cannot do that")),
    }
}

/// Look again when an app starts or ends.
pub fn follow(host: &Arc<Host>) {
    let host = Arc::downgrade(host);
    let work = move || {
        let mut before = None;
        loop {
            thread::sleep(BEAT);
            let Some(host) = host.upgrade() else { return };
            if !has_source(&host, ID) {
                continue;
            }
            // Helpers without a window come and go all the time.
            let now = running().into_iter().filter(|path| listed(path));
            let now = now.collect::<BTreeSet<_>>();
            if before.as_ref().is_some_and(|before| *before != now) {
                host.refresh_plugin(ID);
            }
            before = Some(now);
        }
    };
    let thread = thread::Builder::new().name("navgator-apps".to_string());
    thread.spawn(work).expect("the system starts a thread");
}

fn listed(path: &Path) -> bool {
    FOLDERS.iter().filter_map(|text| paths::full(text)).any(|folder| path.starts_with(folder))
}

pub(crate) fn has_source(host: &Host, plugin: &str) -> bool {
    let config = host.config();
    let mut sources = config.sources.iter();
    sources.any(|source| source.plugin == plugin && !source.off)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_of_spotlight() {
        assert_eq!(time("1970-01-01 00:00:00 +0000"), Some(0));
        assert_eq!(time("2024-02-29 12:00:01 +0000"), Some(1_709_208_001));
        assert_eq!(time("2026-12-28 14:51:47 +0000"), Some(1_798_469_507));
        assert_eq!(time("(null)"), None);
    }

    #[test]
    fn the_dock_counts_from_finder() {
        let said = r#"
            "file-data" = {
                "_CFURLString" = "file:///Applications/Tide%20Chart.app/";
                "_CFURLStringType" = 15;
            };
                "_CFURLString" = "file:///Applications/Ferry.app/";"#;
        let dock = in_dock(said);
        assert_eq!(dock.len(), 3);
        assert_eq!(dock[Path::new("/Applications/Tide Chart.app")], 2);
        assert_eq!(dock[Path::new("/Applications/Ferry.app")], 3);
    }

    #[test]
    fn only_the_parts_of_this_app_count() {
        let said = "  2048   0.0 /Applications/Tide.app/Contents/MacOS/Tide\n\
                    4096  12.5 /Applications/Tide.app/Contents/Frameworks/Tide Helper.app/x/Tide Helper\n\
                    9999   1.0 /Applications/Tidepool.app/Contents/MacOS/Tidepool\n";
        let all = processes(said, Path::new("/Applications/Tide.app"));
        assert_eq!(all, [("Tide Helper".to_string(), 4096, 12.5), ("Tide".to_string(), 2048, 0.0)]);
        assert_eq!(megabytes(3 * 1024 * 1024), "3.0 GB");
    }

    #[test]
    fn an_app_that_runs_can_quit() {
        let ids = |runs| {
            let item = item_of(Path::new("/x/Tide.app"), runs, None, None);
            let actions = Launcher::default().actions(&item);
            actions.into_iter().map(|one| one.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(false), ["open", "reveal", "copy"]);
        assert!(ids(true).contains(&"quit".to_string()));
    }
}
