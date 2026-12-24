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
    // The open `<a>` in a paragraph: its edit, its address, and whether text
    // follows it.
    let mut anchor: Option<(usize, String, bool)> = None;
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
            Event::InlineHtml(tag) if ends_anchor(&tag) => {
                let end = match anchor.take() {
                    Some((start, href, true)) => {
                        edits[start].1 = "[".to_string();
                        format!("](<{href}>)")
                    }
                    _ => String::new(),
                };
                edits.push((range, end));
            }
            Event::InlineHtml(tag) => match anchor_href(&tag).filter(|_| anchor.is_none()) {
                Some(href) => {
                    anchor = Some((edits.len(), href, false));
                    edits.push((range, String::new()));
                }
                None => edits.push((whole_line(source, range), String::new())),
            },
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) => anchor = None,
            Event::Text(ref text) | Event::Code(ref text) => {
                if let Some((_, _, has_text)) = &mut anchor {
                    *has_text |= !text.trim().is_empty();
                }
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

/// The address of an `<a href>` tag.
fn anchor_href(tag: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let rest = lower.strip_prefix("<a")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let value = &tag[lower.find("href=")? + "href=".len()..];
    let quote = value.chars().next().filter(|ch| "\"'".contains(*ch))?;
    let href = value[1..].split(quote).next()?;
    (!href.is_empty() && !href.contains(['<', '>', '\n'])).then(|| href.to_string())
}

fn ends_anchor(tag: &str) -> bool {
    tag.eq_ignore_ascii_case("</a>")
}

/// A tag alone on its line takes the line with it: a blank line would end the
/// paragraph around it.
fn whole_line(source: &str, range: Range<usize>) -> Range<usize> {
    let line = source[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let alone = source[line..range.start].trim().is_empty();
    match source[range.end..].find('\n') {
        Some(end) if alone && source[range.end..range.end + end].trim().is_empty() => {
            line..range.end + end + 1
        }
        _ => range,
    }
}

/// Remove the tags of an HTML block. A heading stays a heading.
fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    // Where the text of the open link starts in `out`, and its address.
    let mut anchor: Option<(usize, String)> = None;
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
        let tag = &rest[..end + close.len()];
        if ends_anchor(tag) {
            // Only a link with both ends in this block and with text counts.
            if let Some((start, href)) = anchor.take() {
                let text = out[start..]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                out.truncate(start);
                if !text.is_empty() {
                    out.push_str(&format!("[{text}](<{href}>)"));
                }
            }
        } else if anchor.is_none() {
            anchor = anchor_href(tag).map(|href| (out.len(), href));
        }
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
    fn links_over_several_lines_leave_no_brackets() {
        let badge = "<a href=\"https://ci.dev\">\n  <img src=\"a.svg\">\n</a>";
        for source in [
            format!("<p>\n{badge}\n</p>"),
            format!("{badge}\n"),
            format!("Text {badge} more"),
            "<div>\n<a href=\"https://ci.dev\">\n\nlost\n\n</a>\n</div>".to_string(),
        ] {
            let text = plain_markdown(&source);
            assert!(!text.contains(['[', ']', '<']), "{source:?} gives {text:?}");
        }
        let text = plain_markdown(
            "<p>\n<a href=\"https://x.dev\">\n  <img src=\"a.svg\">\n  The\n  site\n</a>\n</p>\n\nSee <a href=\"b.md\">\n<img src=\"b.svg\">\nthis</a>.",
        );
        assert!(text.contains("[The site](<https://x.dev>)"), "{text}");
        assert!(
            text.contains("](<b.md>)") && !text.contains("\n\nthis"),
            "{text}"
        );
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
