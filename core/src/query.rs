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
//! All terms must hold. `!` or `-` before a term turns it around.

use crate::item::Item;
use std::{fmt, ops::Range};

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
    Text {
        text: String,
        exact: bool,
    },
    Below(String),
    Tag(String),
    Is(String),
    Kind(Vec<String>),
    In(Vec<String>),
    Has(String),
    Fact {
        key: String,
        op: Op,
        values: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Is,
    Less,
    More,
}

/// What a term needs besides the item itself.
#[derive(Clone, Copy, Default)]
pub struct Around<'a> {
    pub now: i64,
    /// The sources that brought the item.
    pub sources: &'a [String],
    /// The names of everything above the item.
    pub above: &'a [String],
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
    pub fn filters(&self, item: &Item, around: Around) -> bool {
        self.terms
            .iter()
            .filter(|term| term.not || !matches!(term.test, Test::Text { .. }))
            .all(|term| term.holds(item, around))
    }

    /// The whole query, for rules. Words are looked up as they are.
    pub fn matches(&self, item: &Item, around: Around) -> bool {
        self.terms.iter().all(|term| term.holds(item, around))
    }
}

impl Term {
    fn holds(&self, item: &Item, around: Around) -> bool {
        self.test.holds(item, around) != self.not
    }
}

impl Test {
    fn holds(&self, item: &Item, around: Around) -> bool {
        let same = |left: &str, right: &str| left.eq_ignore_ascii_case(right);
        match self {
            Self::Text { text, .. } => {
                let text = text.to_lowercase();
                let says = [&item.name].into_iter().chain(&item.prefix).chain(&item.about);
                says.chain(&item.tags).any(|says| says.to_lowercase().contains(&text))
            }
            Self::Below(name) => {
                let owner = item.prefix.iter().map(|prefix| prefix.trim_end_matches('/'));
                let folder = item.path.as_deref().and_then(|path| path.rsplit_once('/'));
                let folders = folder.into_iter().flat_map(|(folder, _)| folder.split('/'));
                let above = around.above.iter().chain(&item.above).map(String::as_str);
                above.chain(owner).chain(folders).any(|above| same(above, name))
            }
            Self::Tag(tag) => item.tags.iter().any(|have| {
                // `#lang` finds `lang/rust` too.
                let start = have.split_at_checked(tag.len());
                start.is_some_and(|(start, rest)| {
                    same(start, tag) && (rest.is_empty() || rest.starts_with('/'))
                })
            }),
            Self::Is(flag) => {
                same(&item.kind, flag) || item.flags.iter().any(|have| same(have, flag))
            }
            Self::Kind(kinds) => kinds.iter().any(|kind| same(kind, &item.kind)),
            Self::In(sources) => {
                let mut have = around.sources.iter().chain(&item.sources);
                have.any(|have| sources.iter().any(|source| same(have, source)))
            }
            Self::Has(file) => {
                let mut files = item.fact("files").into_iter().flat_map(|files| files.split('\n'));
                files.any(|have| same(have, file))
            }
            Self::Fact { key, op, values } => fact(item, key, *op, values, around.now),
        }
    }
}

fn fact(item: &Item, key: &str, op: Op, values: &[String], now: i64) -> bool {
    let time = match key {
        "changed" => item.changed,
        "created" => item.created,
        "opened" => item.opened,
        "recent" => item.recent(),
        _ => {
            let Some(have) = item.fact(key) else { return false };
            if op == Op::Is {
                return values.iter().any(|value| have.eq_ignore_ascii_case(value));
            }
            let number = |text: &str| text.parse::<f64>().ok();
            let value = values.first().and_then(|value| number(value));
            return number(have).zip(value).is_some_and(|(have, value)| match op {
                Op::More => have > value,
                _ => have < value,
            });
        }
    };
    // `changed:<7d`: the change is less than seven days old.
    let age = values.first().and_then(|value| seconds(value));
    time.zip(age).is_some_and(|(time, age)| match op {
        Op::More => now - time > age,
        _ => now - time < age,
    })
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

/// The `#`, `@` or `key:` of a term, and what follows it. `None` for text.
pub(crate) fn split_key(term: &str) -> Option<(&str, &str)> {
    if term.starts_with(['#', '@']) {
        return Some(term.split_at(1));
    }
    let (key, _) = term.split_once(':')?;
    let is_key = !key.is_empty() && key.chars().all(|ch| ch.is_ascii_lowercase());
    is_key.then(|| term.split_at(key.len() + 1))
}

/// `None` while a term is only begun, such as `#` or `lang:`. It must not empty
/// the list while the user types.
pub(crate) fn term(text: &str) -> Option<Term> {
    let body = text.strip_prefix(['!', '-']);
    let not = body.is_some();
    let body = body.unwrap_or(text);
    let some = |text: &str| Some(text.replace('"', "")).filter(|text| !text.is_empty());
    let list = |text: &str| {
        let text = text.replace('"', "");
        let values = text.split('|').filter(|value| !value.is_empty());
        Some(values.map(str::to_string).collect::<Vec<_>>()).filter(|values| !values.is_empty())
    };
    let test = match split_key(body) {
        None => Test::Text { text: some(body)?, exact: body.starts_with('"') },
        Some(("@", name)) => Test::Below(some(name)?),
        Some(("#", tag)) => Test::Tag(some(tag)?),
        Some(("is:", flag)) => Test::Is(some(flag)?),
        Some(("kind:", kinds)) => Test::Kind(list(kinds)?),
        Some(("in:", sources)) => Test::In(list(sources)?),
        Some(("has:", file)) => Test::Has(some(file)?),
        Some((key, value)) => {
            let (op, value) = match value.split_at_checked(1) {
                Some(("<", value)) => (Op::Less, value),
                Some((">", value)) => (Op::More, value),
                _ => (Op::Is, value),
            };
            let key = key.trim_end_matches(':').to_string();
            Test::Fact { key, op, values: list(value)? }
        }
    };
    Some(Term { not, test })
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
        if self.not {
            out.write_str("!")?;
        }
        match &self.test {
            Test::Text { text, exact: true } => write!(out, "\"{text}\""),
            Test::Text { text, .. } => out.write_str(text),
            Test::Below(name) => write!(out, "@{}", quoted(name)),
            Test::Tag(tag) => write!(out, "#{}", quoted(tag)),
            Test::Is(flag) => write!(out, "is:{}", quoted(flag)),
            Test::Kind(kinds) => write!(out, "kind:{}", quoted(&kinds.join("|"))),
            Test::In(sources) => write!(out, "in:{}", quoted(&sources.join("|"))),
            Test::Has(file) => write!(out, "has:{}", quoted(file)),
            Test::Fact { key, op, values } => {
                let op = match op {
                    Op::Is => "",
                    Op::Less => "<",
                    Op::More => ">",
                };
                write!(out, "{key}:{op}{}", quoted(&values.join("|")))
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
        item
    }

    fn holds(query: &str) -> bool {
        let sources = ["code".to_string()];
        let around = Around { now: 1_000_000, sources: &sources, above: &[] };
        Query::parse(query).matches(&repo(), around)
    }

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
}
