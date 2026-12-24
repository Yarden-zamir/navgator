//! READMEs hold HTML and images that the Markdown view cannot draw, and links
//! that only work on GitHub. This turns them into text that reads well here.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// Drop images and HTML tags, and keep the text between the tags.
pub fn plain_markdown(source: &str) -> String {
    let mut text = source.to_string();
    // Text that sat in an HTML block is Markdown once its tags are gone.
    for _ in 0..3 {
        let next = strip(&text);
        if next == text {
            break;
        }
        text = next;
    }
    text
}

fn strip(source: &str) -> String {
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    // The open link: its range, and whether it has text or an image.
    let mut link: Option<(Range<usize>, bool, bool)> = None;
    let mut image_depth = 0;
    let mut anchor = None;
    for (event, range) in Parser::new_ext(source, Options::ENABLE_TABLES).into_offset_iter() {
        match event {
            Event::Start(Tag::Image { .. }) => {
                if image_depth == 0 {
                    edits.push((range, String::new()));
                    if let Some((_, _, image)) = &mut link {
                        *image = true;
                    }
                }
                image_depth += 1;
            }
            Event::End(TagEnd::Image) => image_depth -= 1,
            _ if image_depth > 0 => {}
            Event::Start(Tag::Link { .. }) => link = Some((range, false, false)),
            Event::End(TagEnd::Link) => {
                // A badge that links somewhere leaves no text to click.
                if let Some((range, false, _)) = link.take() {
                    edits.retain(|(edit, _)| edit.start < range.start);
                    edits.push((range, String::new()));
                }
            }
            Event::Start(Tag::HtmlBlock) => {
                let text = strip_tags(&source[range.clone()]);
                edits.push((range, text));
            }
            Event::InlineHtml(tag) => edits.push((range, link_mark(&tag, &mut anchor))),
            Event::Text(_) | Event::Code(_) => {
                if let Some((_, text, _)) = &mut link {
                    *text = true;
                }
            }
            _ => {}
        }
    }
    let mut out = String::with_capacity(source.len());
    let mut at = 0;
    for (range, text) in edits {
        if range.start < at {
            continue;
        }
        out.push_str(&source[at..range.start]);
        out.push_str(&text);
        at = range.end;
    }
    out.push_str(&source[at..]);
    out
}

/// The Markdown for an `<a href>` tag or its end, else nothing. `anchor` holds
/// the address of the open link.
fn link_mark(tag: &str, anchor: &mut Option<String>) -> String {
    let lower = tag.to_ascii_lowercase();
    if lower.starts_with("</a>") {
        return anchor
            .take()
            .map_or_else(String::new, |href| format!("](<{href}>)"));
    }
    if !lower.starts_with("<a ") && !lower.starts_with("<a\n") || anchor.is_some() {
        return String::new();
    }
    let href = lower.find("href=").and_then(|at| {
        let value = &tag[at + "href=".len()..];
        let quote = value.chars().next().filter(|ch| "\"'".contains(*ch))?;
        value[1..].split(quote).next()
    });
    match href {
        Some(href) if !href.is_empty() && !href.contains(['<', '>', '\n']) => {
            *anchor = Some(href.to_string());
            "[".to_string()
        }
        _ => String::new(),
    }
}

/// Remove the tags of an HTML block. A heading stays a heading.
fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut anchor = None;
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let is_tag =
            rest[1..].starts_with(|ch: char| ch.is_ascii_alphabetic() || "/!?".contains(ch));
        if !is_tag {
            out.push('<');
            rest = &rest[1..];
            continue;
        }
        let close = if rest.starts_with("<!--") { "-->" } else { ">" };
        let Some(end) = rest.find(close) else {
            // Without an end there is no later tag either.
            break;
        };
        let name = rest[1..end]
            .split(|ch: char| ch.is_whitespace() || ch == '/')
            .next()
            .unwrap_or_default();
        if let Some(level @ 1..=6) = name
            .strip_prefix(['h', 'H'])
            .and_then(|level| level.parse::<usize>().ok())
        {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&"#".repeat(level));
            out.push(' ');
        }
        out.push_str(&link_mark(&rest[..end + close.len()], &mut anchor));
        rest = &rest[end + close.len()..];
    }
    out.push_str(rest);
    // Indented HTML must not turn into a code block.
    let mut lines = out.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    lines.push('\n');
    lines
}

