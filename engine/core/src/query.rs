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
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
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
    /// `changed:`, `created:`, `opened:` or `recent:`, compared with now.
    Time(String),
    /// Any other word.
    Fact(String),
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
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema)]
#[serde(transparent)]
pub struct Filter {
    /// Shared with each item that a rule hides.
    text: Arc<str>,
    #[serde(skip)]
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

impl fmt::Display for Filter {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.text)
    }
}

impl<'de> Deserialize<'de> for Filter {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from).map(Self::from)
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
                        format!("{} over {} ago", time, age(&value))
                    }
                    (Key::Time(time), _) => {
                        let age = age(&value);
                        let age = age.strip_prefix("1 ").unwrap_or(&age);
                        format!("{} in the last {age}", time)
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
                let times = item.time(time).zip(seconds(&values[0]));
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
        Key::Fact(name) | Key::Time(name) => fact(name),
        Key::View => fact("view"),
    }
}

/// How they are written. Any other word is a time or a fact.
static SIGNS: [(Key, &str); 7] = [
    (Key::Tag, "#"),
    (Key::Above, "@"),
    (Key::Is, "is:"),
    (Key::Kind, "kind:"),
    (Key::In, "in:"),
    (Key::Has, "has:"),
    (Key::View, "view:"),
];

impl Key {
    /// From its sign or its word.
    fn read(text: &str) -> Self {
        let known = SIGNS.iter().find(|(_, sign)| *sign == text);
        known.map(|(key, _)| key.clone()).unwrap_or_else(|| match text.trim_end_matches(':') {
            time @ ("changed" | "created" | "opened" | "recent") => Self::Time(time.to_string()),
            fact => Self::Fact(fact.to_string()),
        })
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
        match (self, SIGNS.iter().find(|(key, _)| key == self)) {
            (Self::Time(name) | Self::Fact(name), _) => write!(out, "{name}:"),
            (_, sign) => out.write_str(sign.map_or("", |(_, sign)| sign)),
        }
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
    let end = term.find(':')?;
    let (word, rest) = term.split_at(end + 1);
    let is_key = end > 0 && word[..end].chars().all(|ch| ch.is_ascii_lowercase());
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
    use crate::{dice::cases, tests::items};

    // spec: docs/specs/search.md#1,2,3
    #[test]
    fn a_query_finds_what_it_says_and_reads_back() {
        const NOW: i64 = 100 * 86_400;
        // It changed 3 days ago, and is 40 days old.
        let text = r#"repo tidepool prefix=acorn/ path=/code/acorn/tidepool tags=["lang/rust","maps"]
               flags=["dirty"] sources=["code"] changed=8380800 created=5184000
               facts={"lang":"Rust","stars":"120","files":"Cargo.toml\nREADME.md"}"#;
        let mut item =
            items(&text.replace('\n', " ").replace("toml README", "toml\nREADME")).remove(0);
        let split = |text: &'static str| text.split_whitespace().collect::<Vec<_>>();
        let yes = split(
            r#"tide TIDE "tidep" maps @acorn @code #maps #lang #LANG/rust is:dirty is:repo in:code
            kind:repo|folder has:cargo.toml files:readme.md lang:go|rust stars:>100 stars:<121
            changed:<7d changed:>2d changed:<73h changed:>4319m created:>1mo created:<6w created:<1y created:<2mo
            recent:<4d"#,
        );
        let no = split(
            r#"ferry "my" @tidepool #map #lan #lang/rusty is:fork kind:folder in:github
            has:package.json lang:go stars:>120 stars:<120 changed:>7d changed:<3 opened:<7d
            created:>6w created:<1mo size:>3"#,
        );
        cases(1_000, |dice| {
            let (mut holds, mut filters, mut words) = (true, true, Vec::new());
            let terms = dice.some(5, |dice| {
                let (fits, not) = (dice.coin(), dice.coin());
                let term = *dice.pick(if fits { &yes } else { &no });
                let is_word = !not && !term.contains(['#', '@', ':']);
                words.extend(is_word.then(|| term.trim_matches('"')));
                holds &= fits != not;
                filters &= fits != not || is_word;
                format!("{}{term}", if not { "!" } else { "" })
            });
            let query = Query::parse(&terms.join(" "));
            let says = (query.matches(&item, NOW), query.filters(&item, NOW));
            assert_eq!(says, (holds, filters), "{query}");
            assert_eq!(query.to_string(), terms.join(" "));
            assert!(query.words().eq(words));
        });
        for text in ["tide \"two words\" !not", "@\"Create ptd 2\" lang:\"Visual Basic|go\""] {
            assert_eq!(Query::parse(text).to_string(), text);
        }
        assert!(Query::parse("# lang: @ ! -").is_empty(), "they are only begun");
        assert!(Query::parse("C:x :x").words().eq(["C:x", ":x"]), "these are no keys");
        assert_eq!(Query::parse("-#web"), Query::parse("!#web"));
        // A plugin can send any number.
        item.changed = Some(i64::MIN);
        assert!(Query::parse("changed:>7d").matches(&item, NOW));
    }
}
