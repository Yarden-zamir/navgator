//! A README that works outside of GitHub: its links and pictures get full
//! addresses.

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};
use serde_json::Value;
use std::{collections::BTreeSet, ops::Range};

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
        let path = answer["path"].as_str()?;
        let page = answer["html_url"].as_str()?.to_string();
        let text = match answer["text"].as_str() {
            // From GraphQL.
            Some(text) => text.as_bytes().to_vec(),
            None => decode(answer["content"].as_str()?)?,
        };
        let folder = path.rfind('/').map_or("", |end| &path[..=end]);
        Some(Self {
            root: page
                .strip_suffix(&encode(path))
                .unwrap_or(&page)
                .to_string(),
            page,
            text: String::from_utf8_lossy(&text).into_owned(),
            folder: folder.to_string(),
        })
    }

    /// `picture` gets the path of a picture in the repo and can name a file on
    /// this disk for it.
    pub fn complete(&self, picture: impl Fn(&str) -> Option<String>) -> String {
        let mut text = self.text.clone();
        let mut spots = spots(&self.text);
        spots.sort_by_key(|spot| std::cmp::Reverse(spot.range.start));
        // From the end, so the places before stay right.
        for spot in spots {
            let have = &self.text[spot.range.clone()];
            if let Some(full) = self.full(have, spot.picture, &picture) {
                text.replace_range(spot.range, &full);
            }
        }
        text
    }

    /// The pictures that are files of the repo.
    pub fn pictures(&self) -> BTreeSet<String> {
        spots(&self.text)
            .into_iter()
            .filter(|spot| spot.picture)
            .filter_map(|spot| self.path(&self.text[spot.range]))
            .map(|(path, _)| path)
            .collect()
    }

    fn full(
        &self,
        link: &str,
        is_picture: bool,
        picture: &impl Fn(&str) -> Option<String>,
    ) -> Option<String> {
        if let Some((path, rest)) = self.path(link) {
            if !is_picture {
                return Some(format!("{}{}{rest}", self.root, encode(&path)));
            }
            let raw = || format!("{}{}{rest}", raw(&self.root), encode(&path));
            return Some(picture(&path).unwrap_or_else(raw));
        }
        // GitHub shows the picture and not its page.
        let page = is_picture && link.starts_with("https://github.com/") && link.contains("/blob/");
        page.then(|| raw(link))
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
        let end = link.find(['?', '#']).unwrap_or(link.len());
        let (link, rest) = link.split_at(end);
        let start = if link.starts_with('/') {
            ""
        } else {
            &self.folder
        };
        let mut parts = Vec::new();
        for part in start.split('/').chain(link.split('/')) {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                part => parts.push(part),
            }
        }
        Some((unescape(&parts.join("/")), rest))
    }
}

fn raw(page: &str) -> String {
    page.replacen("/blob/", "/raw/", 1)
}

struct Spot {
    range: Range<usize>,
    picture: bool,
}

/// Where the addresses of links and pictures stand. Code is left alone.
fn spots(text: &str) -> Vec<Spot> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES | Options::ENABLE_STRIKETHROUGH;
    let parser = Parser::new_ext(text, options);
    let mut spots = Vec::new();
    for (_, link) in parser.reference_definitions().iter() {
        let range = link.span.clone();
        if let Some(start) = text[range.clone()].find("]:") {
            // Links and pictures share these; the ending tells them apart.
            let address = address(text, range.start + start + 2, range.end);
            let picture = is_picture(&text[address.clone()]);
            spots.push(Spot {
                range: address,
                picture,
            });
        }
    }
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(Tag::Link { link_type, .. } | Tag::Image { link_type, .. })
                if link_type == LinkType::Inline =>
            {
                let picture = text[range.clone()].starts_with('!');
                if let Some(start) = text[range.clone()].rfind("](") {
                    let end = range.end.saturating_sub(1);
                    spots.push(Spot {
                        range: address(text, range.start + start + 2, end),
                        picture,
                    });
                }
            }
            Event::Html(_) | Event::InlineHtml(_) => html(text, range, &mut spots),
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

fn html(text: &str, range: Range<usize>, spots: &mut Vec<Spot>) {
    let part = &text[range.clone()];
    let lower = part.to_ascii_lowercase();
    for (name, picture) in [("src", true), ("srcset", true), ("href", false)] {
        let mut from = 0;
        while let Some(found) = lower[from..].find(name) {
            let at = from + found;
            from = at + name.len();
            let apart = lower[..at].ends_with(char::is_whitespace);
            let Some(value) = lower[from..].trim_start().strip_prefix('=') else {
                continue;
            };
            let value = value.trim_start();
            let Some(quote) = value.chars().next().filter(|ch| matches!(ch, '"' | '\'')) else {
                continue;
            };
            let start = lower.len() - value.len() + 1;
            let Some(end) = lower[start..].find(quote) else {
                continue;
            };
            from = start + end;
            if apart {
                // `srcset` can hold a size after the address.
                let first = part[start..start + end].split([' ', ',']).next();
                let end = start + first.unwrap_or_default().len();
                spots.push(Spot {
                    range: range.start + start..range.start + end,
                    picture,
                });
            }
        }
    }
}

fn is_picture(link: &str) -> bool {
    let path = link.split(['?', '#']).next().unwrap_or_default();
    let end = path.rsplit('.').next().unwrap_or_default();
    ["png", "jpg", "jpeg", "gif", "svg", "webp", "avif"]
        .iter()
        .any(|kind| end.eq_ignore_ascii_case(kind))
}

/// Escape what an address may not hold, but keep `/`.
pub fn encode(path: &str) -> String {
    let mut out = String::new();
    for byte in path.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(byte as char);
            }
            byte => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

/// Base64 with line breaks, as GitHub sends files.
fn decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0);
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' => continue,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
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

    #[test]
    fn a_picture_can_come_from_this_disk() {
        let readme = readme("README.md", "![a](a/x.png) ![b](https://example.com/b.png)");
        assert_eq!(readme.pictures(), BTreeSet::from(["a/x.png".to_string()]));
        let done = readme.complete(|path| Some(format!("file:///cache/{path}")));
        assert_eq!(
            done,
            "![a](file:///cache/a/x.png) ![b](https://example.com/b.png)"
        );
    }
}
