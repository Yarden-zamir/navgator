//! No test listens to a keyboard: each one says what macOS would.

use super::*;
use crate::{
    hear::{Heard, What},
    layout::{Layout, Writes},
};
use navgator_core::{
    config::FILE,
    host::{Change, Host},
    memory::Memory,
    plugin::{Cancel, Event},
    world::Place,
};
use std::cell::Cell;

const SHIFT: u64 = 0x2;
const CTRL: u64 = 0x1;
const ALT: u64 = 0x20;
const CMD: u64 = 0x8;
const RIGHT_CMD: u64 = 0x10;
/// The bit that macOS also sets for F keys and arrows.
const GLOBE: u64 = 0x80_0000;

/// A Mac with a made-up layout: Hebrew letters on two places, one of which has
/// a comma in the Latin one.
#[derive(Default)]
struct Reef {
    secret: Cell<bool>,
    app: String,
}

const A: u16 = 0;
const COMMA: u16 = 43;
const ONE: u16 = 18;
const SLASH: u16 = 44;
const QUOTE: u16 = 39;
const F1: u16 = 122;

impl World for Reef {
    fn is_secret(&self) -> bool {
        self.secret.get()
    }

    fn front(&self) -> Option<String> {
        Some(self.app.clone())
    }

    fn layout(&self) -> Option<Arc<Layout>> {
        let key = |code: u16, signs: &str| {
            let mut signs = signs.chars().map(Some);
            let mut next = || signs.next().flatten();
            (code, Writes { plain: next(), shift: next(), cmd: next(), latin: next() })
        };
        // Alone, with Shift, with Command, and in the Latin one.
        let keys = [
            key(A, "שAaa"),
            key(COMMA, "ת<,,"),
            key(QUOTE, ",\"''"),
            key(ONE, "1!11"),
            key(SLASH, ".?//"),
            // é, which is a letter on the place of a digit.
            key(19, "é222"),
        ];
        Some(Arc::new(Layout(keys.into())))
    }
}

fn wanted(settings: Value) -> Wanted {
    Wanted::read(&settings).expect("valid")
}

fn first() -> Wanted {
    wanted(json!({ "on": true }))
}

fn press(code: u16, held: u64) -> Heard {
    Heard { what: What::Key { code }, held }
}

fn modifier(code: u16, held: u64) -> Heard {
    Heard { what: What::Modifier { code }, held }
}

fn button(number: u8, held: u64) -> Heard {
    Heard { what: What::Button(number), held }
}

/// What shows of these, one after the other. Nothing is `-`.
fn seen(wanted: &Wanted, heard: &[Heard]) -> String {
    let mut show = Show::<Reef>::default();
    show_all(&mut show, wanted, heard)
}

fn show_all(show: &mut Show<Reef>, wanted: &Wanted, heard: &[Heard]) -> String {
    let one = |heard: &Heard| match show.hear(*heard, wanted) {
        Some(popup) => {
            let parts = [popup.signs.concat(), popup.text];
            parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
        }
        None => "-".to_string(),
    };
    heard.iter().map(one).collect::<Vec<_>>().join(", ")
}

// spec: docs/specs/keys-on-screen.md#1,2
#[test]
fn a_key_shows_with_its_modifiers() {
    let all = CTRL | ALT | SHIFT | CMD;
    let heard = [
        press(A, CTRL | SHIFT),
        press(48, CMD),
        press(F1, GLOBE),
        press(49, SHIFT),
        press(F1, all | GLOBE),
        press(123, GLOBE),
        press(300, 0),
    ];
    let shows = "⌃⇧ A, ⌘ Tab, F1, ⇧ Space, ⌃⌥⇧⌘ F1, ←, Key 300";
    assert_eq!(seen(&first(), &heard), shows);
}

