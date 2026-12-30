//! The menus of the app in front, to find a command by its name.
//!
//! An app answers for each menu, and that takes it a moment. So nobody asks
//! before the user searches in them.

use crate::{
    access::{self, Value},
    tools::{found, item, list, plain, unknown, COMMAND, COMMAND_SIGN},
    windows::front,
};
use navgator_core::{
    item::{Icon, Item},
    plugin::{Action, Batch, Effect, Info, Kind, Outcome, Plugin, Scan, Sink, Step, Values},
    problem::Problem,
    query::{Query, Test},
    sync::Held,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const ID: &str = "menus";
const ENTRY: &str = "menu";
const SEARCH: &str = "menus:search";
const BETWEEN: &str = " \u{203a} ";
/// A browser has its whole history in a menu.
const DEEP: usize = 8;
const SIDE: usize = 200;
const ALL: usize = 4_000;
const PATIENCE: Duration = Duration::from_millis(1_500);
const SHOWN: usize = 60;

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    /// `["File", "Export", "As PDF"]`
    path: Vec<String>,
    keys: Option<String>,
}

/// The menus of one app, as they were when someone asked first.
struct Menus {
    pid: i32,
    bundle: Option<String>,
    entries: Vec<Entry>,
}

#[derive(Default)]
pub struct Search {
    known: Mutex<Option<Arc<Menus>>>,
}

/// How the keys of an entry are written. The numbers are those of macOS.
fn keys(letter: &str, mods: i64) -> Option<String> {
    let signs = [(4, "\u{2303}"), (2, "\u{2325}"), (1, "\u{21e7}")];
    let mut keys =
        signs.iter().filter(|(bit, _)| mods & bit != 0).map(|(_, sign)| *sign).collect::<String>();
    if mods & 8 == 0 {
        keys.push('\u{2318}');
    }
    let letter = letter.trim();
    (!letter.is_empty() && !letter.contains(char::is_control)).then(|| keys + letter)
}

const ASKED: &[&str] =
    &["AXTitle", "AXEnabled", "AXMenuItemCmdChar", "AXMenuItemCmdModifiers", "AXChildren"];

/// Walk through the menus without opening any of them.
fn walk(menu: &Value, path: &mut Vec<String>, until: Instant, entries: &mut Vec<Entry>) {
    if path.len() >= DEEP {
        return;
    }
    let children = menu.get("AXChildren").map(|all| all.list()).unwrap_or_default();
    let mut side = 0;
    for child in children {
        if entries.len() >= ALL || side >= SIDE || Instant::now() > until {
            return;
        }
        let about = child.all(ASKED);
        let title = about.first().and_then(Value::text).unwrap_or_default();
        // A line between two groups has no name.
        if title.trim().is_empty() {
            continue;
        }
        path.push(title.trim().to_string());
        let below = about.get(4).map(Value::list).unwrap_or_default();
        if below.is_empty() {
            if about.get(1).and_then(Value::yes) != Some(false) {
                let letter = about.get(2).and_then(Value::text).unwrap_or_default();
                let mods = about.get(3).and_then(Value::number).unwrap_or_default();
                entries.push(Entry { path: path.clone(), keys: keys(&letter, mods) });
                side += 1;
            }
        } else {
            below.iter().for_each(|menu| walk(menu, path, until, entries));
        }
        path.pop();
    }
}

fn read(pid: i32) -> Vec<Entry> {
    let Some(bar) = Value::app(pid).and_then(|app| app.get("AXMenuBar")) else { return Vec::new() };
    let mut entries = Vec::new();
    let until = Instant::now() + PATIENCE;
    let menus = bar.get("AXChildren").map(|all| all.list()).unwrap_or_default();
    // The first one is that of macOS, and it is the same in each app.
    for menu in menus.iter().skip(1) {
        let Some(title) = menu.get("AXTitle").and_then(|title| title.text()) else { continue };
        let mut path = vec![title];
        let inside = menu.get("AXChildren").map(|all| all.list()).unwrap_or_default();
        inside.iter().for_each(|menu| walk(menu, &mut path, until, &mut entries));
    }
    entries
}

