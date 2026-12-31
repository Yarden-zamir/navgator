//! No test listens to a keyboard: each one says what macOS would.

use super::*;
use crate::{
    hear::{Board, Heard, What},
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

    fn board(&mut self, from: u64) -> Option<Board> {
        let name = ["Tide pad", "Lantern keys"].get(from as usize)?;
        Some(Board { name: name.to_string(), built_in: from == 0 })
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
    Heard { what: What::Key { code, again: false }, held, from: 0 }
}

fn modifier(code: u16, held: u64) -> Heard {
    Heard { what: What::Modifier { code }, held, from: 0 }
}

fn button(number: u8, held: u64) -> Heard {
    Heard { what: What::Button(number), held, from: 0 }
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
    let scroll = Heard { what: What::Scroll, held: CTRL, from: 0 };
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
        !first().rules.shows(&press.item)
    };
    let writes = (0..=50).filter(|code| ![10, 36, 48, 49].contains(code));
    for code in writes {
        assert!(hide(code, 0), "place {code}");
        assert!(!hide(code, CMD), "place {code}");
    }
}

// spec: docs/specs/keys-on-screen.md#5
#[test]
fn the_second_rule_hides_capital_letters_too() {
    let rules = Settings::default().rules;
    assert!(rules.iter().any(|rule| rule.starts_with("off ")), "it ships and is off");
    let rules = rules.iter().map(|rule| rule.trim_start_matches("off ")).collect::<Vec<_>>();
    let wanted = wanted(json!({ "on": true, "rules": rules }));
    let heard = [press(A, SHIFT), press(A, SHIFT | CMD), press(49, SHIFT)];
    assert_eq!(seen(&wanted, &heard), "-, ⇧⌘ A, ⇧ Space");
}

// spec: docs/specs/keys-on-screen.md#6
#[test]
fn a_rule_is_a_search_and_the_last_one_wins() {
    let with = |rules: &[&str], heard: &[Heard]| {
        let mut show = Show::<Reef>::default();
        show.mac.app = "Tide Pool".to_string();
        show_all(&mut show, &wanted(json!({ "on": true, "rules": rules })), heard)
    };
    let again = Heard { what: What::Key { code: 125, again: true }, held: 0, from: 1 };
    let far = Heard { from: 1, ..press(F1, 0) };
    let heard = [press(F1, 0), far, again, button(4, 0), press(48, CMD)];
    for (rules, shows) in [
        (&[][..], "-, -, -, -, -"),
        (&["show is:function"], "F1, F1, -, -, -"),
        (&["show", "hide is:repeat"], "F1, F1, -, Mouse 4, ⌘ Tab"),
        (&["show is:external"], "-, F1, ↓, -, -"),
        (&["show keyboard:\"tide pad\" key:f1"], "F1, -, -, -, -"),
        (&["show", "hide app:\"tide pool\"", "show key:tab|f1"], "F1, F1, -, -, ⌘ Tab"),
        (&["show is:mouse", "off hide is:mouse", "show is:cmd"], "-, -, -, Mouse 4, ⌘ Tab"),
    ] {
        assert_eq!(with(rules, &heard), shows, "{rules:?}");
    }
    let tap = [modifier(55, CMD), modifier(55, 0), press(48, CMD)];
    assert_eq!(with(&["show is:tap"], &tap), "-, ⌘, -");
}

// spec: docs/specs/keys-on-screen.md#7
#[test]
fn with_a_mistake_nothing_shows() {
    for (wrong, word) in [
        (json!({ "on": true, "rules": ["is:letter"] }), "show or hide"),
        (json!({ "on": true, "rules": ["show", "hide is:"] }), "no search"),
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
        assert!(!keys.wanted.held().on, "what is off does not listen: {word}");
    }
    let keys = Keys::default();
    keys.configure(&Value::Null).expect("nothing is fine");
    assert!(!keys.wanted.held().on, "it is off until the user wants it");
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
        "on place size offset theme duration most stack repeats modifiers rules screen fade unshared",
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

// spec: docs/specs/keys-on-screen.md#13
#[test]
fn a_sample_has_more_keys_than_there_is_room_for() {
    let keys = Keys::default();
    let mut board = navgator_core::popup::Board::default();
    let sample = keys.sample(&json!({ "modifiers": "words" }));
    let style = navgator_core::popup::Style { most: 12, ..Default::default() };
    sample.into_iter().for_each(|one| board.add(one, &style, usize::MAX));
    let shown = board.shown();
    assert_eq!((shown.len(), shown[11].1), (12, 2), "the last one comes twice");
    assert_eq!(shown[11].0.signs, ["Shift"]);
    assert!(!keys.wanted.held().on, "nothing of it counts");
}