// spec: docs/specs/keys-on-screen.md#3
#[test]
fn a_modifier_alone_shows_when_it_goes() {
    let one = [modifier(55, CMD), modifier(55, 0)];
    assert_eq!(seen(&first(), &one), "-, ⌘");
    let right = [modifier(54, RIGHT_CMD), modifier(54, 0)];
    assert_eq!(seen(&first(), &right), "-, ⌘ right");
    let two = [modifier(59, CTRL), modifier(58, CTRL | ALT), modifier(59, ALT), modifier(58, 0)];
    assert_eq!(seen(&first(), &two), "-, -, -, ⌃⌥");
    let globe = [modifier(63, GLOBE), modifier(63, 0)];
    assert_eq!(seen(&first(), &globe), "-, fn");
    // With a key or a click it is no press of its own, and the next one is.
    let used = [modifier(55, CMD), press(48, CMD), modifier(55, 0)];
    assert_eq!(seen(&first(), &used), "-, ⌘ Tab, -");
    let click = [modifier(55, CMD), button(1, CMD), modifier(55, 0), one[0], one[1]];
    assert_eq!(seen(&first(), &click), "-, -, -, -, ⌘");
    let scroll = Heard { what: What::Scroll, held: CTRL };
    let zoom = [modifier(59, CTRL), scroll, modifier(59, 0)];
    assert_eq!(seen(&first(), &zoom), "-, -, -");
    // The light of Caps Lock has a bit of its own.
    let caps = [modifier(57, 0x1_0000), modifier(55, CMD | 0x1_0000), modifier(55, 0x1_0000)];
    assert_eq!(seen(&first(), &caps), "Caps Lock, -, ⌘");
}

// spec: docs/specs/keys-on-screen.md#4
#[test]
fn what_writes_a_sign_is_hidden_and_the_layout_says_what_does() {
    let alone = [A, COMMA, QUOTE, ONE, SLASH, 19].map(|code| press(code, 0));
    assert_eq!(seen(&first(), &alone), "-, -, -, -, -, -");
    // Shift is another key for a letter. ! and ? and < are signs like the others.
    let shift = [A, ONE, SLASH, COMMA].map(|code| press(code, SHIFT));
    assert_eq!(seen(&first(), &shift), "⇧ ש, -, -, -");
    let named = [49, 36, 48, 53, 51, 126].map(|code| press(code, 0));
    assert_eq!(seen(&first(), &named), "Space, Enter, Tab, Esc, Backspace, ↑");
    let with =
        [press(ONE, CMD), press(COMMA, CTRL | SHIFT), press(QUOTE, ALT), press(A, CMD | SHIFT)];
    assert_eq!(seen(&first(), &with), "⌘ 1, ⌃⇧ ,, ⌥ ,, ⇧⌘ A");
}

// spec: docs/specs/keys-on-screen.md#4
#[test]
fn before_macos_told_the_layout_the_same_is_hidden() {
    let hide = |code: u16, held: u64| {
        let press = Hands::default().hear(press(code, held), None).expect("a key");
        !first().shows(&press, || None)
    };
    let writes = (0..=50).filter(|code| ![10, 36, 48, 49].contains(code));
    for code in writes {
        assert!(hide(code, 0), "place {code}");
        assert!(!hide(code, CMD), "place {code}");
    }
}

/// With nothing but this turned on.
fn only(own: Value) -> Wanted {
    let mut all = json!({ "on": true });
    for sort in SORTS {
        all[sort] = json!(false);
    }
    own.as_object().into_iter().flatten().for_each(|(key, value)| all[key] = value.clone());
    wanted(all)
}

const SORTS: [&str; 8] =
    ["shortcuts", "special", "alone", "media", "mouse", "letters", "capitals", "digits"];

// spec: docs/specs/keys-on-screen.md#4,13
#[test]
fn each_switch_is_for_its_keys_and_no_other() {
    let media = Heard { what: What::Media { key: 7 }, held: 0 };
    let heard = [
        press(A, CMD),
        press(123, ALT),
        press(A, GLOBE),
        press(53, 0),
        press(F1, SHIFT),
        modifier(55, CMD),
        modifier(55, 0),
        media,
        button(4, 0),
        press(A, 0),
        press(A, SHIFT),
        press(ONE, 0),
        press(SLASH, SHIFT),
    ];
    let globe = [modifier(63, GLOBE), press(A, GLOBE)];
    assert_eq!(seen(&only(json!({ "shortcuts": true })), &globe), "-, fn ש");
    let shows = ["⌘ A, ⌥ ←", "Esc, ⇧ F1", "⌘", "Mute", "Mouse 4", "ש", "⇧ ש", "1, ⇧ ."];
    for (sort, shows) in SORTS.iter().zip(shows) {
        let heard = heard.iter().filter(|one| one.held != GLOBE).copied().collect::<Vec<_>>();
        let seen = seen(&only(json!({ *sort: true })), &heard).replace("-, ", "");
        assert_eq!(seen.trim_end_matches(", -"), shows, "{sort}");
        // The sample loses what the switch hides, and nothing else.
        let sample = |on: bool| {
            let mut all = json!({});
            SORTS.iter().for_each(|one| all[*one] = json!(true));
            all[*sort] = json!(on);
            Keys::default().sample(&all).len()
        };
        assert_eq!(sample(true) - sample(false), if *sort == "special" { 2 } else { 1 }, "{sort}");
    }
    assert!(Keys::default().sample(&json!({ "on": "maybe" })).is_empty(), "the form says it");
}