/// Where a click on `link` goes: web and mail addresses as they are, a path in
/// the repo to its page on GitHub, anything else nowhere. A README must not
/// open local files or apps.
pub fn link_target(link: &str, repo: Option<&str>) -> Option<String> {
    let link = link.trim();
    let scheme = link
        .split_once(':')
        .map(|(scheme, _)| scheme)
        .filter(|scheme| !scheme.contains(['/', '#', '?']));
    match scheme {
        Some(scheme) => ["http", "https", "mailto"]
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known))
            .then(|| link.to_string()),
        None if link.is_empty() || link.starts_with('#') || link.starts_with("//") => None,
        None => {
            let path = link.trim_start_matches("./").trim_start_matches('/');
            Some(format!("{}/blob/HEAD/{path}", repo?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_and_images_go_but_text_and_code_stay() {
        let text = plain_markdown(
            "<h1 align=\"center\">Title</h1>\n\n![Shot](a.png) and `<b>` <i>now</i>\n\n```\n<keep>\n```\n\n1 < 2 <https://x.dev>",
        );
        assert!(text.starts_with("# Title\n"), "{text}");
        assert!(text.contains(" and `<b>` now\n"), "{text}");
        assert!(text.contains("```\n<keep>\n```"), "{text}");
        assert!(text.ends_with("1 < 2 <https://x.dev>"), "{text}");
    }

    #[test]
    fn badges_and_tags_over_several_lines_go() {
        let text = plain_markdown(
            "<p align=\"center\">\n  <img\n    src=\"https://x.dev/a.png\"\n    width=\"200\">\n  Hello\n</p>\n\n[![CI][badge]](https://ci.dev) ![Build][badge] [docs ![i](i.png)](d.md)\n\n[badge]: https://x.dev/badge.svg\n",
        );
        assert!(!text.contains("<img") && !text.contains("width"), "{text}");
        assert!(!text.contains("![") && !text.contains("ci.dev"), "{text}");
        assert!(
            text.contains("Hello") && text.contains("[docs ](d.md)"),
            "{text}"
        );
    }

    #[test]
    fn html_links_keep_their_address() {
        let text = plain_markdown(
            "<p>\n  <a href=\"https://x.dev/a_(b)\">Site</a> |\n  <a href=\"https://y.dev\"><img src=\"y.svg\"></a>\n</p>\n\nSee <a href='FAQ.md'>the FAQ</a>.",
        );
        assert!(text.contains("[Site](<https://x.dev/a_(b)>)"), "{text}");
        assert!(text.contains("See [the FAQ](<FAQ.md>)."), "{text}");
        assert!(!text.contains("y.dev"), "{text}");
    }

    #[test]
    fn odd_text_stays_fast() {
        let start = std::time::Instant::now();
        plain_markdown(&"<".repeat(100_000));
        plain_markdown(&"a < b ".repeat(20_000));
        plain_markdown(&format!("<div>{}", "<".repeat(100_000)));
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    }

    #[test]
    fn links_stay_on_the_web() {
        let repo = Some("https://github.com/o/r");
        let go = |link: &str| link_target(link, repo);
        assert_eq!(go("https://x.dev").as_deref(), Some("https://x.dev"));
        assert_eq!(
            go("./docs/a.md#b").as_deref(),
            Some("https://github.com/o/r/blob/HEAD/docs/a.md#b")
        );
        for link in [
            "file:///etc/passwd",
            "ssh://host",
            "x-apple:y",
            "#top",
            "//x.dev",
            "",
        ] {
            assert_eq!(go(link), None, "{link}");
        }
        assert_eq!(link_target("docs/a.md", None), None);
    }
}
