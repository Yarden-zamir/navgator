//! Keys that act as other keys, such as Caps Lock as Escape.
//!
//! macOS does it itself: each keyboard has a table, and navgator only writes
//! that. So it costs nothing for a key press, works in every app and for every
//! password, and goes on when navgator is gone. A restart of the Mac or a new
//! connection of a keyboard empties the table, and then navgator writes it
//! again.

use crate::tools::plain;
use navgator_core::{
    item::Icon,
    plugin::{Info, News, Plugin},
    problem::Problem,
    sync::Held,
};
use objc2::{msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    ffi::{c_char, c_void},
    sync::{
        mpsc::{self, Sender},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::Duration,
};

const ID: &str = "keyboard";
/// Letters and the like.
const KEYS: u64 = 0x07_0000_0000;
/// The key with the globe, on keyboards of Apple.
const FN: u64 = 0xff_0000_0003;
const TABLE: &str = "UserKeyMapping";
const FROM: &str = "HIDKeyboardModifierMappingSrc";
const TO: &str = "HIDKeyboardModifierMappingDst";
/// A new keyboard is not ready at once.
const SETTLE: Duration = Duration::from_millis(500);

/// The names of keys that are not one letter, with their numbers in the
/// standard of USB. A name says the place on a keyboard of the US.
const NAMED: &[(&str, u64)] = &[
    ("enter", 0x28),
    ("escape", 0x29),
    ("backspace", 0x2a),
    ("tab", 0x2b),
    ("space", 0x2c),
    ("-", 0x2d),
    ("=", 0x2e),
    ("[", 0x2f),
    ("]", 0x30),
    ("\\", 0x31),
    (";", 0x33),
    ("'", 0x34),
    ("`", 0x35),
    (",", 0x36),
    (".", 0x37),
    ("/", 0x38),
    ("caps-lock", 0x39),
    ("print-screen", 0x46),
    ("scroll-lock", 0x47),
    ("pause", 0x48),
    ("insert", 0x49),
    ("home", 0x4a),
    ("page-up", 0x4b),
    ("delete", 0x4c),
    ("end", 0x4d),
    ("page-down", 0x4e),
    ("right", 0x4f),
    ("left", 0x50),
    ("down", 0x51),
    ("up", 0x52),
    // Left of 1 on a keyboard of Europe.
    ("section", 0x64),
    ("menu", 0x65),
    ("left-ctrl", 0xe0),
    ("left-shift", 0xe1),
    ("left-alt", 0xe2),
    ("left-cmd", 0xe3),
    ("right-ctrl", 0xe4),
    ("right-shift", 0xe5),
    ("right-alt", 0xe6),
    ("right-cmd", 0xe7),
];

fn number(name: &str) -> Option<u64> {
    let one = match name.as_bytes() {
        [letter @ b'a'..=b'z'] => Some(0x04 + u64::from(letter - b'a')),
        b"0" => Some(0x27),
        [digit @ b'1'..=b'9'] => Some(0x1e + u64::from(digit - b'1')),
        _ => None,
    };
    let function = || match name.strip_prefix('f')?.parse::<u64>().ok()? {
        number @ 1..=12 => Some(0x3a + number - 1),
        number @ 13..=24 => Some(0x68 + number - 13),
        _ => None,
    };
    let named = || NAMED.iter().find(|known| known.0 == name).map(|known| known.1);
    one.or_else(function).or_else(named).map(|number| KEYS | number)
}

/// Lists of texts, so that the page of the settings can edit them.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// On every keyboard: the key that you press and the one that it is, such as caps-lock > escape
    all: Vec<String>,
    /// The same, only on the keyboard of the Mac itself
    built_in: Vec<String>,
    /// The same, only on other keyboards
    external: Vec<String>,
}

type Table = BTreeMap<u64, u64>;

/// The tables for the built-in keyboard and for all others.
#[derive(Clone, Debug, Default, PartialEq)]
struct Tables {
    built_in: Table,
    external: Table,
}

fn table(swaps: &[String]) -> Result<Table, Problem> {
    let wrong = |why: String| Problem::new("[plugins.keyboard] is wrong").because(why);
    let mut table = Table::new();
    for swap in swaps {
        let small = swap.to_lowercase();
        let (from, to) = small
            .split_once('>')
            .map(|(from, to)| (from.trim(), to.trim()))
            .ok_or_else(|| wrong(format!("{swap:?} is not like \"caps-lock > escape\"")))?;
        let key = |name: &str| {
            number(name)
                .ok_or_else(|| wrong(format!("{name:?} in {swap:?} is no key that navgator knows")))
        };
        // Macs do not take another key for the globe, so it is only the first.
        let from = if from == "fn" { FN } else { key(from)? };
        if table.insert(from, key(to)?).is_some() {
            return Err(wrong(format!("The first key of {swap:?} is there twice")));
        }
    }
    Ok(table)
}