/// Choose the first entry with one of these names, right below a menu. `None`
/// when the app has none, or it is off now.
pub(crate) fn choose(pid: i32, names: &[&str]) -> Option<()> {
    let bar = Value::app(pid)?.get("AXMenuBar")?;
    for menu in bar.get("AXChildren")?.list().iter().skip(1) {
        let inside = menu.get("AXChildren").map(|all| all.list()).unwrap_or_default();
        let entries = inside.iter().filter_map(|menu| menu.get("AXChildren"));
        for entry in entries.flat_map(|all| all.list()) {
            let about = entry.all(&["AXTitle", "AXEnabled"]);
            let title = about.first().and_then(Value::text).unwrap_or_default();
            if names.contains(&title.trim()) && about.get(1).and_then(Value::yes) == Some(true) {
                entry.press("AXPress");
                return Some(());
            }
        }
    }
    None
}

/// Go the same way again: the menu can be another one by now.
fn press(pid: i32, path: &[String]) -> Option<()> {
    let mut at = Value::app(pid)?.get("AXMenuBar")?;
    let mut parts = path.iter().peekable();
    while let Some(part) = parts.next() {
        let named = |one: &Value| {
            one.get("AXTitle").and_then(|title| title.text()).is_some_and(|it| it.trim() == part)
        };
        let next = at.get("AXChildren")?.list().into_iter().find(named)?;
        if parts.peek().is_none() {
            if next.get("AXEnabled").and_then(|yes| yes.yes()) == Some(false) {
                return None;
            }
            // One that opens a question answers only after it.
            next.press("AXPress");
            return Some(());
        }
        // Between an entry and those below it, there is the menu itself.
        at = next.get("AXChildren")?.list().into_iter().next()?;
    }
    None
}

fn items(menus: &Menus, words: &[String]) -> Vec<Item> {
    let fits = |entry: &&Entry| {
        let small = entry.path.join(" ").to_lowercase();
        words.iter().all(|word| small.contains(word.as_str()))
    };
    let items = menus.entries.iter().filter(fits).take(SHOWN).map(|entry| {
        let (name, above) = entry.path.split_last().expect("an entry has a name");
        let id = format!("menu:{}:{}", menus.pid, entry.path.join(BETWEEN));
        let mut item = item(id, ENTRY, name, "\u{f0c9}");
        item.icon = menus.bundle.clone().map(Icon::App).or(item.icon);
        let place = above.join(BETWEEN);
        item.facts.insert("holds".to_string(), place.clone());
        item.about = Some(match &entry.keys {
            Some(keys) => format!("{place} \u{b7} {keys}"),
            None => place,
        });
        item
    });
    items.collect()
}

impl Search {
    fn menus(&self) -> Option<Arc<Menus>> {
        let (pid, bundle) = front()?;
        let mut known = self.known.held();
        if let Some(menus) = known.as_ref().filter(|menus| menus.pid == pid) {
            return Some(Arc::clone(menus));
        }
        let menus = Arc::new(Menus { pid, bundle, entries: read(pid) });
        *known = Some(Arc::clone(&menus));
        Some(menus)
    }
}

