//! The language of the search box, the rules, and "when does this apply".
//!
//! ```text
//! kitchen "exact words" !not   text
//! @owner  #tag                 below something; with a tag
//! is:dirty  kind:repo          a flag; a kind
//! in:github  has:Cargo.toml    the source; a file inside
//! lang:rust|go  stars:>100     any fact, with choices and comparisons
//! changed:<7d                  changed less than seven days ago
//! ```
//!
//! All terms must hold. `!` or `-` before a term turns it around. Each `key:`
//! takes choices, such as `is:dirty|fork`.

// spec: docs/specs/search.md

use crate::item::Item;
use schemars::{gen::SchemaGenerator, schema::Schema, JsonSchema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{fmt, ops::Range, sync::Arc};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub terms: Vec<Term>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Term {
    pub not: bool,
    pub test: Test,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Test {
    /// `exact` asks for the words as they are, not for something like them.
    Text { text: String, exact: bool },
    /// The item says one of these values about a key, such as `rust|go`. There is
    /// at least one.
    Says { key: Key, op: Op, values: Vec<String> },
}

/// What a term asks about. Each has a word of its own in the search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// `#`
    Tag,
    /// `@`: something above the item.
    Above,
    /// `is:`, a flag or the kind.
    Is,
    Kind,
    /// `in:`, a source.
    In,
    /// `has:`, a file inside.
    Has,
    /// `view:`, which the list knows and an item does not.
    View,
    Time(Time),
    /// Any other word.
    Fact(String),
}

/// The times of an item, which a term compares with now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Time {
    Changed,
    Created,
    Opened,
    Recent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Is,
    Less,
    More,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        Self { terms: places(text).into_iter().filter_map(|(at, _)| term(&text[at])).collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// The words to look for in names, for the ranking.
    pub fn words(&self) -> impl Iterator<Item = &str> {
        self.terms.iter().filter_map(|term| match &term.test {
            Test::Text { text, .. } if !term.not => Some(text.as_str()),
            _ => None,
        })
    }

    /// Everything but the words: what an item must be, whatever its name.
    pub fn filters(&self, item: &Item, now: i64) -> bool {
        self.terms
            .iter()
            .filter(|term| term.not || !matches!(term.test, Test::Text { .. }))
            .all(|term| term.holds(item, now))
    }

    /// Its answer changes with the time, also when no item does.
    pub fn asks_time(&self) -> bool {
        let mut tests = self.terms.iter().map(|term| &term.test);
        tests.any(|test| matches!(test, Test::Says { key: Key::Time(_), .. }))
    }

    /// The whole query, for rules. Words are looked up as they are.
    pub fn matches(&self, item: &Item, now: i64) -> bool {
        self.terms.iter().all(|term| term.holds(item, now))
    }
}

/// A query of the config: `when` of a rule, an action or a preview. It is read
/// once, and says its text as the user wrote it. An empty one fits everything.
#[derive(Clone, Debug, Default)]
pub struct Filter {
    /// Shared with each item that a rule hides.
    text: Arc<str>,
    query: Query,
}

impl Filter {
    pub fn text(&self) -> &Arc<str> {
        &self.text
    }

    pub fn query(&self) -> &Query {
        &self.query
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn matches(&self, item: &Item, now: i64) -> bool {
        self.query.matches(item, now)
    }
}

impl<T: AsRef<str>> From<T> for Filter {
    fn from(text: T) -> Self {
        let text = text.as_ref();
        Self { text: text.into(), query: Query::parse(text) }
    }
}

/// The text says all of it.
impl PartialEq for Filter {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl fmt::Display for Filter {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.text)
    }
}

impl Serialize for Filter {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.text)
    }
}

impl<'de> Deserialize<'de> for Filter {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from).map(Self::from)
    }
}

/// In a schema it is a text like any other.
impl JsonSchema for Filter {
    fn is_referenceable() -> bool {
        String::is_referenceable()
    }

    fn schema_name() -> String {
        String::schema_name()
    }

    fn json_schema(all: &mut SchemaGenerator) -> Schema {
        String::json_schema(all)
    }
}

