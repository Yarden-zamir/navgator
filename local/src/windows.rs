//! The windows of all apps: put the front one somewhere, or go to another one.

mod place;

use crate::{
    access::{self, Pair, Value},
    tools::{item, list, plain, unknown, COMMAND, COMMAND_SIGN},
};
use navgator_core::{
    item::{Icon, Item, Tier},
    plugin::{Action, Batch, Info, Kind, News, Outcome, Plugin, Scan, Sink, Step, Values},
    problem::Problem,
    sync::Held,
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplicationActivationPolicy, NSScreen, NSWorkspace};
use place::{Frame, Move, Side};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value as Json};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

const ID: &str = "windows";
const WINDOW: &str = "window";
const PREFIX: &str = "window:";
/// So many windows remember where they were.
const REMEMBERED: usize = 200;

/// The id, the name, other words for it, its sign, and what it does.
type Command = (&'static str, &'static str, &'static str, &'static str, Move);

const fn part(left: u8, right: u8, top: u8, bottom: u8) -> Move {
    Move::Part([left, right, top, bottom])
}

const ALL: &[Command] = &[
    ("left-half", "Window to the left half", "left", "\u{f0a8}", Move::Half(Side::Left)),
    ("right-half", "Window to the right half", "right", "\u{f0a9}", Move::Half(Side::Right)),
    ("top-half", "Window to the top half", "up", "\u{f0aa}", Move::Half(Side::Top)),
    ("bottom-half", "Window to the bottom half", "down", "\u{f0ab}", Move::Half(Side::Bottom)),
    ("maximize", "Window as large as the screen", "maximize full", "\u{f065}", part(0, 12, 0, 12)),
    (
        "reasonable",
        "Window in a reasonable size",
        "reasonable normal",
        "\u{f2d0}",
        Move::Reasonable,
    ),
    ("center", "Window to the middle", "center", "\u{f05b}", Move::Center),
    ("larger", "Window a little larger", "grow bigger", "\u{f067}", Move::Larger),
    ("smaller", "Window a little smaller", "shrink", "\u{f068}", Move::Smaller),
    ("top-left", "Window to the top left quarter", "corner", "\u{f2d0}", part(0, 6, 0, 6)),
    ("top-right", "Window to the top right quarter", "corner", "\u{f2d0}", part(6, 12, 0, 6)),
    ("bottom-left", "Window to the bottom left quarter", "corner", "\u{f2d0}", part(0, 6, 6, 12)),
    (
        "bottom-right",
        "Window to the bottom right quarter",
        "corner",
        "\u{f2d0}",
        part(6, 12, 6, 12),
    ),
    ("first-third", "Window to the first third", "left", "\u{f0db}", part(0, 4, 0, 12)),
    ("middle-third", "Window to the middle third", "center", "\u{f0db}", part(4, 8, 0, 12)),
    ("last-third", "Window to the last third", "right", "\u{f0db}", part(8, 12, 0, 12)),
    ("first-two-thirds", "Window to the first two thirds", "left", "\u{f0db}", part(0, 8, 0, 12)),
    ("last-two-thirds", "Window to the last two thirds", "right", "\u{f0db}", part(4, 12, 0, 12)),
    ("next-screen", "Window to the next screen", "display monitor", "\u{f108}", Move::Screen(1)),
    (
        "last-screen",
        "Window to the previous screen",
        "display monitor",
        "\u{f108}",
        Move::Screen(-1),
    ),
    ("back", "Window back to where it was", "restore undo", "\u{f0e2}", Move::Back),
];

#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// Space around each window and between two of them, in points
    gap: u16,
}

/// What a window went through.
#[derive(Clone, Debug)]
struct Past {
    /// Where it was before the first move.
    before: Frame,
    last: Move,
    step: usize,
    /// Where it stood after that move. The user can have moved it since.
    after: Frame,
}

#[derive(Default)]
pub struct Windows {
    settings: Mutex<Settings>,
    past: Mutex<HashMap<u32, Past>>,
    news: OnceLock<News>,
}

fn frame_of(window: &Value) -> Option<Frame> {
    let (corner, size) = window.frame()?;
    Some(Frame::new(corner.x, corner.y, size.x, size.y))
}

/// The screens without the menu bar and the Dock, from the left.
fn screens() -> Vec<Frame> {
    // SAFETY: AppKit wants its windows on the main thread. This only reads the
    // numbers of the screens, which it hands out as a copy.
    let marker = unsafe { MainThreadMarker::new_unchecked() };
    let all = NSScreen::screens(marker);
    // AppKit counts from the lower left corner of the first screen, upwards.
    let height = all.iter().next().map_or(0., |first| first.frame().size.height);
    let frames = all.iter().map(|screen| {
        let frame = screen.visibleFrame();
        let (corner, size) = (frame.origin, frame.size);
        Frame::new(corner.x, height - corner.y - size.height, size.width, size.height)
    });
    let mut frames = frames.collect::<Vec<_>>();
    frames.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    frames
}