// spec: docs/specs/keys-on-screen.md#5
#[test]
fn keys_and_apps_that_the_user_names_win_over_the_switches() {
    let heard = [
        press(A, 0),
        press(A, CMD),
        press(A, CMD | SHIFT),
        press(ONE, SHIFT),
        press(ONE, 0),
        press(116, 0),
        button(4, 0),
    ];
    let with = |app: &str, own: Value| {
        let mut show = Show::<Reef>::default();
        show.mac.app = app.to_string();
        show_all(&mut show, &wanted(own), &heard)
    };
    let usual = "-, ⌘ A, ⇧⌘ A, -, -, Page up, Mouse 4";
    for (own, shows) in [
        (json!({}), usual),
        // As the recorder of the panel names them.
        (json!({ "never": ["cmd+a", "pageup"] }), "-, -, ⇧⌘ A, -, -, -, Mouse 4"),
        (json!({ "always": ["a", "!"] }), "ש, ⌘ A, ⇧⌘ A, ⇧ 1, -, Page up, Mouse 4"),
        (
            json!({ "always": ["cmd+a", "1"], "never": ["cmd+a"] }),
            "-, -, ⇧⌘ A, -, 1, Page up, Mouse 4",
        ),
        (json!({ "not_in": ["tide pool"], "always": ["a"] }), "-, -, -, -, -, -, -"),
    ] {
        assert_eq!(with("Tide Pool", own.clone()), shows, "{own}");
    }
    assert_eq!(with("Lantern", json!({ "not_in": ["Tide Pool"] })), usual);
}

// spec: docs/specs/keys-on-screen.md#7
#[test]
fn with_a_mistake_nothing_shows() {
    for (wrong, word) in [
        (json!({ "on": true, "never": ["cmd+"] }), "empty part"),
        (json!({ "on": true, "duration": 5 }), "from 50 to 60000"),
        (json!({ "on": true, "theme": "tide" }), "tide"),
        (json!({ "on": true, "colour": "red" }), "colour"),
    ] {
        // As in the app: the host reads what is about the popup.
        let config = toml::to_string(&json!({ "plugins": { "keys": wrong } })).expect("TOML");
        let world = Memory::new(|job| job()).with(Place::Config, FILE, &config);
        let keys = Arc::new(Keys::default());
        let host = Host::start(Arc::new(world), vec![Arc::clone(&keys) as _]);
        let (send, told) = mpsc::channel();
        let send = Mutex::new(send);
        host.on_change(move |change| drop(send.held().send(change.clone())));
        let Ok(Change::Trouble(problem)) = told.try_recv() else { panic!("no word of {word}") };
        assert!(problem.to_string().contains(word), "{problem}");
        assert!(!keys.wanted.held().settings.on, "what is off does not listen: {word}");
    }
    let keys = Keys::default();
    keys.configure(&Value::Null).expect("nothing is fine");
    assert!(!keys.wanted.held().settings.on, "it is off until the user wants it");
}

// spec: docs/specs/keys-on-screen.md#8
#[test]
fn a_password_shows_nothing_and_is_told_once() {
    let mut show = Show::<Reef>::default();
    let password = [press(A, 0), press(F1, 0), modifier(55, CMD), modifier(55, 0)];
    show.mac.secret.set(true);
    let said = show_all(&mut show, &first(), &password);
    assert_eq!(said, format!("{HIDDEN}, -, -, -"));
    assert!(show.look().is_none());
    show.mac.secret.set(false);
    assert!(show.look().is_none(), "the end says nothing");
    assert_eq!(show_all(&mut show, &first(), &[press(F1, 0)]), "F1");
    // The next one is told again, also when no key arrives.
    show.mac.secret.set(true);
    assert!(show.look().is_some_and(|popup| popup.note && popup.text == HIDDEN));
}

