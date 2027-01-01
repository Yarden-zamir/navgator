//! No test listens to a keyboard: each one says what macOS would.

use super::*;
use crate::{
    finder::speed,
    hear::{Board, Heard, What},
    layout::{Layout, Writes},
    tests::{acts, runs, table},
};
use navgator_core::{config::FILE, host::Host, memory::Memory, popup::Style, world::Place};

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

    fn board(&mut self, from: u64) -> Option<Board> {
        let name = ["Tide pad", "Lantern keys"].get(from as usize)?;
        Some(Board { name: name.to_string(), built_in: from == 0 })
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
/// mouse, `r` a key that repeats and `w` the wheel. `'` is the other keyboard.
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
        first => What::Key { code, again: first == b'r' },
    };
    let from = u64::from(what.ends_with('\''));
    Heard { what: what_it_is, held: held.chars().map(bit).sum(), from }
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

// spec: docs/specs/keys-on-screen.md#1,2,3,4,5,6,14
#[test]
fn what_was_pressed_shows_as_the_rules_say() {
    let usual = Settings::default().rules;
    assert!(usual.iter().any(|rule| rule.starts_with("off ")), "it ships and is off");
    let strict =
        json!(usual.iter().map(|rule| rule.trim_start_matches("off ")).collect::<Vec<_>>());
    // The rules, what was pressed, and what shows.
    for [rules, pressed, shows] in table(
        r#"
        usual | cs 0, m 48, g 122, s 49, casmg 122, g 123, _ 300 | ⌃⇧ A, ⌘ Tab, F1, ⇧ Space, ⌃⌥⇧⌘ F1, ←, Key 300
        usual | m +55, _ +55, M +54, _ +54, g +63, _ +63 | -, ⌘, -, ⌘ right, -, fn
        usual | c +59, ca +58, a +59, _ +58 | -, -, -, ⌃⌥
        usual | m +55, m 48, _ +55, m +55, _ +55 | -, ⌘ Tab, -, -, ⌘
        usual | m +55, m b1, _ +55, c +59, c w, _ +59 | -, -, -, -, -, -
        usual | L +57, mL +55, L +55 | Caps Lock, -, ⌘
        usual | _ 0, _ 43, _ 39, _ 18, _ 44, _ 19 | -, -, -, -, -, -
        usual | s 0, s 18, s 44, s 43 | ⇧ ש, -, -, -
        usual | _ 49, _ 36, _ 53, g 126 | Space, Enter, Esc, ↑
        usual | m 18, cs 43, a 39, ms 0 | ⌘ 1, ⌃⇧ ,, ⌥ ,, ⇧⌘ A
        words | casm 122 | CtrlOptionShiftCmd F1
        strict | s 0, sm 0, s 49 | -, ⇧⌘ A, ⇧ Space
        none | _ 122, m 48 | -, -
        show is:function | _ 122, _ 122', _ r125', _ b4, m 48 | F1, F1, -, -, -
        show; hide is:repeat | _ 122, _ 122', _ r125', _ b4, m 48 | F1, F1, -, Mouse 4, ⌘ Tab
        show is:external | _ 122, _ 122', _ r125', _ b4, m 48 | -, F1, ↓, -, -
        show keyboard:"tide pad" key:f1 | _ 122, _ 122', _ r125' | F1, -, -
        show; hide app:"tide pool"; show key:tab|f1 | _ 122, _ r125', _ b4, m 48 | F1, -, -, ⌘ Tab
        show is:mouse; off hide is:mouse; show is:cmd | _ 122, _ b4, m 48 | -, Mouse 4, ⌘ Tab
        show is:tap | m +55, _ +55, m 48 | -, ⌘, -
        "#,
    ) {
        let settings = match rules {
            "usual" => json!({}),
            "words" => json!({ "modifiers": "words" }),
            "strict" => json!({ "rules": strict }),
            "none" => json!({ "rules": [] }),
            rules => json!({ "rules": rules.split("; ").collect::<Vec<_>>() }),
        };
        assert_eq!(seen(&mut Show::default(), &settings, pressed), shows, "{rules} {pressed}");
    }
    // The same before macOS told the layout.
    let first = Wanted::read(&Value::Null).expect("valid").rules;
    for code in (0..=50).filter(|code| ![10, 36, 48, 49].contains(code)) {
        let shows = [0, 0x8].map(|held| {
            let press = Heard { what: What::Key { code, again: false }, held, from: 0 };
            first.shows(&Hands::default().hear(press, None).expect("a key").item)
        });
        assert_eq!(shows, [false, true], "place {code}");
    }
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
        "on place size offset theme duration most stack repeats modifiers rules screen fade unshared",
        "what people change most comes first in the form"
    );
    let known = schema["properties"].as_object().expect("properties");
    assert!(known.keys().all(|key| order.contains(&key.as_str())) && known.len() == order.len());

    let mut board = navgator_core::popup::Board::default();
    let style = Style { most: 12, ..Style::default() };
    let sample = keys.sample(&json!({ "modifiers": "words" }));
    sample.into_iter().for_each(|one| board.add(one, &style, usize::MAX));
    let last = board.shown().last().expect("keys");
    assert_eq!((board.shown().len(), &last.0.signs[..], last.1), (12, &["Shift".into()][..], 2));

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
    for (rule, why) in [("is:letter", "show or hide"), ("hide is:", "no search")] {
        keys.configure(&json!({ "on": true })).expect("valid");
        let wrong = json!({ "on": true, "rules": ["show", rule] });
        assert!(keys.configure(&wrong).expect_err("a mistake").to_string().contains(why));
        assert_eq!(*keys.wanted.held(), Wanted::default(), "nothing shows");
    }
}

#[test]
#[ignore = "it measures, and checks nothing"]
fn speed_of_a_key() {
    let (mut show, wanted) = (Show::<Reef>::default(), Wanted::read(&Value::Null).expect("valid"));
    let mut press = |held| usize::from(show.hear(heard(held), &wanted).is_some());
    speed::report("1000 keys", 100, || (0..500).map(|_| press("_ 0") + press("cs 0")).sum());
}
