//! The places of the Dock, each with a key if the user wants. `dockctl` shows
//! which one it goes to. It knows the apps that stay in the Dock, and the Dock
//! itself knows what else runs.

// spec: docs/specs/other-apps.md

use super::{item, list, plain, unknown};
use crate::{
    access::{self, Value as Element},
    awake::Awake,
    paths,
    run::{self, End, Task},
};
use navgator_core::{
    item::{Icon, Item},
    plugin::{Action, Batch, Effect, Info, Kind, News, Outcome, Plugin, Scan, Sink, Step, Values},
    problem::Problem,
    sync::Held,
};
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    ops::RangeInclusive,
    path::Path,
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const ID: &str = "dock";
const PLACE: &str = "dock";
const PROGRAM: &str = "dockctl";
/// It stays in the Dock, so `dockctl` can go there alone.
const PINNED: &str = "pinned";
/// So many always exist, for the keys F1 to F10.
const ALWAYS: usize = 10;
/// For all that the Dock is asked, but the last answer.
const PATIENCE: Duration = Duration::from_millis(250);

/// What dockctl takes. With anything else it would not switch at all.
const TIMES: RangeInclusive<u32> = 50..=60_000;

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
enum Theme {
    /// A dark pill with a blue glow.
    GlassPill,
    /// A badge over each app of the Dock.
    SlotStrip,
    /// Yellow and black, with a hard shadow.
    NeoBrutalist,
}

impl Theme {
    fn word(self) -> &'static str {
        match self {
            Self::GlassPill => "glass-pill",
            Self::SlotStrip => "slot-strip",
            Self::NeoBrutalist => "neo-brutalist",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// Show which app a key went to, above its place in the Dock. dockctl draws it with its helper dockctl-hud. Off passes --no-hud.
    #[schemars(title = "Popup (dockctl HUD)")]
    popup: bool,
    /// How the popup looks. Without one, dockctl takes its default, glass-pill.
    #[schemars(title = "Look of the popup (--theme)")]
    theme: Option<Theme>,
    /// A CSS file with a look of your own, such as ~/dock.css. It is used in place of the look above, with --theme custom.
    #[schemars(title = "Your own look (--custom-css)")]
    css: Option<String>,
    /// How long the popup stays, in milliseconds, from 50 to 60000. Without it, dockctl takes 550.
    #[schemars(title = "Time of the popup (--duration)")]
    duration: Option<u32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { popup: true, theme: None, css: None, duration: None }
    }
}

impl Settings {
    fn read(value: &Value) -> Result<Self, Problem> {
        let bad = |why: String| Problem::new("[plugins.dock] is wrong").because(why);
        let settings = serde_json::from_value::<Option<Self>>(value.clone())
            .map_err(|error| bad(error.to_string()))?
            .unwrap_or_default();
        if let Some(time) = settings.duration.filter(|time| !TIMES.contains(time)) {
            let (least, most) = (TIMES.start(), TIMES.end());
            return Err(bad(format!("duration is {time}, and can be from {least} to {most}")));
        }
        if let Some(css) = settings.css.as_ref().filter(|css| paths::full(css).is_none()) {
            return Err(bad(format!("css is {css:?}, and must start with / or ~/")));
        }
        Ok(settings)
    }

    /// What dockctl is asked. It knows best what the user did not say.
    fn args(&self, place: usize, app: Option<&str>) -> Vec<String> {
        let mut args = vec!["switch".to_string(), place.to_string()];
        if let Some(app) = app {
            args.extend(["--app".to_string(), app.to_string()]);
        }
        if !self.popup {
            args.push("--no-hud".to_string());
            return args;
        }
        let mut say = |name: &str, value: String| args.extend([name.to_string(), value]);
        match (self.css.as_deref().and_then(paths::full), self.theme) {
            (Some(css), _) => {
                say("--theme", "custom".to_string());
                say("--custom-css", css.to_string_lossy().into_owned());
            }
            (None, Some(theme)) => say("--theme", theme.word().to_string()),
            (None, None) => {}
        }
        if let Some(time) = self.duration {
            say("--duration", time.to_string());
        }
        args
    }
}

#[derive(Default)]
pub struct Dock {
    settings: Mutex<Settings>,
    /// What the last scan saw.
    last: Arc<Mutex<Option<Vec<String>>>>,
    awake: Awake,
}

