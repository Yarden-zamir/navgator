//! Random texts: passwords, ids, keys and words.

use super::{item, unknown};
use navgator_core::{
    doc::{Block, Doc},
    item::{Icon, Item, Tier},
    plugin::{
        self, Action, Batch, Effect, Hand, Info, Kind, Plugin, Scan, Sink, Step, Tab, Values,
    },
    problem::Problem,
    secret::Secret,
    sync::Held,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::{fs::File, io::Read, sync::Mutex};

const ID: &str = "generator";
const RANDOM: &str = "random";
const DICTIONARY: &str = "/usr/share/dict/words";
const LETTERS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// How long a password is (4 to 512 signs)
    #[schemars(title = "Length of a password")]
    length: usize,
    /// Signs of a password beside letters and digits
    #[schemars(title = "Signs in a password")]
    signs: String,
    /// How many words (1 to 24, from /usr/share/dict/words)
    #[schemars(title = "Random words")]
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
pub(crate) fn bytes<const N: usize>() -> Result<[u8; N], Problem> {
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
        Info::new(ID, "Random texts", Icon::glyph("\u{f074}"))
            .about("A password, a UUID, a key or some words (/dev/urandom). The clipboard history never keeps them")
            .settings::<Settings>()
            .brings([Kind::new(RANDOM, "Random text", "")])
            .private()
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        *self.settings.held() = plugin::settings(ID, settings)?;
        Ok(())
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let all = ALL.iter().map(|(id, name, words, about)| {
            let mut item = item(format!("generator:{id}"), RANDOM, name, "\u{f074}");
            item.about = Some(about.to_string());
            item.tier = Tier::Here;
            item.add_fact("holds", *words);
            item
        });
        sink.list(Ok(all.collect()));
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
            Effect::Hand { what, paste: action == "paste" }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{brings, runs};
    use serde_json::json;

    // spec: docs/specs/clipboard.md#14
    #[test]
    fn each_one_is_new_a_secret_and_has_its_form() {
        let generator = Generator::default();
        generator.configure(&json!({ "length": 24, "signs": "!", "words": 3 })).expect("valid");
        for item in brings(&generator, None) {
            let make = || match runs(&generator, Some(&item), "paste").expect("one").then {
                Some(Effect::Hand { what: Hand::Secret(secret), paste: true }) => {
                    secret.reveal().to_string()
                }
                _ => panic!("no history may keep it"),
            };
            let (one, two) = (make(), make());
            assert_ne!(one, two, "{}", item.id);
            let right = match what(&item).expect("ours") {
                "password" | "letters" => one.len() == 24,
                "hex" => one.len() == 64,
                "uuid" => {
                    one.len() == 36 && one[14..].starts_with('4') && "89ab".contains(&one[19..20])
                }
                _ => one.split('-').count() == 3,
            };
            assert!(right, "{}: {one}", item.id);
        }
        assert!((0..500).all(|_| below(3).expect("a number") < 3));
    }
}