/// All swaps count at once, so two keys can change places. One for a certain
/// keyboard wins over one for all.
fn tables(settings: &Settings) -> Result<Tables, Problem> {
    let with = |own: &[String]| -> Result<Table, Problem> {
        let mut all = table(&settings.all)?;
        all.extend(table(own)?);
        Ok(all)
    };
    Ok(Tables { built_in: with(&settings.built_in)?, external: with(&settings.external)? })
}

/// What a keyboard should have: ours, and what others put there. `before` is
/// what we wrote the last time.
fn merged(now: &Table, before: &Table, wanted: &Table) -> Table {
    let mut table = now.clone();
    table.retain(|from, to| before.get(from) != Some(to));
    table.extend(wanted);
    table
}

type Ref = *const c_void;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOHIDEventSystemClientCreateSimpleClient(allocator: Ref) -> *mut AnyObject;
    fn IOHIDEventSystemClientCopyServices(client: Ref) -> *mut NSArray<AnyObject>;
    fn IOHIDServiceClientConformsTo(service: Ref, page: u32, usage: u32) -> u8;
    fn IOHIDServiceClientCopyProperty(service: Ref, key: Ref) -> *mut AnyObject;
    fn IOHIDServiceClientSetProperty(service: Ref, key: Ref, value: Ref) -> u8;
    fn IONotificationPortCreate(port: u32) -> *mut c_void;
    fn IONotificationPortSetDispatchQueue(port: *mut c_void, queue: *mut c_void);
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceAddMatchingNotification(
        port: *mut c_void,
        kind: *const c_char,
        matching: *mut c_void,
        call: extern "C" fn(*mut c_void, u32),
        info: *mut c_void,
        all: *mut u32,
    ) -> i32;
    fn IOIteratorNext(all: u32) -> u32;
    fn IOObjectRelease(object: u32) -> i32;
}

extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: *mut c_void) -> *mut c_void;
}

struct Board {
    service: Retained<AnyObject>,
    built_in: bool,
}

impl Board {
    fn at(&self) -> Ref {
        Retained::as_ptr(&self.service).cast()
    }

    fn property(&self, key: &str) -> Option<Retained<AnyObject>> {
        let key = NSString::from_str(key);
        // SAFETY: a copy belongs to us, and null is nothing.
        unsafe {
            let value = IOHIDServiceClientCopyProperty(self.at(), Retained::as_ptr(&key).cast());
            Retained::from_raw(value)
        }
    }

    fn table(&self) -> Table {
        let number = |entry: &AnyObject, key: &str| {
            let entry = entry.downcast_ref::<NSDictionary>()?;
            let key = NSString::from_str(key);
            // SAFETY: a dictionary answers for every key.
            let value: Option<Retained<AnyObject>> =
                unsafe { msg_send![entry, objectForKey: &*key] };
            Some(value?.downcast_ref::<NSNumber>()?.as_u64())
        };
        let table = self.property(TABLE);
        let entries = table.as_deref().and_then(|table| table.downcast_ref::<NSArray>());
        let entries = entries.map(NSArray::to_vec).unwrap_or_default();
        entries.iter().filter_map(|one| Some((number(one, FROM)?, number(one, TO)?))).collect()
    }

    fn write(&self, table: &Table) -> bool {
        let keys = [NSString::from_str(FROM), NSString::from_str(TO)];
        let entries = table.iter().map(|(from, to)| {
            let numbers = [NSNumber::new_u64(*from), NSNumber::new_u64(*to)];
            NSDictionary::from_slices(&[&*keys[0], &*keys[1]], &[&*numbers[0], &*numbers[1]])
        });
        let entries = NSArray::from_retained_slice(&entries.collect::<Vec<_>>());
        let key = NSString::from_str(TABLE);
        // SAFETY: a plain list of dictionaries with numbers, as Apple's own
        // `hidutil` writes it.
        unsafe {
            let entries = Retained::as_ptr(&entries).cast();
            IOHIDServiceClientSetProperty(self.at(), Retained::as_ptr(&key).cast(), entries) != 0
        }
    }
}

