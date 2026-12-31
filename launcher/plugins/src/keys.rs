//! The keys that the user presses, on the screen: to show others what one does,
//! and to see what a keyboard really sends.
//!
//! It only listens, and only while it is on. What was pressed goes to the popup
//! and nowhere else: it is in no file, no log and no message, and nothing here
//! remembers it.

// spec: docs/specs/keys-on-screen.md

mod press;
mod rules;

use crate::{
    access, hear, layout,
    tools::{item, unknown, COMMAND, COMMAND_SIGN},
};
use navgator_core::{
    doc::Tone,
    item::{Icon, Item, State},
    plugin::{
        self, Action, Base, Batch, Effect, Info, Kind, Outcome, Plugin, Scan, Sink, Step, Values,
    },
    popup::{Ask, Popup},
    problem::Problem,
    query::Key,
    sync::Held,
};
use press::{Hands, Press};
use rules::Rules;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};

const ID: &str = "keys";
const SCREEN: &str = "keys:screen";
const TOGGLE: &str = "toggle";
/// Until the user allows it, and until the config says what it said just now.
const LATER: Duration = Duration::from_secs(2);
const SETTLE: Duration = Duration::from_millis(300);
const HIDDEN: &str = "Keys are hidden while you type a password";

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
enum Modifiers {
    /// ⌃ ⌥ ⇧ ⌘
    #[default]
    Signs,
    /// Ctrl Option Shift Cmd
    Words,
}

#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// Hears keys at the HID level (kCGHIDEventTap), so also those that macOS takes, such as Cmd+Tab. Keeps nothing. Pauses while an app has secure input. Needs Accessibility. "Keys on screen" in the list changes it too.
    #[schemars(title = "Show keys on the screen (listen-only event tap)")]
    on: bool,
    /// Each is show or hide and a search, such as is:letter or key:f1. The last one that fits wins, and off before it turns it off. What a key writes comes from the current layout (UCKeyTranslate).
    #[schemars(title = "Which keys show (searches)")]
    rules: Vec<String>,
    /// How Control, Option, Shift and Command show.
    #[schemars(title = "Modifiers")]
    modifiers: Modifiers,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: false,
            rules: rules::FIRST.iter().map(ToString::to_string).collect(),
            modifiers: Modifiers::default(),
        }
    }
}

fn schema() -> Value {
    let mut schema = json!(schemars::schema_for!(Settings));
    schema["order"] = json!(["on", "modifiers", "rules"]);
    schema
}

/// What the settings come to.
#[derive(Clone, Debug, Default, PartialEq)]
struct Wanted {
    on: bool,
    rules: Rules,
    modifiers: Modifiers,
}

impl Wanted {
    fn read(value: &Value) -> Result<Self, Problem> {
        let settings = plugin::settings::<Settings>(ID, value)?;
        let bad = |why: String| Problem::new("[plugins.keys] is wrong").because(why);
        Ok(Self {
            on: settings.on,
            rules: Rules::read(&settings.rules).map_err(bad)?,
            modifiers: settings.modifiers,
        })
    }

    fn popup(&self, press: Press) -> Popup {
        let word = |sign: String| match (self.modifiers, sign.as_str()) {
            (Modifiers::Words, "⌃") => "Ctrl".to_string(),
            (Modifiers::Words, "⌥") => "Option".to_string(),
            (Modifiers::Words, "⇧") => "Shift".to_string(),
            (Modifiers::Words, "⌘") => "Cmd".to_string(),
            _ => sign,
        };
        let signs = press.signs.into_iter().map(word).collect();
        Popup { signs, text: press.text, note: false }
    }

    /// Some made-up keys, more than ever have a place, and the last one twice.
    fn sample(&self) -> Vec<Popup> {
        let keys = [("", "F1"), ("⌃⇧", "V"), ("⌥", "←"), ("⌃⌥⇧⌘", "F1"), ("⌘", "Tab")];
        let all = [keys; 3].concat().into_iter().chain([("⇧", "Space"); 2]);
        let popup = |(signs, text): (&str, &str)| {
            let signs = signs.chars().map(String::from).collect();
            self.popup(Press { signs, text: text.to_string(), item: Item::default() })
        };
        all.map(popup).collect()
    }
}