impl Term {
    fn told(&self) -> String {
        let text = match &self.test {
            Test::Text { text, .. } => format!("says “{text}”"),
            Test::Says { key, op, values } => {
                let value = values.join(" or ");
                match (key, op) {
                    (Key::Tag, _) => format!("tag {value}"),
                    (Key::Above, _) => format!("inside {value}"),
                    (Key::Is, _) => value,
                    (Key::In, _) => format!("from {value}"),
                    (Key::Has, _) => format!("has {value}"),
                    (Key::Time(time), Op::More) => {
                        format!("{} over {} ago", time.word(), age(&value))
                    }
                    (Key::Time(time), _) => {
                        let age = age(&value);
                        let age = age.strip_prefix("1 ").unwrap_or(&age);
                        format!("{} in the last {age}", time.word())
                    }
                    (key, Op::Is) => format!("{key} {value}"),
                    (key, Op::Less) => format!("{key} below {value}"),
                    (key, Op::More) => format!("{key} above {value}"),
                }
            }
        };
        let text = if self.not { format!("not {text}") } else { text };
        let first = text.chars().next().map_or(0, char::len_utf8);
        text[..first].to_uppercase() + &text[first..]
    }

    fn holds(&self, item: &Item, now: i64) -> bool {
        self.test.holds(item, now) != self.not
    }
}

impl Test {
    /// It asks for this value, as `is:dirty` does.
    pub fn asks(&self, wanted: &Key, value: &str) -> bool {
        matches!(self, Self::Says { key, values, .. }
            if key == wanted && values.iter().any(|one| one.eq_ignore_ascii_case(value)))
    }

    fn holds(&self, item: &Item, now: i64) -> bool {
        let (key, op, values) = match self {
            Self::Text { text, .. } => {
                let text = text.to_lowercase();
                let says = [&item.name].into_iter().chain(&item.prefix).chain(&item.about);
                return says.chain(&item.tags).any(|says| says.to_lowercase().contains(&text));
            }
            Self::Says { key, op, values } => (key, *op, values),
        };
        if *key == Key::Is {
            // Asked of every item while the user types, so it makes no list.
            let mut have = item.flags.iter().chain([&item.kind]);
            return have.any(|have| values.iter().any(|value| op.fits(key, have, value)));
        }
        let mut have = says(item, key);
        match key {
            // `changed:<7d`: the change is less than seven days old.
            Key::Time(time) => {
                let times = time.of(item).zip(seconds(&values[0]));
                return times.is_some_and(|(time, age)| match op {
                    Op::More => now.saturating_sub(time) > age,
                    _ => now.saturating_sub(time) < age,
                });
            }
            Key::Above => {
                let folder = item.path.as_deref().and_then(|path| path.rsplit_once('/'));
                have.extend(folder.into_iter().flat_map(|(folder, _)| folder.split('/')));
            }
            _ => {}
        }
        have.iter().any(|have| values.iter().any(|value| op.fits(key, have, value)))
    }
}

impl Time {
    fn of(self, item: &Item) -> Option<i64> {
        match self {
            Self::Changed => item.changed,
            Self::Created => item.created,
            Self::Opened => item.opened,
            Self::Recent => item.recent(),
        }
    }
}

impl Op {
    fn fits(self, key: &Key, have: &str, value: &str) -> bool {
        let number = |text: &str| text.parse::<f64>().ok();
        let numbers = || number(have).zip(number(value));
        match self {
            // `#lang` finds `lang/rust` too.
            Self::Is if *key == Key::Tag => {
                have.split_at_checked(value.len()).is_some_and(|(start, rest)| {
                    start.eq_ignore_ascii_case(value) && (rest.is_empty() || rest.starts_with('/'))
                })
            }
            Self::Is => have.eq_ignore_ascii_case(value),
            Self::Less => numbers().is_some_and(|(have, value)| have < value),
            Self::More => numbers().is_some_and(|(have, value)| have > value),
        }
    }
}

/// What an item says about a key, for the search box to offer.
pub(crate) fn says<'a>(item: &'a Item, key: &Key) -> Vec<&'a str> {
    let owner = item.prefix.iter().map(|prefix| prefix.trim_end_matches('/'));
    // The fact itself is all names in one text.
    let files = || item.fact("files").map_or(Vec::new(), |files| files.split('\n').collect());
    let fact = |fact: &str| item.fact(fact).into_iter().collect();
    match key {
        Key::Tag => item.tags.iter().map(String::as_str).collect(),
        Key::Above => item.above.iter().map(String::as_str).chain(owner).collect(),
        Key::Is => item.flags.iter().map(String::as_str).collect(),
        Key::In => item.sources.iter().map(String::as_str).collect(),
        Key::Kind => vec![&item.kind],
        Key::Has => files(),
        Key::Fact(name) if name == "files" => files(),
        Key::Fact(name) => fact(name),
        Key::View => fact("view"),
        Key::Time(time) => fact(time.word()),
    }
}

impl Time {
    const ALL: [Self; 4] = [Self::Changed, Self::Created, Self::Opened, Self::Recent];