impl Plugin for Search {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Menus".to_string(),
            about: "Everything in the menus of the app in front, by its name".to_string(),
            icon: Icon::glyph("\u{f0c9}"),
            source: plain(),
            kinds: vec![
                Kind::new(ENTRY, "Menu", "\u{f0c9}"),
                Kind::new(COMMAND, "Command", COMMAND_SIGN),
            ],
            near: true,
            private: true,
            ..Info::default()
        }
    }

    fn shown(&self) {
        *self.known.held() = None;
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        let Some(text) = &scan.search else {
            let mut search =
                item(SEARCH.to_string(), COMMAND, "Search the menus of the app", "\u{f0c9}");
            search.facts.insert("holds".to_string(), "menu bar items command".to_string());
            return list(vec![search], &sink);
        };
        let query = Query::parse(text);
        let only = query.terms.iter().any(|term| !term.not && term.test.asks("in:", ID));
        if !only {
            return sink.done(Ok(()));
        }
        if !access::is_allowed(false) {
            return sink.done(access::need());
        }
        let words = query.terms.iter().filter_map(|term| match &term.test {
            Test::Text { text, .. } if !term.not => Some(text.to_lowercase()),
            _ => None,
        });
        let words = words.collect::<Vec<_>>();
        found(self.menus().map(|menus| items(&menus, &words)).unwrap_or_default(), &sink);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        match item.kind.as_str() {
            ENTRY => vec![Action::new("press", "Choose it", "\u{f0a6}").rank(1000)],
            _ if item.id.as_str() == SEARCH => {
                vec![Action::new("search", "Search the menus", "\u{f002}").rank(1000)]
            }
            _ => Vec::new(),
        }
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        if action == "search" {
            let search = Effect::Search(format!("in:{ID}"));
            return sink.finish(Ok(Outcome::default().then(search)));
        }
        let work = || {
            let id = item.and_then(|item| item.id.as_str().strip_prefix("menu:"));
            let (pid, path) = id.and_then(|id| id.split_once(':')).ok_or_else(unknown)?;
            let path = path.split(BETWEEN).map(str::to_string).collect::<Vec<_>>();
            access::need()?;
            pid.parse().ok().and_then(|pid| press(pid, &path)).ok_or_else(|| {
                Problem::new("The menu does not have this now")
                    .because("The app changed it, or it is off at the moment.")
            })
        };
        sink.finish(work().map(|()| Outcome::default()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menus() -> Menus {
        let entry = |path: &[&str], keys: Option<&str>| Entry {
            path: path.iter().map(|part| (*part).to_string()).collect(),
            keys: keys.map(str::to_string),
        };
        let entries = vec![
            entry(&["File", "Export", "As PDF"], None),
            entry(&["File", "Print"], Some("\u{2318}P")),
            entry(&["Tide", "Export the tide"], None),
        ];
        Menus { pid: 7, bundle: None, entries }
    }

    #[test]
    fn words_are_in_the_entry_or_in_the_menus_above() {
        let find = |words: &[&str]| {
            let words = words.iter().map(|word| (*word).to_string()).collect::<Vec<_>>();
            items(&menus(), &words).into_iter().map(|item| item.name).collect::<Vec<_>>()
        };
        assert_eq!(find(&["export"]), ["As PDF", "Export the tide"]);
        assert_eq!(find(&["file", "pdf"]), ["As PDF"]);
        assert_eq!(find(&[]).len(), 3);
        let print = &items(&menus(), &["print".to_string()])[0];
        assert_eq!(print.about.as_deref(), Some("File \u{b7} \u{2318}P"));
        assert_eq!(print.id.as_str(), "menu:7:File \u{203a} Print");
    }

    /// `cargo test --release -p navgator-local real_menus -- --ignored --nocapture`
    #[test]
    #[ignore = "it reads the menus of the app in front"]
    fn the_real_menus_come_in_time() {
        let start = Instant::now();
        let menus = Search::default().menus().expect("an app in front");
        let with_keys = menus.entries.iter().filter(|entry| entry.keys.is_some()).count();
        println!("{} entries, {with_keys} with keys, {:?}", menus.entries.len(), start.elapsed());
        assert!(menus.entries.len() > 10 && with_keys > 3);
        assert!(start.elapsed() < PATIENCE * 2);
    }

    #[test]
    fn keys_are_written_as_macos_does() {
        assert_eq!(keys("S", 0).as_deref(), Some("\u{2318}S"));
        assert_eq!(keys("S", 1 | 2).as_deref(), Some("\u{2325}\u{21e7}\u{2318}S"));
        assert_eq!(keys("T", 4 | 8).as_deref(), Some("\u{2303}T"));
        assert_eq!(keys("", 0), None);
    }
}
