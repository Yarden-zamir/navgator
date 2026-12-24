//! Turn README Markdown into HTML the browser renders safely.

use pulldown_cmark::{html, Event, Options, Parser, Tag, TagEnd};

/// Render README markdown to HTML for direct insertion in the page.
/// Raw HTML is dropped and only http(s), mailto and in-page links survive,
/// because the page can call the local API that runs commands.
pub fn markdown_to_html(markdown: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM;
    let mut dropped_links = Vec::new();
    let mut dropped_images = Vec::new();
    let events = Parser::new_ext(markdown, options).filter_map(|event| match event {
        Event::Html(_) | Event::InlineHtml(_) => None,
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let keep = safe_url(&dest_url, true);
            dropped_links.push(!keep);
            keep.then_some(Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }))
        }
        Event::End(TagEnd::Link) => {
            let dropped = dropped_links.pop().expect("link end follows link start");
            (!dropped).then_some(Event::End(TagEnd::Link))
        }
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            // An unsafe image keeps its alt text as plain text.
            let keep = safe_url(&dest_url, false);
            dropped_images.push(!keep);
            keep.then_some(Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }))
        }
        Event::End(TagEnd::Image) => {
            let dropped = dropped_images.pop().expect("image end follows image start");
            (!dropped).then_some(Event::End(TagEnd::Image))
        }
        other => Some(other),
    });
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

fn safe_url(url: &str, allow_page_links: bool) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || (allow_page_links && (lower.starts_with("mailto:") || lower.starts_with('#')))
}

#[cfg(test)]
mod tests {
    use super::markdown_to_html;

    #[test]
    fn markdown_drops_raw_html_and_script_links() {
        let html = markdown_to_html(
            "# Title\n\n<script>alert(1)</script>\n\n[bad](javascript:alert(1)) [good](https://example.com)",
        );
        assert!(html.contains("<h1>Title</h1>"));
        assert!(!html.contains("<script"));
        assert!(!html.contains("javascript:"));
        assert!(html.contains("bad"));
        assert!(html.contains(r#"<a href="https://example.com">good</a>"#));
    }

    #[test]
    fn markdown_keeps_alt_text_of_relative_images() {
        let html =
            markdown_to_html("![Screenshot](docs/shot.png) ![Badge](https://img.example/b.svg)");
        assert!(html.contains("Screenshot"));
        assert!(!html.contains("docs/shot.png"));
        assert!(html.contains(r#"<img src="https://img.example/b.svg" alt="Badge" />"#));
    }
}