    fn word(self) -> &'static str {
        match self {
            Self::Changed => "changed",
            Self::Created => "created",
            Self::Opened => "opened",
            Self::Recent => "recent",
        }
    }
}

impl Key {
    /// From its sign or its word without the colon.
    fn read(text: &str) -> Self {
        match text {
            "#" => Self::Tag,
            "@" => Self::Above,
            "is" => Self::Is,
            "kind" => Self::Kind,
            "in" => Self::In,
            "has" => Self::Has,
            "view" => Self::View,
            word => {
                let time = Time::ALL.into_iter().find(|time| time.word() == word);
                time.map_or_else(|| Self::Fact(word.to_string()), Self::Time)
            }
        }
    }

    /// It takes choices, such as `lang:rust|go`. A tag can have that sign in it.
    pub(crate) fn has_choices(&self) -> bool {
        !matches!(self, Self::Tag | Self::Above)
    }

    /// `<` and `>` compare it.
    fn compares(&self) -> bool {
        matches!(self, Self::View | Self::Time(_) | Self::Fact(_))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Tag => "#",
            Self::Above => "@",
            Self::Is => "is:",
            Self::Kind => "kind:",
            Self::In => "in:",
            Self::Has => "has:",
            Self::View => "view:",
            Self::Time(time) => return write!(out, "{}:", time.word()),
            Self::Fact(name) => return write!(out, "{name}:"),
        })
    }
}

/// `90d` as "90 days".
fn age(text: &str) -> String {
    let digits = text.trim_end_matches(|ch: char| ch.is_ascii_alphabetic());
    let unit = match &text[digits.len()..] {
        "m" | "min" => "minute",
        "h" => "hour",
        "d" => "day",
        "w" => "week",
        "mo" => "month",
        "y" => "year",
        _ => return text.to_string(),
    };
    format!("{digits} {unit}{}", if digits == "1" { "" } else { "s" })
}

/// `90d`, `2w`, `12h`, `6mo` or `1y`.
pub fn seconds(text: &str) -> Option<i64> {
    let digits = text.trim_end_matches(|ch: char| ch.is_ascii_alphabetic());
    let unit = match &text[digits.len()..] {
        "m" | "min" => 60,
        "h" => 3_600,
        "d" => 86_400,
        "w" => 7 * 86_400,
        "mo" => 30 * 86_400,
        "y" => 365 * 86_400,
        _ => return None,
    };
    digits.parse::<i64>().ok()?.checked_mul(unit)
}

/// Where the terms stand in a text, and whether a space ends each of them.
/// Quotes keep words together.
pub(crate) fn places(text: &str) -> Vec<(Range<usize>, bool)> {
    let mut places = Vec::new();
    let mut start = None;
    let mut quoted = false;
    for (at, ch) in text.char_indices() {
        quoted ^= ch == '"';
        if ch.is_whitespace() && !quoted {
            places.extend(start.take().map(|start| (start..at, true)));
        } else {
            start.get_or_insert(at);
        }
    }
    places.extend(start.map(|start| (start..text.len(), false)));
    places
}

/// What a term asks about, and what follows it. `None` for text.
pub(crate) fn split_key(term: &str) -> Option<(Key, &str)> {
    if term.starts_with(['#', '@']) {
        let (sign, rest) = term.split_at(1);
        return Some((Key::read(sign), rest));
    }
    let (word, rest) = term.split_once(':')?;
    let is_key = !word.is_empty() && word.chars().all(|ch| ch.is_ascii_lowercase());
    is_key.then(|| (Key::read(word), rest))
}

/// `None` while a term is only begun, such as `#` or `lang:`. It must not empty
/// the list while the user types.
pub(crate) fn term(text: &str) -> Option<Term> {
    let body = text.strip_prefix(['!', '-']);
    let not = body.is_some();
    let body = body.unwrap_or(text);
    let Some((key, value)) = split_key(body) else {
        let text = body.replace('"', "");
        let exact = body.starts_with('"');
        return (!text.is_empty()).then_some(Term { not, test: Test::Text { text, exact } });
    };
    let (op, value) = match value.split_at_checked(1).filter(|_| key.compares()) {
        Some(("<", value)) => (Op::Less, value),
        Some((">", value)) => (Op::More, value),
        _ => (Op::Is, value),
    };
    let value = value.replace('"', "");
    let mut values = match key.has_choices() {
        true => value.split('|').map(str::to_string).collect(),
        false => vec![value],
    };
    values.retain(|value| !value.is_empty());
    (!values.is_empty()).then_some(Term { not, test: Test::Says { key, op, values } })
}