/// The keyboards that are here now. The client has to live as long as they do.
fn boards() -> Option<(Retained<AnyObject>, Vec<Board>)> {
    // SAFETY: `Create` and `Copy` give objects that belong to us.
    unsafe {
        let client =
            Retained::from_raw(IOHIDEventSystemClientCreateSimpleClient(std::ptr::null()))?;
        let services = IOHIDEventSystemClientCopyServices(Retained::as_ptr(&client).cast());
        let services = Retained::from_raw(services)?;
        let boards = services.to_vec().into_iter().filter(|service| {
            // Page 1, usage 6: a keyboard.
            IOHIDServiceClientConformsTo(Retained::as_ptr(service).cast(), 1, 6) != 0
        });
        let boards = boards.map(|service| {
            let board = Board { service, built_in: false };
            let built_in = board.property("Built-In");
            let number = built_in.as_deref().and_then(|yes| yes.downcast_ref::<NSNumber>());
            Board { built_in: number.is_some_and(NSNumber::as_bool), ..board }
        });
        Some((client, boards.collect()))
    }
}

/// Write the tables where they are not there yet.
fn write(wanted: &Tables, before: &Tables) -> Result<(), Problem> {
    let no = || {
        Problem::new("Your swapped keys do not work")
            .because("macOS does not let navgator write the table of the keyboard.")
    };
    let (_client, boards) = boards().ok_or_else(no)?;
    for board in boards {
        let (wanted, before) = match board.built_in {
            true => (&wanted.built_in, &before.built_in),
            false => (&wanted.external, &before.external),
        };
        let now = board.table();
        let table = merged(&now, before, wanted);
        if table != now && !board.write(&table) {
            return Err(no());
        }
    }
    Ok(())
}

/// Tell for each keyboard that comes, also after the Mac slept.
fn on_new_board(send: Sender<()>) {
    extern "C" fn came(info: *mut c_void, all: u32) {
        // SAFETY: `info` lives as long as the process, and each object that
        // comes out is released once. Without that, macOS tells only once.
        unsafe {
            loop {
                let one = IOIteratorNext(all);
                if one == 0 {
                    break;
                }
                IOObjectRelease(one);
            }
            // Without the thread nobody needs to know.
            let _ = (*info.cast::<Sender<()>>()).send(());
        }
    }
    let info = Box::into_raw(Box::new(send)).cast();
    let mut all = 0;
    // SAFETY: the port, the queue and `info` stay until the process ends.
    unsafe {
        let port = IONotificationPortCreate(0);
        let queue = dispatch_queue_create(c"navgator.keyboard".as_ptr(), std::ptr::null_mut());
        IONotificationPortSetDispatchQueue(port, queue);
        let matching = IOServiceMatching(c"IOHIDEventService".as_ptr());
        let kind = c"IOServiceFirstMatch".as_ptr();
        if IOServiceAddMatchingNotification(port, kind, matching, came, info, &mut all) == 0 {
            // Those that are here already. It starts to tell after that.
            came(info, all);
        }
    }
}

#[derive(Default)]
pub struct Keyboard {
    wanted: Arc<Mutex<Tables>>,
    /// Only the app has it: the command line never writes a table.
    bell: OnceLock<Sender<()>>,
}

impl Plugin for Keyboard {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Keyboard".to_string(),
            about: "Keys that act as other keys, on the keyboards that you choose".to_string(),
            icon: Icon::glyph("\u{f11c}"),
            source: plain(),
            settings: Some(json!(schemars::schema_for!(Settings))),
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = serde_json::from_value::<Option<Settings>>(settings.clone())
            .map_err(|error| Problem::new("[plugins.keyboard] is wrong").because(error))?;
        // With a mistake, the keys stay as they are.
        *self.wanted.held() = tables(&settings.unwrap_or_default())?;
        self.ring();
        Ok(())
    }

    fn follow(&self, news: News) {
        let (send, bell) = mpsc::channel();
        if self.bell.set(send.clone()).is_err() {
            return;
        }
        let wanted = Arc::clone(&self.wanted);
        let work = move || {
            on_new_board(send);
            let mut before = Tables::default();
            loop {
                let Some(is_on) = news.wanted() else { return };
                let now = if is_on { wanted.held().clone() } else { Tables::default() };
                // Someone without swaps has a table that is none of our business.
                if now != Tables::default() || before != Tables::default() {
                    match write(&now, &before) {
                        Ok(()) => before = now,
                        Err(problem) => news.trouble(problem),
                    }
                }
                if bell.recv().is_err() {
                    return;
                }
                thread::sleep(SETTLE);
                while bell.try_recv().is_ok() {}
            }
        };
        let thread = thread::Builder::new().name("navgator-keyboard".to_string());
        thread.spawn(work).expect("the system starts a thread");
    }

    fn shown(&self) {
        // Another program can have written its own table meanwhile.
        self.ring();
    }
}

