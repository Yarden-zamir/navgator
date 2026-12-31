//! A README that works outside of GitHub: its links and pictures get full
//! addresses.

use super::said::Said;
use crate::html;
use base64::{prelude::BASE64_STANDARD, Engine};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use serde_json::Value;
use std::{cmp::Reverse, collections::BTreeSet, ops::Range};

pub struct Readme {
    pub text: String,
    /// Its page on GitHub, which completes a link that is still relative.
    pub page: String,
    /// The page of the top folder of the repo, with `/` at the end.
    root: String,
    /// Its folder in the repo: empty or with `/` at the end.
    folder: String,
}

impl Readme {
    /// The answer of `repos/{owner}/{name}/readme`.
    pub fn read(answer: &Value) -> Option<Self> {
        let path = answer["path"].text()?;
        let page = answer["html_url"].text()?;
        let text = match answer["text"].as_str() {
            Some(from_graphql) => from_graphql.to_string(),
            None => {
                let lines = answer["content"].as_str()?.replace(['\n', '\r'], "");
                String::from_utf8_lossy(&BASE64_STANDARD.decode(lines).ok()?).into_owned()
            }
        };
        let folder = path.rfind('/').map_or("", |end| &path[..=end]);
        Some(Self {
            text,
            root: page.strip_suffix(&encode(path)).unwrap_or(page).to_string(),
            page: page.to_string(),
            folder: folder.to_string(),
        })
    }

    /// `picture` gets the path of a picture in the repo and can name a file on
    /// this disk for it.
    pub fn complete(&self, picture: impl Fn(&str) -> Option<String>) -> String {
        let mut text = self.text.clone();
        let mut spots = spots(&self.text);
        // From the end, so the places before stay right.
        spots.sort_by_key(|spot| Reverse(spot.range.start));
        for spot in spots {
            let link = &self.text[spot.range.clone()];
            let full = match (self.path(link), spot.picture) {
                (Some((path, rest)), false) => format!("{}{}{rest}", self.root, encode(&path)),
                (Some((path, rest)), true) => picture(&path)
                    .unwrap_or_else(|| format!("{}{}{rest}", raw(&self.root), encode(&path))),
                // GitHub shows the picture and not its page.
                (None, true) if link.starts_with("https://github.com/") => raw(link),
                (None, _) => continue,
            };
            text.replace_range(spot.range, &full);
        }
        text
    }

    /// The pictures that are files of the repo.
    pub fn pictures(&self) -> BTreeSet<String> {
        let pictures = spots(&self.text).into_iter().filter(|spot| spot.picture);
        pictures.filter_map(|spot| Some(self.path(&self.text[spot.range])?.0)).collect()
    }

    /// The path in the repo behind a relative link, and its `?` and `#` part.
    fn path<'a>(&self, link: &'a str) -> Option<(String, &'a str)> {
        let other = link.is_empty()
            || link.starts_with(['#', '?'])
            || link.starts_with("//")
            || link.split(['/', '?', '#']).next()?.contains(':');
        if other {
            return None;
        }
        let (link, rest) = link.split_at(link.find(['?', '#']).unwrap_or(link.len()));
        let start = if link.starts_with('/') { "" } else { &self.folder };
        let mut parts = Vec::new();
        for part in start.split('/').chain(link.split('/')) {
            match part {
                "" | "." => {}
                ".." => drop(parts.pop()),
                part => parts.push(part),
            }
        }
        Some((unescape(&parts.join("/")), rest))
    }
}

fn raw(page: &str) -> String {
    page.replacen("/blob/", "/raw/", 1)
}

/// Where the address of a link or a picture stands.
struct Spot {
    range: Range<usize>,
    picture: bool,
}

