//! No test listens to a keyboard: each one says what macOS would.

use super::*;
use crate::{
    finder::speed,
    hear::{Heard, What},
    layout::{Layout, Writes},
    tests::{acts, runs, table},
};
use navgator_core::{
    config::FILE,
    host::{Change, Host},
    memory::Memory,
    world::Place,
};

/// A Mac with Hebrew letters on two places, one of which has a comma in the
/// Latin layout.
#[derive(Default)]
struct Reef {
    secret: bool,
}

impl World for Reef {
    fn is_secret(&self) -> bool {
        self.secret
    }

    fn front(&self) -> Option<String> {
        Some("Tide Pool".to_string())
    }

    fn layout(&self) -> Option<Arc<Layout>> {
        // Alone, with Shift, with Command, and in the Latin one. 19 writes a
        // letter on the place of a digit.
        let keys =
            [(0, "שAaa"), (43, "ת<,,"), (39, ",\"''"), (18, "1!11"), (44, ".?//"), (19, "é222")];
        let keys = keys.map(|(code, signs)| {
            let mut signs = signs.chars();
            let mut next = || signs.next();
            (code, Writes { plain: next(), shift: next(), cmd: next(), latin: next() })
        });
        Some(Arc::new(Layout(keys.into())))
    }
}

/// `cs 48` is the place 48 with Control and Shift, and `_` is without any.
/// Before the number, `+` is a modifier that goes down or up, `b` a button of the
/// mouse, `v` a key for the sound and `w` the wheel.
fn heard(text: &str) -> Heard {
    let (held, what) = text.split_once(' ').expect("two words");
    let bit = |sign| match sign {
        'c' => 0x1,
        's' => 0x2,
        'm' => 0x8,
        'M' => 0x10,
        'a' => 0x20,
        // macOS also sets it for F keys and arrows.
        'g' => 0x80_0000,
        // The light of Caps Lock.
        'L' => 0x1_0000,
        _ => 0,
    };
    let code = what.trim_matches(|sign: char| !sign.is_ascii_digit()).parse().unwrap_or(0);
    let what_it_is = match what.as_bytes()[0] {
        b'+' => What::Modifier { code },
        b'b' => What::Button(code as u8),
        b'w' => What::Scroll,
        b'v' => What::Media { key: code as u8 },
        _ => What::Key { code },
    };
    Heard { what: what_it_is, held: held.chars().map(bit).sum() }
}

/// What shows of these, one after the other. Nothing is `-`.
fn seen(show: &mut Show<Reef>, settings: &Value, all: &str) -> String {
    let wanted = Wanted::read(settings).expect("valid");
    let shown = all.split(", ").map(|one| match show.hear(heard(one), &wanted) {
        Some(popup) => [popup.signs.concat(), popup.text].join(" ").trim().to_string(),
        None => "-".to_string(),
    });
    shown.collect::<Vec<_>>().join(", ")
}

const SORTS: [(&str, &str); 8] = [
    ("shortcuts", "⌘ A, ⌥ ←"),
    ("special", "Esc, ⇧ F1"),
    ("alone", "⌘"),
    ("media", "Mute"),
    ("mouse", "Mouse 4"),
    ("letters", "ש"),
    ("capitals", "⇧ ש"),
    ("digits", "1, ⇧ ."),
];

/// Every switch is like this, but that one.
fn switches(all: bool, one: &str) -> Value {
    SORTS.iter().map(|(sort, _)| (sort.to_string(), json!((*sort == one) != all))).collect()
}