impl Keyboard {
    fn ring(&self) {
        if let Some(bell) = self.bell.get() {
            // Without the thread the app ends.
            let _ = bell.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> Result<Tables, Problem> {
        tables(&toml::from_str(text).expect("a config"))
    }

    #[test]
    fn keys_have_the_numbers_of_the_standard() {
        let known = [("a", 4), ("z", 0x1d), ("1", 0x1e), ("9", 0x26), ("0", 0x27), ("f1", 0x3a)];
        let more = [("f12", 0x45), ("f13", 0x68), ("f24", 0x73), ("`", 0x35), ("left-cmd", 0xe3)];
        for (name, usage) in known.into_iter().chain(more) {
            assert_eq!(number(name), Some(KEYS | usage), "{name}");
        }
        for name in ["", "f0", "f25", "ä", "cmd", "fn", "ff"] {
            assert_eq!(number(name), None, "{name:?}");
        }
        let names = NAMED.iter().map(|one| one.0).collect::<std::collections::HashSet<_>>();
        assert_eq!(names.len(), NAMED.len());
    }

    #[test]
    fn two_keys_can_change_places_on_one_keyboard() {
        let tables = of("all = [\"fn > left-cmd\", \"caps-lock > escape\"]\n\
            built_in = [\"left-alt > left-ctrl\", \"left-ctrl > left-alt\", \"Caps-Lock>`\"]");
        let tables = tables.unwrap();
        let caps = KEYS | 0x39;
        assert_eq!(tables.external, Table::from([(FN, KEYS | 0xe3), (caps, KEYS | 0x29)]));
        assert_eq!(tables.built_in.len(), 4);
        assert_eq!(tables.built_in[&(KEYS | 0xe2)], KEYS | 0xe0);
        assert_eq!(tables.built_in[&caps], KEYS | 0x35);
    }

    #[test]
    fn a_mistake_is_named_and_changes_nothing() {
        for (text, part) in [
            ("all = [\"hyper > a\"]", "hyper"),
            ("all = [\"a > fn\"]", "fn"),
            ("all = [\"a\"]", "is not like"),
            ("all = [\"a > b\", \"a > c\"]", "twice"),
        ] {
            assert!(of(text).unwrap_err().to_string().contains(part), "{text}");
        }
        let keyboard = Keyboard::default();
        keyboard.configure(&json!({"all": ["a > b"]})).unwrap();
        let before = keyboard.wanted.held().clone();
        assert!(keyboard.configure(&json!({"all": ["a > ?"]})).is_err());
        assert_eq!(*keyboard.wanted.held(), before);
    }

    #[test]
    fn what_other_programs_wrote_stays() {
        let (now, before) = (Table::from([(1, 2), (3, 4), (5, 6)]), Table::from([(1, 2), (5, 9)]));
        let table = merged(&now, &before, &Table::from([(7, 8), (3, 1)]));
        // 5 was ours, and someone changed it since.
        assert_eq!(table, Table::from([(3, 1), (5, 6), (7, 8)]));
        assert_eq!(merged(&table, &Table::from([(7, 8)]), &Table::new()).len(), 2);
    }

    /// It writes a swap of two keys that no keyboard of Apple has, and takes it
    /// back: `cargo test -p navgator-local real_table -- --ignored`
    #[test]
    #[ignore = "it changes the keyboards of this Mac for a moment"]
    fn the_real_table_takes_a_swap_and_gives_it_back() {
        let all =
            || boards().map(|(_, all)| all.iter().map(Board::table).collect::<Vec<_>>()).unwrap();
        let start = all();
        assert!(!start.is_empty(), "no keyboard");
        let swap = Table::from([(KEYS | 0x73, KEYS | 0x72)]);
        let ours = Tables { built_in: swap.clone(), external: swap };
        write(&ours, &Tables::default()).unwrap();
        let with = all();
        write(&Tables::default(), &ours).unwrap();
        assert!(
            with.iter().all(|table| table.get(&(KEYS | 0x73)) == Some(&(KEYS | 0x72))),
            "{with:?}"
        );
        assert_eq!(all(), start);
    }
}
