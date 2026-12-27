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
use std::fmt;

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
        Self {
            terms: words(text).iter().filter_map(|word| term(word)).collect(),
        }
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
                [Some(&item.name), item.prefix.as_ref(), item.about.as_ref()]
                    .into_iter()
                    .flatten()
                    .chain(&item.tags)
                    .any(|field| field.to_lowercase().contains(&text))
            }
            Self::Below(name) => {
                let above = around.above.iter().chain(&item.above);
                above.into_iter().any(|above| same(above, name))
                    || item
                        .prefix
                        .as_deref()
                        .is_some_and(|prefix| same(prefix.trim_end_matches('/'), name))
                    || item.path.as_deref().is_some_and(|path| {
                        let mut parts = path.split('/');
                        parts.next_back();
                        parts.any(|part| same(part, name))
                    })
            }
            Self::Tag(tag) => item.tags.iter().any(|have| {
                // `#lang` finds `lang/rust` too.
                same(have, tag)
                    || have.len() > tag.len()
                        && have.is_char_boundary(tag.len())
                        && same(&have[..tag.len()], tag)
                        && have[tag.len()..].starts_with('/')
            }),
            Self::Is(flag) => {
                same(&item.kind, flag) || item.flags.iter().any(|have| same(have, flag))
            }
            Self::Kind(kinds) => kinds.iter().any(|kind| same(kind, &item.kind)),
            Self::In(sources) => sources.iter().any(|source| {
                let have = around.sources.iter().chain(&item.sources);
                have.into_iter().any(|have| same(have, source))
            }),
            Self::Has(file) => item
                .facts
                .get("files")
                .is_some_and(|files| files.split('\n').any(|have| same(have, file))),
            Self::Fact { key, op, values } => fact(item, key, *op, values, around.now),
        }
    }
}

fn fact(item: &Item, key: &str, op: Op, values: &[String], now: i64) -> bool {
    let time = match key {
        "changed" => Some(item.changed),
        "created" => Some(item.created),
        "opened" => Some(item.opened),
        "recent" => Some(item.recent()),
        _ => None,
    };
    if let Some(time) = time {
        let (Some(time), Some(age)) = (time, values.first().and_then(|value| seconds(value)))
        else {
            return false;
        };
        // `changed:<7d`: the change is less than seven days old.
        return match op {
            Op::Less | Op::Is => now - time < age,
            Op::More => now - time > age,
        };
    }
    let Some(have) = item.facts.get(key) else {
        return false;
    };
    match op {
        Op::Is => values.iter().any(|value| have.eq_ignore_ascii_case(value)),
        Op::Less | Op::More => {
            let number = |text: &str| text.parse::<f64>().ok();
            match (number(have), values.first().and_then(|value| number(value))) {
                (Some(have), Some(value)) if op == Op::Less => have < value,
                (Some(have), Some(value)) => have > value,
                _ => false,
            }
        }
    }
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

/// Split at spaces, but keep what stands in quotes together.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for ch in text.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                word.push(ch);
            }
            ch if ch.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            ch => word.push(ch),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// `None` while a term is only begun, such as `#` or `lang:`. It must not empty
/// the list while the user types.
fn term(word: &str) -> Option<Term> {
    let (not, body) = match word.strip_prefix(['!', '-']) {
        Some(body) if !body.is_empty() => (true, body),
        Some(_) => return None,
        None => (false, word),
    };
    let plain = |text: &str| text.replace('"', "");
    let list = |text: &str| {
        let values = plain(text)
            .split('|')
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>();
        (!values.is_empty()).then_some(values)
    };
    let some = |text: &str| Some(plain(text)).filter(|text| !text.is_empty());
    let test = if let Some(name) = body.strip_prefix('@') {
        Test::Below(some(name)?)
    } else if let Some(tag) = body.strip_prefix('#') {
        Test::Tag(some(tag)?)
    } else if let Some((key, value)) = body
        .split_once(':')
        .filter(|(key, _)| !key.is_empty() && key.chars().all(|ch| ch.is_ascii_lowercase()))
    {
        match key {
            "is" => Test::Is(some(value)?),
            "kind" => Test::Kind(list(value)?),
            "in" => Test::In(list(value)?),
            "has" => Test::Has(some(value)?),
            _ => {
                let (op, value) = match value.as_bytes().first() {
                    Some(b'<') => (Op::Less, &value[1..]),
                    Some(b'>') => (Op::More, &value[1..]),
                    _ => (Op::Is, value),
                };
                Test::Fact {
                    key: key.to_string(),
                    op,
                    values: list(value)?,
                }
            }
        }
    } else {
        Test::Text {
            text: some(body)?,
            exact: body.starts_with('"'),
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
        for (index, term) in self.terms.iter().enumerate() {
            if index > 0 {
                out.write_str(" ")?;
            }
            write!(out, "{term}")?;
        }
        Ok(())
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
        item.facts
            .insert("files".to_string(), "Cargo.toml\nREADME.md".to_string());
        item.changed = Some(1_000_000 - 3 * 86_400);
        item
    }

    fn holds(query: &str) -> bool {
        let sources = ["code".to_string()];
        let around = Around {
            now: 1_000_000,
            sources: &sources,
            above: &[],
        };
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
