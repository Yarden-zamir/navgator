//! Random texts: passwords, ids, keys and words.

use super::{item, list, plain, unknown};
use navgator_core::{
    doc::{Block, Doc},
    item::{Icon, Item, Tier},
    plugin::{
        Action, Batch, Effect, Hand, Info, Kind, Outcome, Plugin, Scan, Sink, Step, Tab, Values,
    },
    problem::Problem,
    secret::Secret,
    sync::Held,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{fs::File, io::Read, sync::Mutex};

const ID: &str = "generator";
const RANDOM: &str = "random";
const DICTIONARY: &str = "/usr/share/dict/words";
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// How long a password is (4 to 512 signs)
    length: usize,
    /// Signs of a password beside letters and digits
    signs: String,
    /// How many words (1 to 24, from /usr/share/dict/words)
    words: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self { length: 20, signs: "!@#$%^&*-_=+?".to_string(), words: 4 }
    }
}

/// Id, name, other words for it, and what it is.
const ALL: &[(&str, &str, &str, &str)] = &[
    ("password", "Password", "random string secret generate", "Letters, digits and signs"),
    ("letters", "Letters and digits", "random string token generate", "Without other signs"),
    ("words", "Random words", "passphrase password generate", "Easy to read out"),
    ("uuid", "UUID", "guid id random generate", "Such as 7f3c…"),
    ("hex", "Hex key", "random secret token generate 32 bytes", "32 random bytes"),
];

/// macOS never runs out of random bytes.
fn bytes<const N: usize>() -> Result<[u8; N], Problem> {
    let mut bytes = [0; N];
    let read = File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes));
    read.map_err(|error| Problem::new("There is nothing random").because(error))?;
    Ok(bytes)
}

/// A number below `limit`, all as likely.
fn below(limit: usize) -> Result<usize, Problem> {
    let limit = u64::try_from(limit.max(1)).unwrap_or(1);
    let fair = u64::MAX - u64::MAX % limit;
    loop {
        let number = u64::from_le_bytes(bytes()?);
        if number < fair {
            return Ok((number % limit) as usize);
        }
    }
}

fn of(signs: &str, length: usize) -> Result<String, Problem> {
    let signs = signs.chars().collect::<Vec<_>>();
    (0..length).map(|_| Ok(signs[below(signs.len())?])).collect()
}

fn make(what: &str, settings: &Settings) -> Result<String, Problem> {
    let length = settings.length.clamp(4, 512);
    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    match what {
        "password" => of(&format!("{LETTERS}{}", settings.signs), length),
        "letters" => of(LETTERS, length),
        "hex" => Ok(hex(&bytes::<32>()?)),
        "uuid" => {
            let mut id = bytes::<16>()?;
            (id[6], id[8]) = (id[6] & 0x0f | 0x40, id[8] & 0x3f | 0x80);
            let id = hex(&id);
            let parts = [&id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..]];
            Ok(parts.join("-"))
        }
        "words" => {
            let text = std::fs::read_to_string(DICTIONARY)
                .map_err(|error| Problem::new("macOS has no list of words").because(error))?;
            let fits = |word: &&str| {
                (4..=7).contains(&word.len()) && word.bytes().all(|byte| byte.is_ascii_lowercase())
            };
            let all = text.lines().filter(fits).collect::<Vec<_>>();
            let words = (0..settings.words.clamp(1, 24)).map(|_| Ok(all[below(all.len())?]));
            Ok(words.collect::<Result<Vec<_>, Problem>>()?.join("-"))
        }
        _ => Err(unknown()),
    }
}

#[derive(Default)]
pub struct Generator {
    settings: Mutex<Settings>,
}

fn what(item: &Item) -> Option<&str> {
    item.id.as_str().strip_prefix("generator:")
}

impl Plugin for Generator {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Random texts".to_string(),
            about:
                "A password, a UUID, a key or some words (/dev/urandom). The clipboard history never keeps them"
                    .to_string(),
            icon: Icon::glyph("\u{f074}"),
            source: plain(),
            settings: Some(json!(schemars::schema_for!(Settings))),
            kinds: vec![Kind::new(RANDOM, "Random text", "")],
            private: true,
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = serde_json::from_value::<Option<Settings>>(settings.clone())
            .map_err(|error| Problem::new("[plugins.generator] is wrong").because(error))?;
        *self.settings.held() = settings.unwrap_or_default();
        Ok(())
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let all = ALL.iter().map(|(id, name, words, about)| {
            let mut item = item(format!("generator:{id}"), RANDOM, name, "\u{f074}");
            item.about = Some(about.to_string());
            item.tier = Tier::Here;
            item.facts.insert("holds".to_string(), words.to_string());
            item
        });
        list(all.collect(), &sink);
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        what(item).map(|_| Tab::new("some", "Examples", "\u{f074}").rank(60)).into_iter().collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        let settings = self.settings.held().clone();
        let what = what(item).unwrap_or_default();
        let some = (0..6).map(|_| make(what, &settings)).collect::<Result<Vec<_>, _>>();
        sink.end(some.map(|some| {
            let text = format!("```\n{}\n```", some.join("\n"));
            Doc::of([
                Block::note("Examples. Each paste makes a new one, which nobody has seen."),
                Block::Markdown { text, base: None, pictures: None },
            ])
        }));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if what(item).is_none() {
            return Vec::new();
        }
        vec![
            Action::new("paste", "Paste a new one", "\u{f0ea}").rank(1000),
            Action::new("copy", "Copy a new one", "\u{f0c5}").rank(999),
        ]
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let settings = self.settings.held().clone();
        let text = make(item.and_then(what).unwrap_or_default(), &settings);
        sink.finish(text.map(|text| {
            let what = Hand::Secret(Secret::new(text));
            Outcome::default().then(Effect::Hand { what, paste: action == "paste" })
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_one_is_new_and_has_its_form() {
        let settings = Settings { length: 24, signs: "!".to_string(), words: 3 };
        for (what, ..) in ALL {
            let [one, two] = [(); 2].map(|()| make(what, &settings).expect(what));
            assert_ne!(one, two, "{what}");
            let right = match *what {
                "password" | "letters" => one.len() == 24,
                "hex" => one.len() == 64,
                "uuid" => one.len() == 36 && one.as_bytes()[14] == b'4',
                _ => one.split('-').count() == 3,
            };
            assert!(right, "{what}: {one}");
        }
        assert!((0..500).all(|_| below(3).expect("a number") < 3));
    }
}