/// The apps that the Dock shows now, by their paths. `None` when it does not
/// say, or not all of it.
fn places() -> Option<Vec<String>> {
    if !access::is_allowed(false) {
        return None;
    }
    let until = Instant::now() + PATIENCE;
    let id = NSString::from_str("com.apple.dock");
    let dock = NSRunningApplication::runningApplicationsWithBundleIdentifier(&id).firstObject()?;
    let mut apps = Vec::new();
    for list in Element::app(dock.processIdentifier())?.get("AXChildren")?.list() {
        for one in list.get("AXChildren")?.list() {
            if Instant::now() > until {
                return None;
            }
            let about = one.all(&["AXSubrole", "AXURL"]);
            // Lines, folders, windows and the Trash are no places.
            if about.first()?.text().as_deref() == Some("AXApplicationDockItem") {
                apps.push(about.get(1)?.path()?);
            }
        }
    }
    (!apps.is_empty()).then_some(apps)
}

/// What the list says of each place. `seen` is what the Dock shows, and without
/// it `slots` has at least the apps that stay there.
fn items(slots: &[Slot], seen: Option<&[String]>) -> Vec<Item> {
    let count = seen.map_or(slots.len(), <[String]>::len).max(ALWAYS);
    let items = (1..=count).map(|place| {
        let slot = slots.iter().find(|slot| slot.slot == place);
        let app = match seen {
            Some(seen) => seen.get(place - 1).map(|path| {
                let name = Path::new(path).file_stem().unwrap_or_default();
                (name.to_string_lossy().into_owned(), Some(path.clone()))
            }),
            None => slot.map(|slot| (slot.name.clone(), slot.path.clone())),
        };
        let mut item = item(format!("dock:{place}"), PLACE, &format!("Dock {place}"), "\u{f108}");
        if slot.is_some() {
            item.flags.insert(PINNED.to_string());
        }
        match app {
            Some((name, path)) => {
                item.icon = path.map(Icon::App).or(item.icon);
                item.facts.insert("app".to_string(), name.clone());
                item.about = Some(name);
            }
            None => item.about = Some("Nothing is there now".to_string()),
        }
        item
    });
    items.collect()
}

/// The app to go to. `None` leaves it to `dockctl`, when the Dock says nothing
/// and the place is one of an app that stays.
fn app_at(
    place: usize,
    seen: Option<Vec<String>>,
    pinned: bool,
) -> Result<Option<String>, Problem> {
    match seen {
        Some(seen) => {
            let app = place.checked_sub(1).and_then(|at| seen.into_iter().nth(at));
            let empty = || Problem::new(format!("Nothing is at place {place} of the Dock"));
            app.map(Some).ok_or_else(empty)
        }
        None if pinned => Ok(None),
        None => {
            access::told()?;
            Err(Problem::new("The Dock does not say what is there").try_again())
        }
    }
}

#[derive(Deserialize)]
struct Slot {
    slot: usize,
    name: String,
    #[serde(default)]
    path: Option<String>,
}