// spec: docs/specs/keys-on-screen.md#1,2,3,4,5,14
#[test]
fn what_was_pressed_shows_as_the_user_wants() {
    // The settings, what was pressed, and what shows.
    for [own, pressed, shows] in table(
        r#"
        {} | cs 0, m 48, g 122, s 49, casmg 122, g 123, _ 300 | ⌃⇧ A, ⌘ Tab, F1, ⇧ Space, ⌃⌥⇧⌘ F1, ←, Key 300
        {} | m +55, _ +55, M +54, _ +54, g +63, _ +63 | -, ⌘, -, ⌘ right, -, fn
        {} | c +59, ca +58, a +59, _ +58 | -, -, -, ⌃⌥
        {} | m +55, m 48, _ +55, m +55, _ +55 | -, ⌘ Tab, -, -, ⌘
        {} | m +55, m b1, _ +55, c +59, c w, _ +59 | -, -, -, -, -, -
        {} | L +57, mL +55, L +55 | Caps Lock, -, ⌘
        {} | _ 0, _ 43, _ 39, _ 18, _ 44, _ 19 | -, -, -, -, -, -
        {} | s 0, s 18, s 44, s 43 | ⇧ ש, -, -, -
        {} | _ 49, _ 36, _ 53, g 126 | Space, Enter, Esc, ↑
        {} | m 18, cs 43, a 39, ms 0 | ⌘ 1, ⌃⇧ ,, ⌥ ,, ⇧⌘ A
        {} | g +63, g 0 | -, fn ש
        {"modifiers": "words"} | casm 122 | CtrlOptionShiftCmd F1
        {} | _ 0, m 0, sm 0, s 18, _ 18, _ 116, _ b4 | -, ⌘ A, ⇧⌘ A, -, -, Page up, Mouse 4
        {"never": ["cmd+a", "pageup"]} | _ 0, m 0, sm 0, _ 116, _ b4 | -, -, ⇧⌘ A, -, Mouse 4
        {"always": ["a", "!"]} | _ 0, m 0, s 18, _ 18 | ש, ⌘ A, ⇧ 1, -
        {"always": ["cmd+a", "1"], "never": ["cmd+a"]} | _ 0, m 0, sm 0, s 18, _ 18 | -, -, ⇧⌘ A, -, 1
        {"not_in": ["tide pool"], "always": ["a"]} | _ 0, m 0, _ 116, _ b4 | -, -, -, -
        {"not_in": ["Lantern"]} | _ 0, m 0, _ 116 | -, ⌘ A, Page up
        "#,
    ) {
        let settings = serde_json::from_str(own).expect("JSON");
        assert_eq!(seen(&mut Show::default(), &settings, pressed), shows, "{own} {pressed}");
    }
    // The same before macOS told the layout.
    let first = Wanted::read(&Value::Null).expect("valid");
    for code in (0..=50).filter(|code| ![10, 36, 48, 49].contains(code)) {
        let shows = [0, 0x8].map(|held| {
            let press = Hands::default().hear(Heard { what: What::Key { code }, held }, None);
            first.shows(&press.expect("a key"), || None)
        });
        assert_eq!(shows, [false, true], "place {code}");
    }
}

// spec: docs/specs/keys-on-screen.md#4,13
#[test]
fn each_switch_is_for_its_keys_and_no_other() {
    let all = "m 0, a 123, _ 53, s 122, m +55, _ +55, _ v7, _ b4, _ 0, s 0, _ 18, s 44";
    let sample = |own: Value| Keys::default().sample(&own).len();
    for (sort, shows) in SORTS {
        let seen = seen(&mut Show::default(), &switches(false, sort), all).replace("-, ", "");
        assert_eq!(seen.trim_end_matches(", -"), shows, "{sort}");
        // The sample loses what the switch hides, and nothing else.
        let less = sample(switches(true, "")) - sample(switches(true, sort));
        assert_eq!(less, if sort == "special" { 2 } else { 1 }, "{sort}");
    }
    let words = Keys::default().sample(&json!({ "modifiers": "words" }));
    assert_eq!(
        words[words.len() - 2..].iter().map(|one| one.signs.concat()).collect::<Vec<_>>(),
        ["Shift", "Shift"]
    );
    assert!(Keys::default().sample(&json!({ "on": "maybe" })).is_empty(), "the form says it");
}