/// The finished terms of a search, each with its place and in plain words: "Not
/// archived", "Changed in the last 7 days".
pub fn told(text: &str) -> Vec<(Range<usize>, String)> {
    let all = places(text).into_iter();
    all.filter_map(|(at, _)| Some((at.clone(), term(&text[at])?.told()))).collect()
}

/// Quote what would fall apart at a space.
pub(crate) fn quoted(text: &str) -> String {
    if text.contains(char::is_whitespace) {
        format!("\"{text}\"")
    } else {
        text.to_string()
    }
}

impl fmt::Display for Term {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(if self.not { "!" } else { "" })?;
        match &self.test {
            Test::Text { text, exact: true } => write!(out, "\"{text}\""),
            Test::Text { text, .. } => out.write_str(text),
            Test::Says { key, op, values } => {
                let op = match op {
                    Op::Is => "",
                    Op::Less => "<",
                    Op::More => ">",
                };
                write!(out, "{key}{op}{}", quoted(&values.join("|")))
            }
        }
    }
}

impl fmt::Display for Query {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let terms = self.terms.iter().map(Term::to_string).collect::<Vec<_>>();
        out.write_str(&terms.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ItemId;

    fn repo() -> Item {
        let mut item = Item::new(ItemId::path("/code/acorn/tidepool"), "repo", "tidepool");
        item.prefix = Some("acorn/".to_string());
        item.path = Some("/code/acorn/tidepool".to_string());
        item.tags = vec!["lang/rust".to_string(), "maps".to_string()];
        item.flags.insert("dirty".to_string());
        item.facts.insert("lang".to_string(), "Rust".to_string());
        item.facts.insert("stars".to_string(), "120".to_string());
        item.facts.insert("files".to_string(), "Cargo.toml\nREADME.md".to_string());
        item.changed = Some(1_000_000 - 3 * 86_400);
        item.sources = vec!["code".to_string()];
        item
    }

    fn holds(query: &str) -> bool {
        Query::parse(query).matches(&repo(), 1_000_000)
    }

    // spec: docs/specs/search.md#1,2
    #[test]
    fn terms_find_what_they_say() {
        for yes in [
            "tide",
            "TIDE maps",
            "\"tidep\"",
            "@acorn",
            "@code",
            "#maps",
            "#lang",
            "#lang/rust",
            "is:dirty",
            "is:repo",
            "kind:repo|folder",
            "in:code",
            "has:cargo.toml",
            "files:cargo.toml",
            "lang:go|rust",
            "stars:>100",
            "stars:<121",
            "changed:<7d",
            "changed:>2d",
            "!is:fork -#web",
            "",
            "#",
            "lang:",
            "@ !",
        ] {
            assert!(holds(yes), "{yes}");
        }
        for no in [
            "ferry",
            "@tidepool",
            "#map",
            "#lan",
            "is:fork",
            "kind:folder",
            "in:github",
            "has:package.json",
            "lang:go",
            "stars:>200",
            "changed:>7d",
            "opened:<7d",
            "!#maps",
            "tide !maps",
            "size:>3",
        ] {
            assert!(!holds(no), "{no}");
        }
    }

    // spec: docs/specs/search.md#2
    #[test]
    fn a_time_has_a_unit() {
        let days = |text: &str| seconds(text).map(|seconds| seconds as f32 / 86_400.);
        let texts = ["12h", "720m", "90d", "2w", "6mo", "1y", "7", "d"];
        let all = [0.5, 0.5, 90., 14., 180., 365.].map(Some);
        assert!(texts.map(days).into_iter().eq(all.into_iter().chain([None, None])));
    }

    // spec: docs/specs/search.md#3
    #[test]
    fn a_query_reads_back_as_it_was_written() {
        for text in [
            "tide \"two words\" !not",
            "@acorn #lang/rust is:dirty kind:repo|folder",
            "in:github has:Cargo.toml lang:rust|go stars:>100 !changed:<7d",
            "@\"Create ptd 2\"",
        ] {
            assert_eq!(Query::parse(text).to_string(), text);
        }
        let query = Query::parse("tide #maps !x \"y z\"");
        assert_eq!(query.words().collect::<Vec<_>>(), ["tide", "y z"]);
    }

    /// A plugin can send any number.
    #[test]
    fn a_time_at_the_end_of_all_numbers_is_old() {
        let mut item = Item::new(ItemId::new("x:reef"), "repo", "tidepool");
        item.changed = Some(i64::MIN);
        assert!(Query::parse("changed:>7d").matches(&item, 1_000_000));
        assert!(!Query::parse("changed:<7d").matches(&item, 1_000_000));
    }
}