/// A word about the popup itself.
fn note(text: &str) -> Popup {
    Popup { note: true, text: text.to_string(), ..Popup::default() }
}

/// What wakes the thread.
enum Bell {
    /// The settings are others.
    Settings,
    Heard(hear::Heard),
}

#[derive(Default)]
pub struct Keys {
    wanted: Arc<Mutex<Wanted>>,
    /// Only the app has it: the command line never listens.
    bell: OnceLock<Sender<Bell>>,
}

/// What the thread needs of the Mac, so that a test can be the Mac.
trait World {
    fn is_secret(&self) -> bool;
    /// The name of the app in front.
    fn front(&self) -> Option<String>;
    fn board(&mut self, from: u64) -> Option<hear::Board>;
    fn layout(&self) -> Option<Arc<layout::Layout>>;
}

/// The keyboard that was asked for last: one has not many.
#[derive(Default)]
struct Mac(Option<(u64, Option<hear::Board>)>);

impl World for Mac {
    fn is_secret(&self) -> bool {
        hear::is_secret()
    }

    fn front(&self) -> Option<String> {
        let (_, path) = access::front()?;
        Some(Path::new(&path?).file_stem()?.to_string_lossy().into_owned())
    }

    fn board(&mut self, from: u64) -> Option<hear::Board> {
        if self.0.as_ref().is_none_or(|(known, _)| *known != from) {
            self.0 = Some((from, hear::board(from)));
        }
        self.0.as_ref()?.1.clone()
    }

    fn layout(&self) -> Option<Arc<layout::Layout>> {
        layout::now()
    }
}

/// From what was heard to what shows.
#[derive(Default)]
struct Show<W> {
    mac: W,
    hands: Hands,
    /// The user was told that a password keeps the keys away.
    told: bool,
}

impl<W: World> Show<W> {
    /// `None` for what does not show.
    fn hear(&mut self, heard: hear::Heard, wanted: &Wanted) -> Option<Popup> {
        if self.mac.is_secret() {
            self.hands = Hands::default();
            return self.look();
        }
        self.told = false;
        let layout = self.mac.layout();
        let mut press = self.hands.hear(heard, layout.as_deref())?;
        let asks = &wanted.rules;
        if asks.ask(&Key::Fact("app".to_string())) {
            press.app(self.mac.front());
        }
        if asks.ask_for_the_board() {
            press.board(self.mac.board(heard.from));
        }
        asks.shows(&press.item).then(|| wanted.popup(press))
    }

    /// Say it once when a password field keeps the keys away. A click or a key
    /// leads to one, so it is asked a moment after these.
    fn look(&mut self) -> Option<Popup> {
        let is_secret = self.mac.is_secret();
        let news = is_secret && !self.told;
        self.told = is_secret;
        news.then(|| note(HIDDEN))
    }
}