// spec: docs/specs/keys-on-screen.md#10
#[test]
fn the_command_changes_the_setting_and_says_how_it_is() {
    let keys = Keys::default();
    let toggle = || {
        let item = keys.screen();
        let label = keys.actions(&item)[0].label.clone();
        let (send, steps) = mpsc::channel();
        let send = Mutex::new(send);
        let sink = Sink::new(Cancel::default(), move |event| {
            send.held().send(event).expect("the test waits");
        });
        keys.run(Some(&item), TOGGLE, &Values::new(), sink);
        let then = steps.try_iter().find_map(|step| match step {
            Event::Item(Step::Finished(outcome)) => outcome.then,
            _ => None,
        });
        let Some(Effect::Set { name, value }) = then else { panic!("a setting") };
        keys.configure(&json!({ name: value })).expect("valid");
        (label, item.state.map(|state| state.text))
    };
    assert_eq!(toggle(), ("Show my keys".to_string(), None));
    assert_eq!(toggle(), ("Stop showing my keys".to_string(), Some("on".to_string())));
    assert_eq!(toggle().1, None);
}

// spec: docs/specs/keys-on-screen.md#11
#[test]
fn what_is_off_does_not_listen() {
    // The source is there, and `on` is not.
    let config = "[[sources]]\nplugin = \"keys\"\n";
    let world = Memory::new(|job| job()).with(Place::Config, FILE, config);
    let host = Host::start(Arc::new(world), vec![Arc::new(Keys::default())]);
    let (send, asks) = mpsc::channel();
    let send = Mutex::new(send);
    host.on_popup(move |_, ask, _| send.held().send(ask).expect("the test waits"));
    host.on_change(|change| assert!(!matches!(change, Change::Trouble(_)), "{change:?}"));
    host.follow();
    // Longer than the thread waits for the config.
    assert!(asks.recv_timeout(SETTLE * 3).is_err(), "no window, and nothing in it");
}

/// `cargo test --release -p navgator-plugins speed_of_a_key -- --ignored --nocapture`
#[test]
#[ignore = "it measures"]
fn speed_of_a_key() {
    let mut show = Show::<Reef>::default();
    let wanted = first();
    let start = std::time::Instant::now();
    let count = 100_000;
    let shown = (0..count).filter(|at| {
        let held = if at % 2 == 0 { 0 } else { CTRL | SHIFT };
        show.hear(press(A, held), &wanted).is_some()
    });
    let shown = shown.count();
    println!("{:?} for a key, {shown} of {count} show", start.elapsed() / count);
}

// spec: docs/specs/keys-on-screen.md#13
#[test]
fn the_settings_of_the_popup_are_those_of_the_keys() {
    let world = Memory::new(|job| job());
    let host = Host::start(Arc::new(world), vec![Arc::new(Keys::default())]);
    let schema = host.plugins().find_map(|info| info.settings).expect("settings");
    let known = schema["properties"].as_object().expect("properties");
    let order = schema["order"].as_array().expect("an order");
    let order = order.iter().map(|key| key.as_str().expect("a key")).collect::<Vec<_>>();
    assert_eq!(
        order.join(" "),
        "on shortcuts special alone media mouse letters capitals digits never always not_in \
         modifiers place size offset theme duration most stack repeats screen fade unshared",
        "what people change most comes first in the form"
    );
    assert!(known.keys().all(|key| order.contains(&key.as_str())) && known.len() == order.len());
    // Without one, the form would have a "not set" that means nothing.
    let open = known.iter().filter(|(_, one)| one.get("default").is_none_or(Value::is_null));
    assert_eq!(open.map(|(key, _)| key.as_str()).collect::<Vec<_>>(), ["offset", "theme"]);
}

// spec: docs/specs/keys-on-screen.md#14
#[test]
fn modifiers_can_be_words() {
    let wanted = wanted(json!({ "on": true, "modifiers": "words" }));
    let mut show = Show::<Reef>::default();
    let popup = show.hear(press(F1, CTRL | ALT | SHIFT | CMD), &wanted).expect("it shows");
    assert_eq!(popup.signs, ["Ctrl", "Option", "Shift", "Cmd"]);
}
