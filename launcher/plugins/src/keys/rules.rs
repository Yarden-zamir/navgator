//! Which keys show. A rule is a search with an effect, as in the list: `show` or
//! `hide`, and what it is for. The last one that fits wins.

use navgator_core::{
    item::Item,
    query::{Key, Query, Test},
};

/// What ships. All that writes a sign by itself is hidden, and all else shows.
pub const FIRST: &[&str] = &[
    "show",
    "hide is:letter is:alone",
    "hide is:digit|punctuation is:plain",
    // A capital letter is typing too, for those who see it like that.
    "off hide is:letter is:plain",
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules(Vec<(bool, Query)>);

impl Rules {
    pub fn read(texts: &[String]) -> Result<Self, String> {
        let mut rules = Vec::new();
        for text in texts {
            let (first, rest) = word(text);
            let (is_off, (effect, when)) = match first {
                "off" => (true, word(rest)),
                _ => (false, (first, rest)),
            };
            let shows = match effect {
                "show" => true,
                "hide" => false,
                _ => return Err(format!("{text:?} does not start with show or hide")),
            };
            let query = Query::parse(when);
            // A part that is only begun, such as `is:`, would make it fit more.
            if signs(&query.to_string()) != signs(when) {
                return Err(format!("{text:?} has a part that is no search"));
            }
            if !is_off {
                rules.push((shows, query));
            }
        }
        Ok(Self(rules))
    }

    pub fn shows(&self, item: &Item) -> bool {
        // Nothing here has a time.
        let last = self.0.iter().rev().find(|(_, query)| query.matches(item, 0));
        last.is_some_and(|(shows, _)| *shows)
    }

    /// Whether some rule asks for this, so that nobody looks it up for nothing.
    pub fn ask(&self, wanted: &Key) -> bool {
        let mut terms = self.0.iter().flat_map(|(_, query)| &query.terms);
        terms.any(|term| matches!(&term.test, Test::Says { key, .. } if key == wanted))
    }

    pub fn ask_for_the_board(&self) -> bool {
        let mut terms = self.0.iter().flat_map(|(_, query)| &query.terms);
        let has = |test: &Test| test.asks(&Key::Is, "built-in") || test.asks(&Key::Is, "external");
        self.ask(&Key::Fact("keyboard".to_string())) || terms.any(|term| has(&term.test))
    }
}

fn word(text: &str) -> (&str, &str) {
    let text = text.trim();
    let (first, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (first, rest.trim())
}

/// How many signs count in a search.
fn signs(text: &str) -> usize {
    text.chars().filter(|sign| !sign.is_whitespace() && *sign != '"').count()
}