/// Listens while it is wanted. It returns when the app is gone.
fn work(wanted: &Mutex<Wanted>, base: &Base, bell: &Receiver<Bell>, send: &Sender<Bell>) {
    let mut ear = None;
    let mut show = Show::<Mac>::default();
    let mut now = Wanted::default();
    // It was off while the app ran, so to turn it on is worth a word.
    let mut was_off = false;
    let mut asked = false;
    let mut wait = Some(SETTLE);
    loop {
        let rung = match wait {
            Some(time) => bell.recv_timeout(time),
            None => bell.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        if let Ok(Bell::Heard(heard)) = rung {
            if ear.is_some() {
                if let Some(popup) = show.hear(heard, &now) {
                    base.popup(Ask::Show(popup));
                }
                wait = Some(SETTLE);
            }
            continue;
        }
        if matches!(rung, Err(RecvTimeoutError::Disconnected)) {
            return;
        }
        // The config counts a moment after it rang, and the news know by then.
        wait = matches!(rung, Ok(Bell::Settings)).then_some(SETTLE);
        let Some(has) = base.wanted() else { return };
        now = wanted.held().clone();
        if !(has && now.on) {
            if ear.take().is_some() {
                show = Show::default();
                base.popup(Ask::Done);
            }
            (was_off, asked) = (true, false);
            continue;
        }
        if ear.is_some() {
            if let Some(popup) = show.look() {
                base.popup(Ask::Show(popup));
            }
            continue;
        }
        // The first question shows the user where to allow it.
        let ready = access::is_allowed(!asked).then(|| {
            layout::follow();
            let send = send.clone();
            hear::listen(move |heard| {
                // Without the thread nobody needs to know.
                let _ = send.send(Bell::Heard(heard));
            })
        });
        ear = ready.flatten();
        if ear.is_some() {
            base.popup(Ask::Ready);
            if was_off {
                base.popup(Ask::Show(note("Your keys show here")));
            }
        } else {
            if !asked {
                base.trouble(not_allowed());
            }
            asked = true;
            wait = Some(LATER);
        }
    }
}

fn not_allowed() -> Problem {
    let why = access::told().err().and_then(|problem| problem.cause);
    let problem = Problem::new("Your keys do not show: macOS does not let us hear them yet");
    problem.because(why.unwrap_or_default())
}

impl Keys {
    fn screen(&self) -> Item {
        let is_on = self.wanted.held().on;
        let mut item = item(SCREEN.to_string(), COMMAND, "Keys on screen", "\u{f11c}");
        item.about = Some("Show which keys you press, over all apps".to_string());
        item.facts.insert("holds".to_string(), "show my keys keystrokes keycast".to_string());
        if is_on {
            item.flags.insert("on".to_string());
            item.state = Some(State { tone: Tone::Good, text: "on".to_string() });
        }
        item
    }
}

impl Plugin for Keys {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Keys on screen".to_string(),
            about: "Shows the keys that you press, over all apps (listen-only event tap at the HID level)".to_string(),
            icon: Icon::glyph("\u{f11c}"),
            source: Info::no_options(),
            settings: Some(schema()),
            popup: true,
            kinds: vec![Kind::new(COMMAND, "Command", COMMAND_SIGN)],
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let wanted = Wanted::read(settings);
        // With a mistake in the rules nobody knows what may show, so nothing does.
        *self.wanted.held() = wanted.clone().unwrap_or_default();
        if let Some(bell) = self.bell.get() {
            // Without the thread the app ends.
            let _ = bell.send(Bell::Settings);
        }
        wanted.map(|_| ())
    }

    fn sample(&self, settings: &Value) -> Vec<Popup> {
        Wanted::read(settings).map(|wanted| wanted.sample()).unwrap_or_default()
    }

    fn follow(&self, base: Base) {
        let (send, bell) = mpsc::channel();
        if self.bell.set(send.clone()).is_err() {
            return;
        }
        let wanted = Arc::clone(&self.wanted);
        let work = move || work(&wanted, &base, &bell, &send);
        crate::watch::start("navgator-keys", work);
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        sink.list(Ok(vec![self.screen()]));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.id.as_str() != SCREEN {
            return Vec::new();
        }
        let label = match item.is("on") {
            true => "Stop showing my keys",
            false => "Show my keys",
        };
        vec![Action::new(TOGGLE, label, "\u{f11c}").rank(1000)]
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        if item.is_none_or(|item| item.id.as_str() != SCREEN) || action != TOGGLE {
            return sink.finish(Err(unknown()));
        }
        // What is now, and not when the list was made.
        let on = !self.wanted.held().on;
        let set = Effect::Set { name: "on".to_string(), value: json!(on) };
        sink.finish(Ok(Outcome::default().then(set)));
    }
}

#[cfg(test)]
mod tests;