// spec: docs/specs/keys-on-screen.md#8
#[test]
fn a_password_shows_nothing_and_is_told_once() {
    let mut show = Show::<Reef>::default();
    for _ in 0..2 {
        show.mac.secret = true;
        assert_eq!(seen(&mut show, &Value::Null, "_ 0, _ 122, m +55"), format!("{HIDDEN}, -, -"));
        assert!(show.look().is_none());
        show.mac.secret = false;
        assert!(show.look().is_none(), "the end says nothing");
        // What went down meanwhile is no press of its own.
        assert_eq!(seen(&mut show, &Value::Null, "_ +55, _ 122"), "-, F1");
    }
    show.mac.secret = true;
    assert!(show.look().is_some_and(|popup| popup.note), "also when no key arrives");
}

// spec: docs/specs/keys-on-screen.md#7,10,11,13
#[test]
fn it_is_off_until_the_user_turns_it_on() {
    // The source is there, and `on` is not.
    let config = "[[sources]]\nplugin = \"keys\"\n";
    let world = Memory::new(|job| job()).with(Place::Config, FILE, config);
    let keys = Arc::new(Keys::default());
    let host = Host::start(Arc::new(world), vec![Arc::clone(&keys) as _]);
    let (send, asks) = mpsc::channel();
    let send = Mutex::new(send);
    host.on_popup(move |_, ask, _| send.held().send(ask).expect("the test waits"));
    host.follow();
    // Longer than the thread waits for the config.
    assert!(asks.recv_timeout(SETTLE * 3).is_err(), "no window, and nothing in it");

    let schema = host.plugins().find_map(|info| info.settings).expect("settings");
    let order = schema["order"].as_array().expect("an order").iter().filter_map(Value::as_str);
    let order = order.collect::<Vec<_>>();
    assert_eq!(
        order.join(" "),
        "on shortcuts special alone media mouse letters capitals digits never always not_in \
         modifiers place size offset theme duration most stack repeats screen fade unshared",
        "what people change most comes first in the form"
    );
    let known = schema["properties"].as_object().expect("properties");
    assert!(known.keys().all(|key| order.contains(&key.as_str())) && known.len() == order.len());

    let keys = Keys::default();
    for is_on in [false, true, false] {
        let item = keys.screen();
        assert_eq!(
            (item.is("on"), item.state.is_some(), &*acts(&keys, &item)),
            (is_on, is_on, TOGGLE)
        );
        let set = runs(&keys, Some(&item), TOGGLE).expect("it works").then;
        assert_eq!(set, Some(Effect::Set { name: "on".to_string(), value: json!(!is_on) }));
        keys.configure(&json!({ "on": !is_on })).expect("valid");
    }
    // With a mistake nothing shows, also with one in what the host reads.
    for (wrong, why) in [
        ("never = [\"cmd+\"]", "empty part"),
        ("duration = 5", "from 50 to 60000"),
        ("theme = \"tide\"", "tide"),
    ] {
        let config = format!("[plugins.keys]\non = true\n{wrong}\n");
        let world = Memory::new(|job| job()).with(Place::Config, FILE, &config);
        let keys = Arc::new(Keys::default());
        let host = Host::start(Arc::new(world), vec![Arc::clone(&keys) as _]);
        let (send, told) = mpsc::channel();
        let send = Mutex::new(send);
        host.on_change(move |change| drop(send.held().send(change.clone())));
        let Ok(Change::Trouble(problem)) = told.try_recv() else { panic!("no word of {why}") };
        assert!(problem.to_string().contains(why), "{problem}");
        assert_eq!(*keys.wanted.held(), Wanted::default(), "{why}");
    }
}

#[test]
#[ignore = "it measures, and checks nothing"]
fn speed_of_a_key() {
    let (mut show, wanted) = (Show::<Reef>::default(), Wanted::read(&Value::Null).expect("valid"));
    let mut press = |held| usize::from(show.hear(heard(held), &wanted).is_some());
    speed::report("1000 keys", 100, || (0..500).map(|_| press("_ 0") + press("cs 0")).sum());
}