/// The panel takes the keyboard and not the front, so this is the app of the
/// user also while they look at the panel.
pub(crate) fn front() -> Option<(i32, Option<String>)> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let bundle = app.bundleURL().and_then(|url| url.path()).map(|path| path.to_string());
    Some((app.processIdentifier(), bundle))
}

fn front_window() -> Option<Value> {
    let app = Value::app(front()?.0)?;
    app.get("AXFocusedWindow").or_else(|| app.get("AXMainWindow"))
}

fn windows_of(app: &Value) -> Vec<Value> {
    app.get("AXWindows").map(|windows| windows.list()).unwrap_or_default()
}

/// What another app shows in its windows, the front one first.
fn open_windows() -> Vec<Item> {
    let mine = std::process::id() as i32;
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    let apps = apps.iter().filter(|app| {
        app.activationPolicy() == NSApplicationActivationPolicy::Regular
            && app.processIdentifier() != mine
    });
    let mut items = Vec::new();
    for app in apps {
        let name = app.localizedName().map(|name| name.to_string()).unwrap_or_default();
        let bundle = app.bundleURL().and_then(|url| url.path()).map(|path| path.to_string());
        let pid = app.processIdentifier();
        let Some(own) = Value::app(pid) else { continue };
        for window in windows_of(&own) {
            let about = window.all(&["AXTitle", "AXSubrole", "AXMinimized"]);
            let text = |at: usize| about.get(at).and_then(Value::text).unwrap_or_default();
            let (title, sort) = (text(0), text(1));
            let Some(number) = window.window().filter(|_| sort == "AXStandardWindow") else {
                continue;
            };
            let shown = if title.is_empty() { &name } else { &title };
            let mut one = item(format!("{PREFIX}{pid}:{number}"), WINDOW, shown, "\u{f2d0}");
            if let Some(bundle) = &bundle {
                one.icon = Some(Icon::App(bundle.clone()));
                one.on = vec![format!("app:{bundle}")];
            }
            one.tier = Tier::Here;
            one.about = Some(name.clone());
            if about.get(2).and_then(Value::yes) == Some(true) {
                one.flags.insert("minimized".to_string());
            }
            items.push(one);
        }
    }
    items
}

fn window_of(item: &Item) -> Option<(Value, Value)> {
    let (pid, number) = item.id.as_str().strip_prefix(PREFIX)?.split_once(':')?;
    let (pid, number) = (pid.parse().ok()?, number.parse::<u32>().ok()?);
    let app = Value::app(pid)?;
    let window = windows_of(&app).into_iter().find(|window| window.window() == Some(number))?;
    Some((app, window))
}

fn go(app: &Value, window: &Value) -> bool {
    window.set_yes("AXMinimized", false);
    window.set_yes("AXMain", true);
    let raised = window.press("AXRaise");
    app.set_yes("AXFrontmost", true) || raised
}

impl Windows {
    /// Move it, and remember where it was.
    fn put(&self, window: &Value, what: Move) -> Result<(), Problem> {
        let no = |why: &str| Problem::new("The window did not move").because(why);
        let now = frame_of(window).ok_or_else(|| no("Its app does not say where it is"))?;
        if window.get("AXFullScreen").and_then(|full| full.yes()) == Some(true) {
            return Err(no("It is in full screen"));
        }
        let number = window.window().unwrap_or_default();
        let mut all = self.past.held();
        let past = all.get(&number).filter(|past| past.after.is_near(&now)).cloned();
        let step = match &past {
            Some(past) if past.last == what => past.step + 1,
            _ => 0,
        };
        let new = match (what, all.get(&number)) {
            (Move::Back, past) => past.map(|past| past.before),
            _ => place::place(what, now, &screens(), f64::from(self.settings.held().gap), step),
        };
        let Some(new) = new else {
            return Err(no(match what {
                Move::Back => "Navgator did not move it before",
                _ => "There is no other screen",
            }));
        };
        let (corner, size) = (Pair { x: new.x, y: new.y }, Pair { x: new.w, y: new.h });
        if !window.put(corner, size) {
            return Err(no("Its app does not allow it"));
        }
        if what == Move::Back {
            all.remove(&number);
            return Ok(());
        }
        if all.len() >= REMEMBERED {
            all.clear();
        }
        // An app can have a smallest size, so what counts is where it is now.
        let after = frame_of(window).unwrap_or(new);
        let before = past.map_or(now, |past| past.before);
        all.insert(number, Past { before, last: what, step, after });
        Ok(())
    }
}