impl Plugin for Dock {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Dock".to_string(),
            about: "Goes to the apps of the Dock by their place (dockctl switch)".to_string(),
            icon: Some(Icon::App("com.apple.dock".to_string())),
            source: plain(),
            settings: Some(json!(schemars::schema_for!(Settings))),
            kinds: vec![Kind::new(PLACE, "Place in the Dock", "")],
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = Settings::read(settings);
        // A popup with a mistake in it must not keep a key from its app.
        *self.settings.held() = settings.clone().unwrap_or_default();
        settings.map(|_| ())
    }

    fn follow(&self, news: News) {
        let last = Arc::clone(&self.last);
        self.awake.follow("navgator-dock", news, None, move |_| {
            let now = places();
            now.is_some() && *last.held() != now
        });
    }

    fn shown(&self) {
        self.awake.shown();
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let mut command = Command::new(PROGRAM);
        command.args(["list", "--json"]);
        let said = match Task::new(command, Duration::from_secs(10)).run() {
            Ok(said) => said,
            // Without the program there is nothing to bring, and nothing wrong.
            Err(End::Missing) => return list(Vec::new(), &sink),
            Err(_) => return sink.done(Err(Problem::new("dockctl does not list the Dock"))),
        };
        let slots = serde_json::from_slice::<Vec<Slot>>(&said);
        let slots = match slots {
            Ok(slots) => slots,
            Err(error) => {
                return sink.done(Err(Problem::new("Cannot read what dockctl says").because(error)))
            }
        };
        let seen = places();
        let items = items(&slots, seen.as_deref());
        *self.last.held() = seen;
        list(items, &sink);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.kind != PLACE {
            return Vec::new();
        }
        let label = format!("Go to {}", item.fact("app").unwrap_or(&item.name));
        vec![Action::new("go", &label, "\u{f08e}").rank(1000)]
    }

    fn run(&self, item: Option<&Item>, _: &str, _: &Values, sink: Sink<Step>) {
        let effect = item.ok_or_else(unknown).and_then(|item| {
            let place = item.id.as_str().strip_prefix("dock:");
            let place = place.and_then(|place| place.parse::<usize>().ok()).ok_or_else(unknown)?;
            let program = run::find(PROGRAM).ok_or_else(unknown)?;
            // Now, and not when the list was made: an app can have started.
            let app = app_at(place, places(), item.is(PINNED))?;
            Ok(Effect::Launch {
                program: program.to_string_lossy().into_owned(),
                args: self.settings.held().args(place, app.as_deref()),
                folder: None,
            })
        });
        sink.finish(effect.map(|effect| Outcome::default().then(effect)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/other-apps.md#11
    #[test]
    fn dockctl_hears_only_what_the_user_said() {
        let args =
            |settings: Value| Settings::read(&settings).expect("valid").args(3, None).join(" ");
        assert_eq!(args(Value::Null), "switch 3");
        assert_eq!(args(json!({ "popup": true })), "switch 3");
        assert_eq!(args(json!({ "popup": false, "theme": "slot-strip" })), "switch 3 --no-hud");
        for theme in ["glass-pill", "slot-strip", "neo-brutalist"] {
            assert_eq!(args(json!({ "theme": theme })), format!("switch 3 --theme {theme}"));
        }
        assert_eq!(
            args(json!({ "theme": "neo-brutalist", "duration": 550 })),
            "switch 3 --theme neo-brutalist --duration 550"
        );
        assert_eq!(
            args(json!({ "theme": "slot-strip", "css": "/tide/dock.css" })),
            "switch 3 --theme custom --custom-css /tide/dock.css"
        );
    }

    // spec: docs/specs/other-apps.md#12
    #[test]
    fn a_mistake_is_said_and_the_key_still_works() {
        let dock = Dock::default();
        for (wrong, word) in [
            (json!({ "duration": 5 }), "from 50 to 60000"),
            (json!({ "duration": 60_001 }), "from 50 to 60000"),
            (json!({ "css": "dock.css" }), "must start with"),
            (json!({ "theme": "tide" }), "tide"),
            (json!({ "colour": "red" }), "colour"),
        ] {
            let problem = dock.configure(&wrong).expect_err("a mistake");
            assert!(problem.to_string().contains(word), "{problem}");
            assert_eq!(dock.settings.held().args(3, None), ["switch", "3"]);
        }
    }
    fn apps(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| format!("/Applications/{name}.app")).collect()
    }

    // spec: docs/specs/other-apps.md#13
    #[test]
    fn a_key_goes_to_what_the_dock_shows_now() {
        let seen = || Some(apps(&["Finder", "Acorn", "Ferry"]));
        let ferry = app_at(3, seen(), false).expect("it runs").expect("a path");
        let args = Settings::default().args(3, Some(&ferry));
        assert_eq!(args, ["switch", "3", "--app", "/Applications/Ferry.app"]);
        let empty = app_at(9, seen(), false).expect_err("nothing");
        assert_eq!(empty.to_string(), "Nothing is at place 9 of the Dock");
        assert!(app_at(0, seen(), false).is_err());
        assert_eq!(app_at(2, None, true).expect("dockctl knows it"), None);
        assert!(app_at(9, None, false).is_err(), "nobody can say what is there");
    }

    // spec: docs/specs/other-apps.md#14
    #[test]
    fn ten_places_always_exist() {
        let slots = [("Finder", 1), ("Acorn", 2)];
        let slots = slots.map(|(name, slot)| Slot { slot, name: name.to_string(), path: None });
        let about = |items: &[Item], at: usize| items[at].about.clone().expect("a word");
        let alone = items(&slots, None);
        assert_eq!((alone.len(), alone[9].id.as_str()), (10, "dock:10"));
        assert_eq!(
            (about(&alone, 1), about(&alone, 2)),
            ("Acorn".into(), "Nothing is there now".into())
        );
        let seen = items(&slots, Some(&apps(&["Finder", "Acorn", "Ferry"])));
        assert_eq!(about(&seen, 2), "Ferry");
        assert!(seen[1].is(PINNED) && !seen[2].is(PINNED));
        let names = (0..12).map(|at| format!("Reef {at}")).collect::<Vec<_>>();
        let names = names.iter().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(items(&slots, Some(&apps(&names))).len(), 12);
    }

    #[test]
    #[ignore = "it asks the Dock of this Mac: cargo test --release -- speed_of_the_real_dock"]
    fn speed_of_the_real_dock() {
        for _ in 0..10 {
            let start = Instant::now();
            let count = places().map(|all| all.len());
            println!("{count:?} places in {:?}", start.elapsed());
        }
    }
}