/// All of them. Code is left alone.
fn spots(text: &str) -> Vec<Spot> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES | Options::ENABLE_STRIKETHROUGH;
    let parser = Parser::new_ext(text, options);
    let mut spots = Vec::new();
    for (_, link) in parser.reference_definitions().iter() {
        if let Some(start) = text[link.span.clone()].find("]:") {
            let range = address(text, link.span.start + start + 2, link.span.end);
            // Links and pictures share these; the ending tells them apart.
            let picture = is_picture(&text[range.clone()]);
            spots.push(Spot { range, picture });
        }
    }
    // How many are around it.
    let mut quotes = 0;
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(
                Tag::Link { link_type: LinkType::Inline, .. }
                | Tag::Image { link_type: LinkType::Inline, .. },
            ) => {
                let picture = text[range.clone()].starts_with('!');
                if let Some(start) = text[range.clone()].rfind("](") {
                    let end = range.end.saturating_sub(1);
                    let range = address(text, range.start + start + 2, end);
                    spots.push(Spot { range, picture });
                }
            }
            Event::Start(Tag::HtmlBlock) | Event::InlineHtml(_) => {
                let html = without_quotes(&text[range.clone()], quotes);
                let found = html::tags(&html, "").flatten().filter_map(in_tag(&html));
                spots.extend(found.map(|Spot { range: at, picture }| Spot {
                    range: range.start + at.start..range.start + at.end,
                    picture,
                }));
            }
            Event::Start(Tag::BlockQuote(_)) => quotes += 1,
            Event::End(TagEnd::BlockQuote(_)) => quotes -= 1,
            _ => {}
        }
    }
    spots
}

/// The address that starts at `from`, before its title.
fn address(text: &str, from: usize, to: usize) -> Range<usize> {
    let part = &text[from..to];
    let start = from + part.len() - part.trim_start().len();
    let part = &text[start..to];
    if let Some(inside) = part.strip_prefix('<') {
        let end = inside.find('>').unwrap_or(inside.len());
        return start + 1..start + 1 + end;
    }
    let end = part.find(char::is_whitespace).unwrap_or(part.len());
    start..start + end
}

/// In a quote, a line starts with a `>` that ends no tag. Spaces take their
/// place, so everything else stays where it is.
fn without_quotes(html: &str, quotes: usize) -> String {
    let mut lines = html.split_inclusive('\n');
    let mut plain = lines.next().unwrap_or_default().to_string();
    for line in lines {
        let rest = line.trim_start_matches([' ', '\t', '>']);
        let start = &line[..line.len() - rest.len()];
        plain += &start.replacen('>', " ", quotes);
        plain += rest;
    }
    plain
}

/// The address in an attribute, when it has one that stands in quotes.
fn in_tag(html: &str) -> impl Fn((String, Range<usize>)) -> Option<Spot> + '_ {
    |(name, value)| {
        let picture = match name.as_str() {
            "src" | "srcset" => true,
            "href" => false,
            _ => return None,
        };
        if !html[value.end..].starts_with(['"', '\'']) {
            return None;
        }
        // `srcset` can hold a size after the address.
        let end = html[value.clone()].find([' ', ',']).map_or(value.end, |end| value.start + end);
        Some(Spot { range: value.start..end, picture })
    }
}

fn is_picture(link: &str) -> bool {
    let path = link.split(['?', '#']).next().unwrap_or_default();
    let end = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    ["png", "jpg", "jpeg", "gif", "svg", "webp", "avif"].contains(&end.as_str())
}

/// Escape what an address may not hold, but keep `/`.
pub fn encode(path: &str) -> String {
    const ESCAPED: &AsciiSet =
        &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~').remove(b'/');
    utf8_percent_encode(path, ESCAPED).to_string()
}

