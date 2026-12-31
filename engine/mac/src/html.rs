//! The little of HTML that a picture or a link needs.

use std::ops::Range;

/// The name of an attribute in lower case, and where its value stands. Without
/// a value it is empty.
pub type Attribute = (String, Range<usize>);

/// The attributes of each tag with this name. Without a name, it is any tag. A
/// text is read once, however many tags a stranger puts into it: the next tag
/// starts behind the last one.
pub fn tags<'a>(html: &'a str, name: &'a str) -> impl Iterator<Item = Vec<Attribute>> + 'a {
    let mut next = 0;
    html.match_indices('<').filter_map(move |(at, _)| {
        let from = at + 1 + name.len();
        if at < next || !html.get(at + 1..from)?.eq_ignore_ascii_case(name) {
            return None;
        }
        let (found, end) = attributes(html, from);
        next = end;
        Some(found)
    })
}

/// Those of the tag that goes on at `from`, and the place of its `>`.
fn attributes(html: &str, from: usize) -> (Vec<Attribute>, usize) {
    // The place of the next sign that `ends` takes, or the end.
    let until = |at: usize, ends: &dyn Fn(char) -> bool| {
        html[at..].find(ends).map_or(html.len(), |more| at + more)
    };
    let is_word = |ch: char| !ch.is_whitespace();
    let mut found = Vec::new();
    // Behind the last attribute.
    let mut next = from;
    // The text moves the loop on, so it ends whatever a turn makes of it.
    for (at, sign) in html[from..].char_indices().map(|(at, sign)| (from + at, sign)) {
        if at < next || sign.is_whitespace() || sign == '/' {
            continue;
        }
        if sign == '>' {
            return (found, at);
        }
        let end = until(at, &|ch| ch.is_whitespace() || matches!(ch, '=' | '>'));
        let equals = until(end, &is_word);
        let mut value = end..end;
        next = end;
        if html[equals..].starts_with('=') {
            let start = until(equals + 1, &is_word);
            value = match html[start..].chars().next() {
                Some(quote @ ('"' | '\'')) => start + 1..until(start + 1, &|ch| ch == quote),
                _ => start..until(start, &|ch| ch.is_whitespace() || ch == '>'),
            };
            // Go past the quote that ends it.
            next = value.end + usize::from(html[value.end..].starts_with(['"', '\'']));
        }
        found.push((html[at..end].to_ascii_lowercase(), value));
    }
    (found, html.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, thread, time::Duration};

    // spec: docs/specs/strangers.md#6
    #[test]
    fn odd_tags_come_to_an_end() {
        let read = |html: &str| {
            let all = tags(html, "").flatten();
            all.map(|(name, value)| format!("{name}:{}", &html[value])).collect::<Vec<_>>()
        };
        assert_eq!(read("<a = \"x\" b='>' / C=d>e=f"), ["a:x", "b:>", "c:d"]);
        assert_eq!(read("<=\"x\" é \"=y"), [":x", "é:", "\":y"]);
        assert_eq!(read("<a b=\"x"), ["a:", "b:x"]);
        assert_eq!(read("< a <"), ["a:", "<:"]);
    }

    // spec: docs/specs/strangers.md#6
    #[test]
    fn a_page_full_of_tags_holds_up_nobody() {
        let (send, done) = mpsc::channel();
        thread::spawn(move || send.send(tags(&"<link ".repeat(500_000), "link").count()));
        // Each tag to the end of the page would take hours.
        assert_eq!(done.recv_timeout(Duration::from_secs(20)), Ok(1));
    }
}
