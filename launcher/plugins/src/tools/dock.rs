//! The places of the Dock, each with a key if the user wants. `dockctl` shows
//! which one it goes to. It knows the apps that stay in the Dock, and the Dock
//! itself knows what else runs.

// spec: docs/specs/other-apps.md

use super::{item, unknown};
use crate::{
    access::{self, Value as Element},
    awake::Awake,
    paths,
    run::{self, End, Task},
};
use navgator_core::{
    item::{Icon, Item},
    plugin::{self, Action, Base, Batch, Effect, Info, Kind, Plugin, Scan, Sink, Step, Values},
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
        let settings = plugin::settings::<Self>(ID, value)?;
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
                item.add_fact("app", name.clone());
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
        let mut info = Info::new(ID, "Dock", Some(Icon::App("com.apple.dock".to_string())))
            .about("Goes to the apps of the Dock by their place (dockctl switch)")
            .settings::<Settings>()
            .brings([Kind::new(PLACE, "Place in the Dock", "")]);
        if let Some(schema) = &mut info.settings {
            schema["order"] = json!(["popup", "duration", "theme", "css"]);
        }
        info
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = Settings::read(settings);
        // A popup with a mistake in it must not keep a key from its app.
        *self.settings.held() = settings.clone().unwrap_or_default();
        settings.map(|_| ())
    }

    fn follow(&self, base: Base) {
        let last = Arc::clone(&self.last);
        self.awake.follow("navgator-dock", base, None, move |_| {
            let now = places();
            now.is_some() && *last.held() != now
        });
    }

    fn shown(&self) {
        self.awake.shown();
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        sink.list(self.places());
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
            Ok(Effect::launch(
                &program.to_string_lossy(),
                self.settings.held().args(place, app.as_deref()),
            ))
        });
        sink.finish(effect);
    }
}

impl Dock {
    fn places(&self) -> Result<Vec<Item>, Problem> {
        let mut command = Command::new(PROGRAM);
        command.args(["list", "--json"]);
        let said = match Task::new(command, Duration::from_secs(10)).run() {
            Ok(said) => said,
            // Without the program there is nothing to bring, and nothing wrong.
            Err(End::Missing) => return Ok(Vec::new()),
            Err(_) => return Err(Problem::new("dockctl does not list the Dock")),
        };
        let slots = serde_json::from_slice::<Vec<Slot>>(&said)
            .map_err(|error| Problem::new("Cannot read what dockctl says").because(error))?;
        let seen = places();
        let items = items(&slots, seen.as_deref());
        *self.last.held() = seen;
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::table;

    // spec: docs/specs/other-apps.md#11,12
    #[test]
    fn dockctl_hears_only_what_the_user_said() {
        let dock = Dock::default();
        for [settings, args] in table(
            r#"
            {"popup": true} |
            {"popup": false, "theme": "slot-strip"} | --no-hud
            {"theme": "glass-pill"} | --theme glass-pill
            {"theme": "neo-brutalist", "duration": 550} | --theme neo-brutalist --duration 550
            {"theme": "slot-strip", "css": "/a.css"} | --theme custom --custom-css /a.css
            {"duration": 49} | ! from 50 to 60000
            {"duration": 60001} | ! from 50 to 60000
            {"css": "dock.css"} | ! must start with
            {"theme": "tide"} | ! tide
            "#,
        ) {
            // With `!`, a mistake is said, and the key still works.
            let result = dock.configure(&serde_json::from_str(settings).expect("JSON"));
            let (args, wrong) = args.split_once("! ").unwrap_or((args, ""));
            let asked = dock.settings.held().args(3, None).join(" ");
            assert_eq!(asked, format!("switch 3 {args}").trim());
            let said = result.err().map(|problem| problem.to_string()).unwrap_or_default();
            assert!(
                said.is_empty() == wrong.is_empty() && said.contains(wrong),
                "{settings}: {said}"
            );
        }
    }

    // spec: docs/specs/other-apps.md#13,14
    #[test]
    fn a_key_goes_to_what_the_dock_shows_now() {
        let app = |name: &str| format!("/Applications/{name}.app");
        let seen =
            |count| Some((1..=count).map(|at| app(&format!("Reef {at}"))).collect::<Vec<_>>());
        for (place, seen, pinned, goes) in [
            (3, seen(3), false, Ok(Some(app("Reef 3")))),
            (9, seen(3), false, Err("Nothing is at place 9 of the Dock".to_string())),
            (0, seen(3), false, Err("Nothing is at place 0 of the Dock".to_string())),
            (2, None, true, Ok(None)),
        ] {
            assert_eq!(app_at(place, seen, pinned).map_err(|problem| problem.to_string()), goes);
        }
        assert!(app_at(9, None, false).is_err(), "nobody can say what is there");
        let args = Settings::default().args(3, Some(&app("Ferry")));
        assert_eq!(args[2..], ["--app", "/Applications/Ferry.app"]);

        let slots = ["Finder", "Acorn"].iter().zip(1..);
        let slots = slots.map(|(name, slot)| Slot { slot, name: name.to_string(), path: None });
        let slots = slots.collect::<Vec<_>>();
        for (seen, count, second, third) in [
            (None, 10, "Acorn", "Nothing is there now"),
            (seen(3), 10, "Reef 2", "Reef 3"),
            (seen(12), 12, "Reef 2", "Reef 3"),
        ] {
            let items = items(&slots, seen.as_deref());
            let about = |at: usize| items[at].about.as_deref().expect("a word");
            assert_eq!((items.len(), about(1), about(2)), (count, second, third));
            assert!(items[1].is(PINNED) && !items[2].is(PINNED));
        }
    }

    #[test]
    #[ignore = "it asks the Dock of this Mac"]
    fn speed_of_the_real_dock() {
        crate::finder::speed::report("the Dock", 10, || places().map_or(0, |all| all.len()));
    }
}