pub fn unescape(text: &str) -> String {
    percent_decode_str(text).decode_utf8().map_or(text.to_string(), Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn readme(path: &str, text: &str) -> Readme {
        let page = format!("https://github.com/acorn/tidepool/blob/main/{path}");
        let answer = json!({"path": path, "html_url": page, "content": ""});
        let mut readme = Readme::read(&answer).expect("a file");
        readme.text = text.to_string();
        readme
    }

    #[test]
    fn the_text_comes_out_of_the_answer() {
        let answer = json!({
            "path": "README.md",
            "html_url": "https://github.com/acorn/tidepool/blob/main/README.md",
            "content": "IyBUaWRl\ncyDwn4yK\n",
        });
        assert_eq!(Readme::read(&answer).expect("a file").text, "# Tides 🌊");
        assert!(Readme::read(&json!({"path": "README.md"})).is_none());
    }

    #[test]
    fn relative_links_and_pictures_get_full_addresses() {
        const BLOB: &str = "https://github.com/acorn/tidepool/blob/main";
        const RAW: &str = "https://github.com/acorn/tidepool/raw/main";
        let cases = [
            ("[a](guide.md#top)", format!("[a]({BLOB}/docs/guide.md#top)")),
            ("[a](../LICENSE \"MIT\")", format!("[a]({BLOB}/LICENSE \"MIT\")")),
            ("[a](/src/x.rs)", format!("[a]({BLOB}/src/x.rs)")),
            ("![a](./x.png?raw=1)", format!("![a]({RAW}/docs/x.png?raw=1)")),
            ("![a](<my tide.png>)", format!("![a](<{RAW}/docs/my%20tide.png>)")),
            ("![a](my%20tide.png)", format!("![a]({RAW}/docs/my%20tide.png)")),
            (
                "[![b](b.svg)](ci.md)",
                format!("[![b]({RAW}/docs/b.svg)]({BLOB}/docs/ci.md)"),
            ),
            (
                "![a][one] [b][two]\n\n[one]: x.png\n[two]: y.md",
                format!("![a][one] [b][two]\n\n[one]: {RAW}/docs/x.png\n[two]: {BLOB}/docs/y.md"),
            ),
            (
                "<p align=\"center\"><img width=\"9\" src=\"x.png\"><a href='y.md'>y</a></p>",
                format!("<p align=\"center\"><img width=\"9\" src=\"{RAW}/docs/x.png\"><a href='{BLOB}/docs/y.md'>y</a></p>"),
            ),
            (
                "<p>\n<img\n  src=\"x.png\"\n>\n</p>",
                format!("<p>\n<img\n  src=\"{RAW}/docs/x.png\"\n>\n</p>"),
            ),
            (
                "> <p>\n> <img\n>   src=\"x.png\"\n> >\n> </p>",
                format!("> <p>\n> <img\n>   src=\"{RAW}/docs/x.png\"\n> >\n> </p>"),
            ),
            (
                "> > a <img\n> > src=\"x.png\">",
                format!("> > a <img\n> > src=\"{RAW}/docs/x.png\">"),
            ),
            (
                "<source srcset=\"x.png 2x\">",
                format!("<source srcset=\"{RAW}/docs/x.png 2x\">"),
            ),
            (
                "![a](https://github.com/acorn/reef/blob/main/x.png)",
                "![a](https://github.com/acorn/reef/raw/main/x.png)".to_string(),
            ),
        ];
        for (text, full) in cases {
            let done = readme("docs/README.md", text).complete(|_| None);
            assert_eq!(done, full);
        }
    }

    #[test]
    fn everything_else_stays() {
        let same = [
            "[a](https://example.com/x) [b](#top) [c](mailto:ada@example.com) [d]()",
            "`[a](b.md)`\n\n```md\n![a](b.png)\n<img src=\"b.png\">\n```\n",
            "a <data-src=\"x\"> b [half](",
            "<img src=x.png> <img src=\"x.png",
        ];
        for text in same {
            assert_eq!(readme("README.md", text).complete(|_| None), text);
        }
    }

    // spec: docs/specs/strangers.md#4
    #[test]
    fn a_picture_can_come_from_this_disk() {
        let readme = readme("README.md", "![a](a/x.png) ![b](https://example.com/b.png)");
        assert_eq!(readme.pictures(), BTreeSet::from(["a/x.png".to_string()]));
        let done = readme.complete(|path| Some(format!("file:///cache/{path}")));
        assert_eq!(done, "![a](file:///cache/a/x.png) ![b](https://example.com/b.png)");
    }
}
