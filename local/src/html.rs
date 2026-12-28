//! The little of HTML that a picture or a link needs.

use std::ops::Range;

/// The attributes of a tag that goes on at `from`, up to its `>`: each name in
/// lower case, and where its value stands. Without a value it is empty.
pub fn attributes(html: &str, from: usize) -> Vec<(String, Range<usize>)> {
    let mut found = Vec::new();
    let mut at = from;
    // The place of the next sign that `ends` takes, or the end.
    let until = |at: usize, ends: &dyn Fn(char) -> bool| {
        html[at..].find(ends).map_or(html.len(), |more| at + more)
    };
    let is_word = |ch: char| !ch.is_whitespace();
    loop {
        at = until(at, &|ch| is_word(ch) && ch != '/');
        if at == html.len() || html[at..].starts_with('>') {
            return found;
        }
        let end = until(at, &|ch| ch.is_whitespace() || matches!(ch, '=' | '>'));
        let name = html[at..end].to_ascii_lowercase();
        at = until(end, &is_word);
        let mut value = at..at;
        if html[at..].starts_with('=') {
            let start = until(at + 1, &is_word);
            value = match html[start..].chars().next() {
                Some(quote @ ('"' | '\'')) => start + 1..until(start + 1, &|ch| ch == quote),
                _ => start..until(start, &|ch| ch.is_whitespace() || ch == '>'),
            };
            // Go past the quote that ends it.
            at = value.end + usize::from(html[value.end..].starts_with(['"', '\'']));
        }
        found.push((name, value));
    }
}

/// Where each tag goes on after its name. Without a name, it is any tag.
pub fn tags<'a>(html: &'a str, name: &'a str) -> impl Iterator<Item = usize> + 'a {
    let starts = html.match_indices('<').map(|(at, _)| at + 1);
    starts.filter_map(move |at| {
        let rest = html[at..].get(..name.len())?;
        rest.eq_ignore_ascii_case(name).then_some(at + name.len())
    })
}