fn command_of(item: &Item) -> Option<&'static Command> {
    let id = item.id.as_str().strip_prefix("windows:")?;
    ALL.iter().find(|command| command.0 == id)
}

impl Plugin for Windows {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Windows".to_string(),
            about: "Put the front window somewhere, or go to any other one".to_string(),
            icon: Icon::glyph("\u{f2d2}"),
            source: plain(),
            settings: Some(json!(schemars::schema_for!(Settings))),
            kinds: vec![
                Kind::new(WINDOW, "Window", "\u{f2d0}"),
                Kind::new(COMMAND, "Command", COMMAND_SIGN),
            ],
            private: true,
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Json) -> Result<(), Problem> {
        let settings = serde_json::from_value::<Option<Settings>>(settings.clone())
            .map_err(|error| Problem::new("[plugins.windows] is wrong").because(error))?;
        *self.settings.held() = settings.unwrap_or_default();
        Ok(())
    }

    fn follow(&self, news: News) {
        // Only the app calls this, and once.
        let _ = self.news.set(news);
    }

    fn shown(&self) {
        // Titles change all day, and nobody sees it before now.
        if let Some(news) = self.news.get() {
            news.refresh();
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let commands = ALL.iter().map(|(id, name, words, sign, _)| {
            let mut item = item(format!("windows:{id}"), COMMAND, name, sign);
            item.facts.insert("holds".to_string(), (*words).to_string());
            item
        });
        let windows = if access::is_allowed(false) { open_windows() } else { Vec::new() };
        list(commands.chain(windows).collect(), &sink);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if let Some((_, name, _, sign, _)) = command_of(item) {
            return vec![Action::new("run", name, sign).rank(1000)];
        }
        if item.kind != WINDOW {
            return Vec::new();
        }
        vec![
            Action::new("go", "Go to the window", "\u{f08e}").rank(1000),
            Action::new("close", "Close the window", "\u{f00d}").rank(900),
        ]
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let work = || {
            let item = item.ok_or_else(unknown)?;
            access::need()?;
            if let Some((.., what)) = command_of(item) {
                let window = front_window().ok_or_else(|| {
                    Problem::new("No window moved").because("The app in front has none")
                })?;
                return self.put(&window, *what);
            }
            let gone = || Problem::new("The window is not there any more");
            let (app, window) = window_of(item).ok_or_else(gone)?;
            let done = match action {
                "close" => window.get("AXCloseButton").is_some_and(|close| close.press("AXPress")),
                _ => go(&app, &window),
            };
            done.then_some(()).ok_or_else(|| Problem::new("The app does not answer"))
        };
        sink.finish(work().map(|()| Outcome::default()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn each_command_has_an_item_of_its_own() {
        let ids = ALL.iter().map(|command| command.0).collect::<HashSet<_>>();
        assert_eq!(ids.len(), ALL.len());
        let windows = Windows::default();
        for (id, ..) in ALL {
            let item = item(format!("windows:{id}"), COMMAND, id, "");
            assert_eq!(windows.actions(&item).len(), 1, "{id}");
        }
        assert!(windows.actions(&item("system:lock".to_string(), COMMAND, "Lock", "")).is_empty());
    }

    /// Moves the first window of a program that you choose:
    /// `NAVGATOR_PID=1 cargo test -p navgator-local real_window -- --ignored`
    #[test]
    #[ignore = "it moves a real window"]
    fn a_real_window_goes_there_and_back() {
        let pid = std::env::var("NAVGATOR_PID").expect("a program").parse().expect("a number");
        let app = Value::app(pid).expect("it runs");
        let window = windows_of(&app).into_iter().next().expect("it has a window");
        let windows = Windows::default();
        let start = frame_of(&window).expect("a place");
        let screen = screens()[place::screen_of(&start, &screens())];
        let mut widths = Vec::new();
        for what in [Move::Half(Side::Left), Move::Half(Side::Left), Move::Reasonable] {
            windows.put(&window, what).expect("it moves");
            std::thread::sleep(std::time::Duration::from_millis(400));
            let now = frame_of(&window).expect("a place");
            println!("{what:?}: {now:?} on {screen:?}");
            widths.push((now.w / screen.w * 12.).round());
        }
        assert_eq!(widths[..2], [6., 4.], "a half, then a third");
        windows.put(&window, Move::Back).expect("it goes back");
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(frame_of(&window).expect("a place").is_near(&start));
    }

    #[test]
    fn a_window_that_is_gone_is_found_nowhere() {
        for id in ["window:", "window:x:1", "window:-1:7", "app:/Tide.app"] {
            assert!(window_of(&item(id.to_string(), WINDOW, "Tide", "")).is_none(), "{id}");
        }
    }
}
