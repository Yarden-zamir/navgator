//! Keys that act as other keys, such as Caps Lock as Escape.
//!
//! macOS does it itself: each keyboard has a table, and navgator only has it
//! written by `hidutil`, the tool of Apple for it. macOS also takes a table from
//! any other program, shows it to who asks, and then does not use it. So what
//! counts here is the table that the filter of the keyboard has.
//!
//! So it costs nothing for a key press, works in every app and for every
//! password, and goes on when navgator is gone. A restart of the Mac or a new
//! connection of a keyboard empties the table, and then navgator writes it
//! again.

// spec: docs/specs/shortcuts.md

use crate::run;
use navgator_core::{
    item::{Icon, Item},
    plugin::{self, Base, Cancel, Info, Plugin, Sink, Suggestion, Values},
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
    ptr,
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
/// Until a keyboard uses its new table.
const TAKES: Duration = Duration::from_millis(200);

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

/// A name as people read it: `Caps Lock`.
fn title(name: &str) -> String {
    let words = name.split('-').map(|word| match word.chars().next() {
        Some(first) => format!("{}{}", first.to_uppercase(), &word[first.len_utf8()..]),
        None => "-".to_string(),
    });
    if name == "-" {
        name.to_string()
    } else {
        words.collect::<Vec<_>>().join(" ")
    }
}

/// The first key of a swap, then the second one. What ends with a space waits
/// for that.
fn offers(typed: &str) -> Vec<Suggestion> {
    let (from, text) = match typed.split_once('>') {
        Some((from, text)) => (Some(from.trim()), text),
        None => (None, typed),
    };
    let text = text.trim().to_lowercase();
    let often = ["caps-lock", "fn"].into_iter().filter(|name| *name != "fn" || from.is_none());
    let (held, named) = NAMED.split_at(NAMED.len() - 8);
    let named = named.iter().chain(held).map(|one| one.0).filter(|name| *name != "caps-lock");
    let more = (1..=24).map(|at| format!("f{at}"));
    let more = more.chain(('a'..='z').chain('0'..='9').map(String::from));
    let all = often.chain(named).map(ToString::to_string).chain(more).map(|name| title(&name));
    let fits = all.filter(|name| name.to_lowercase().contains(&text));
    let offer = |name: String| match from {
        Some(from) => Suggestion::new(format!("{from} > {name}")).label(name),
        None => Suggestion::new(format!("{name} > ")).label(name).about("is to be…"),
    };
    fits.map(offer).collect()
}

/// As [`title`] says it, or with lines.
fn number(name: &str) -> Option<u64> {
    let name = &*name.to_lowercase().replace(' ', "-");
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

#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// On every keyboard: choose the key that you press, then the one that it is. Written again after a restart, sleep or a new keyboard
    #[schemars(title = "Swapped keys (hidutil UserKeyMapping)")]
    all: Vec<String>,
    /// The same, only on the keyboard of the Mac itself. It wins over the one for all
    #[schemars(title = "Swapped keys, built-in keyboard")]
    built_in: Vec<String>,
    /// The same, only on other keyboards, by USB or Bluetooth. It wins over the one for all
    #[schemars(title = "Swapped keys, other keyboards")]
    external: Vec<String>,
}

fn schema() -> Value {
    let mut schema = json!(schemars::schema_for!(Settings));
    for (_, field) in schema["properties"].as_object_mut().into_iter().flatten() {
        field["suggest"] = json!(true);
    }
    schema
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
    fn IOHIDServiceClientGetRegistryID(service: Ref) -> *const AnyObject;
    fn IOHIDEventSystemClientCopyProperty(client: Ref, key: Ref) -> *mut AnyObject;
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

/// One keyboard that is here now.
#[derive(Clone, Debug, Default, PartialEq)]
struct Board {
    id: u64,
    built_in: bool,
    /// What tells it apart from the others, for `hidutil`.
    marks: BTreeMap<&'static str, u64>,
    /// What it does now.
    table: Table,
}

fn number_of(value: &AnyObject) -> Option<u64> {
    value.downcast_ref::<NSNumber>().map(NSNumber::as_u64)
}

fn get(from: &AnyObject, key: &str) -> Option<Retained<AnyObject>> {
    let from = from.downcast_ref::<NSDictionary>()?;
    let key = NSString::from_str(key);
    // SAFETY: a dictionary answers for every key.
    unsafe { msg_send![from, objectForKey: &*key] }
}

fn list_in(from: &AnyObject, key: &str) -> Vec<Retained<AnyObject>> {
    let list = get(from, key);
    let list = list.as_deref().and_then(|list| list.downcast_ref::<NSArray>());
    list.map(NSArray::to_vec).unwrap_or_default()
}

/// The tables that the filters of the keyboards use, by the number of each one.
fn used(client: &AnyObject) -> BTreeMap<u64, Table> {
    let key = NSString::from_str("ServiceRecords");
    // SAFETY: a copy belongs to us, and null is nothing.
    let records = unsafe {
        let client = ptr::from_ref(client).cast();
        let records = IOHIDEventSystemClientCopyProperty(client, Retained::as_ptr(&key).cast());
        Retained::from_raw(records)
    };
    let records = records.as_deref().and_then(|records| records.downcast_ref::<NSArray>());
    let records = records.map(NSArray::to_vec).unwrap_or_default();
    let table = |record: &Retained<AnyObject>| {
        let id = number_of(&*get(record, "IORegistryEntryID")?)?;
        let mut filters = list_in(record, "ServiceFilterDebug").into_iter();
        let entries = filters.find_map(|filter| {
            let plugin = get(&filter, "plugin")?;
            get(&plugin, TABLE).is_some().then(|| list_in(&plugin, TABLE))
        })?;
        let number = |entry: &AnyObject, key: &str| number_of(&*get(entry, key)?);
        let entry = |one: &Retained<AnyObject>| Some((number(one, "Src")?, number(one, "Dst")?));
        Some((id, entries.iter().filter_map(entry).collect()))
    };
    records.iter().filter_map(table).collect()
}

fn boards() -> Option<Vec<Board>> {
    // SAFETY: `Create` and `Copy` give objects that belong to us. The number of
    // a service belongs to the service. The client lives until all is read.
    unsafe {
        let client = Retained::from_raw(IOHIDEventSystemClientCreateSimpleClient(ptr::null()))?;
        let services = IOHIDEventSystemClientCopyServices(Retained::as_ptr(&client).cast());
        let services = Retained::from_raw(services)?.to_vec();
        let used = used(&client);
        let boards = services.iter().filter_map(|service| {
            let at: Ref = Retained::as_ptr(service).cast();
            // Page 1, usage 6: a keyboard.
            if IOHIDServiceClientConformsTo(at, 1, 6) == 0 {
                return None;
            }
            let property = |key: &str| {
                let key = NSString::from_str(key);
                let value = IOHIDServiceClientCopyProperty(at, Retained::as_ptr(&key).cast());
                number_of(&*Retained::from_raw(value)?)
            };
            let id = IOHIDServiceClientGetRegistryID(at).as_ref().and_then(number_of)?;
            let marks = ["VendorID", "ProductID", "LocationID"].into_iter();
            Some(Board {
                id,
                built_in: property("Built-In").is_some_and(|yes| yes != 0),
                marks: marks.filter_map(|key| Some((key, property(key)?))).collect(),
                table: used.get(&id).cloned().unwrap_or_default(),
            })
        });
        Some(boards.collect())
    }
}

/// What `hidutil` has to do for a keyboard: which one it is, and its table.
fn order(board: &Board, table: &Table) -> [String; 2] {
    let mut which = json!({ "PrimaryUsagePage": 1, "PrimaryUsage": 6 });
    for (key, mark) in &board.marks {
        which[*key] = json!(mark);
    }
    if board.built_in {
        which["Built-In"] = json!(true);
    }
    let entries = table.iter().map(|(from, to)| json!({ FROM: from, TO: to }));
    let table = json!({ TABLE: entries.collect::<Vec<_>>() });
    [which.to_string(), table.to_string()]
}

/// Write the tables where they are not there yet.
fn write(wanted: &Tables, before: &Tables) -> Result<(), Problem> {
    let no = |why: &str| Problem::new("Your swapped keys do not work").because(why);
    let look = || boards().ok_or_else(|| no("macOS does not say which keyboards there are."));
    let table = |board: &Board| {
        let (wanted, before) = match board.built_in {
            true => (&wanted.built_in, &before.built_in),
            false => (&wanted.external, &before.external),
        };
        merged(&board.table, before, wanted)
    };
    let mut wrote = BTreeMap::new();
    for board in look()? {
        let table = table(&board);
        if table != board.table {
            let [which, what] = order(&board, &table);
            let args = ["property", "--matching", &which, "--set", &what];
            run::output("/usr/bin/hidutil", &args, None, &Cancel::default())?;
            wrote.insert(board.id, table);
        }
    }
    if wrote.is_empty() {
        return Ok(());
    }
    // It says nothing when the keyboard does not take it.
    thread::sleep(TAKES);
    let wrong = look()?
        .into_iter()
        .any(|board| wrote.get(&board.id).is_some_and(|table| *table != board.table));
    if wrong {
        return Err(no("macOS took the table and does not use it."));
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
        let queue = dispatch_queue_create(c"navgator.keyboard".as_ptr(), ptr::null_mut());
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
            about: "Keys that act as other keys, on the keyboards that you choose (hidutil UserKeyMapping: macOS swaps them, also for passwords)".to_string(),
            icon: Icon::glyph("\u{f11c}"),
            source: Info::no_options(),
            settings: Some(schema()),
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = plugin::settings::<Settings>(ID, settings)?;
        // With a mistake, the keys stay as they are.
        *self.wanted.held() = tables(&settings)?;
        self.ring();
        Ok(())
    }

    fn suggest(
        &self,
        _: Option<&Item>,
        _: &str,
        field: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        sink.end(Ok(offers(values.get(field).map(String::as_str).unwrap_or_default())));
    }

    fn follow(&self, base: Base) {
        let (send, bell) = mpsc::channel();
        if self.bell.set(send.clone()).is_err() {
            return;
        }
        let wanted = Arc::clone(&self.wanted);
        let work = move || {
            on_new_board(send);
            let mut before = Tables::default();
            loop {
                let Some(is_on) = base.wanted() else { return };
                let now = if is_on { wanted.held().clone() } else { Tables::default() };
                // Someone without swaps has a table that is none of our business.
                if now != Tables::default() || before != Tables::default() {
                    match write(&now, &before) {
                        Ok(()) => before = now,
                        Err(problem) => base.trouble(problem),
                    }
                }
                if bell.recv().is_err() {
                    return;
                }
                thread::sleep(SETTLE);
                while bell.try_recv().is_ok() {}
            }
        };
        crate::watch::start("navgator-keyboard", work);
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

    /// What the form offers needs no typing and is no mistake.
    // spec: docs/specs/shortcuts.md#11
    // spec: docs/specs/forms.md#9
    #[test]
    fn every_offer_is_a_swap() {
        let firsts = offers("");
        assert_eq!((firsts.len(), &*firsts[0].value), (101, "Caps Lock > "));
        for first in &firsts {
            let second = offers(&format!("{}esc", first.value));
            assert!(table(&[second[0].value.clone()]).is_ok(), "{}", first.value);
        }
        let all = offers("Caps Lock > ").into_iter().map(|one| one.value);
        let of = |swap: String| table(&[swap]).expect("a swap").into_values().next();
        let numbers = all.map(of).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(numbers.len(), firsts.len() - 1, "every key but the globe");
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

    // spec: docs/specs/shortcuts.md#11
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

    // spec: docs/specs/shortcuts.md#14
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

    // spec: docs/specs/shortcuts.md#12
    #[test]
    fn what_other_programs_wrote_stays() {
        let (now, before) = (Table::from([(1, 2), (3, 4), (5, 6)]), Table::from([(1, 2), (5, 9)]));
        let table = merged(&now, &before, &Table::from([(7, 8), (3, 1)]));
        // 5 was ours, and someone changed it since.
        assert_eq!(table, Table::from([(3, 1), (5, 6), (7, 8)]));
        assert_eq!(merged(&table, &Table::from([(7, 8)]), &Table::new()).len(), 2);
    }

    // spec: docs/specs/shortcuts.md#11
    #[test]
    fn the_order_names_one_keyboard() {
        let marks = BTreeMap::from([("VendorID", 7), ("ProductID", 9)]);
        let board = Board { id: 1, built_in: true, marks, table: Table::new() };
        let [which, what] = order(&board, &Table::from([(1, 2)]));
        let which = serde_json::from_str::<Value>(&which).unwrap();
        assert_eq!((&which["VendorID"], &which["Built-In"]), (&json!(7), &json!(true)));
        let what = serde_json::from_str::<Value>(&what).unwrap();
        assert_eq!(what, json!({ TABLE: [{ FROM: 1, TO: 2 }] }));
        let other = Board { built_in: false, ..board };
        assert!(!order(&other, &Table::new())[0].contains("Built-In"));
    }

    /// It writes a swap of two keys that no keyboard of Apple has, and takes it
    /// back: `cargo test -p navgator-plugins real_table -- --ignored`
    #[test]
    #[ignore = "it changes the keyboards of this Mac for a moment"]
    fn the_real_table_takes_a_swap_and_gives_it_back() {
        let all = || {
            let boards = boards().unwrap().into_iter();
            boards.map(|board| (board.id, board.table)).collect::<BTreeMap<_, _>>()
        };
        let start = all();
        println!("{} keyboards, swaps in use: {:?}", start.len(), start.values().map(Table::len));
        assert!(!start.is_empty(), "no keyboard");
        let swap = Table::from([(KEYS | 0x73, KEYS | 0x72)]);
        let ours = Tables { built_in: swap.clone(), external: swap };
        write(&ours, &Tables::default()).unwrap();
        let with = all();
        write(&Tables::default(), &ours).unwrap();
        let has = |table: &Table| table.get(&(KEYS | 0x73)) == Some(&(KEYS | 0x72));
        assert!(with.values().all(has), "{with:?}");
        assert_eq!(all(), start);
    }
}
