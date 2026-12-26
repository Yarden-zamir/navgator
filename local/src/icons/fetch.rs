//! Downloads pictures and finds the favicon of a site.

use crate::address;
use objc2_foundation::{NSData, NSString, NSURL};
use std::process::{Command, Stdio};
use url::Url;

const LARGEST: &str = "3000000";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Miss {
    /// The answer was no. Asking again soon gives the same.
    Gone,
    /// No answer, for example without a network.
    Later,
}

struct Got {
    bytes: Vec<u8>,
    /// Where it came from after all redirects.
    from: Url,
}

/// `curl` comes with macOS and knows its proxies and certificates.
fn get(url: &Url) -> Result<Got, Miss> {
    let private = address::is_private(url);
    let output = Command::new("/usr/bin/curl")
        // Not the settings of the user, which can print more than the file.
        .arg("-q")
        .args(["--silent", "--location", "--max-redirs", "5", "--globoff"])
        .args(["--proto", "=http,https", "--proto-redir", "=http,https"])
        .args(["--connect-timeout", "5", "--max-time", "15"])
        .args(["--max-filesize", LARGEST, "--compressed"])
        .args(["--write-out", "%{stderr}%{http_code} %{url_effective}"])
        .args(["--url", url.as_str()])
        .stdin(Stdio::null())
        .output()
        .map_err(|_| Miss::Later)?;
    let news = String::from_utf8_lossy(&output.stderr);
    let (code, from) = news.trim().split_once(' ').ok_or(Miss::Later)?;
    let code = code.parse::<u16>().map_err(|_| Miss::Later)?;
    match code {
        200..=299 if output.status.success() => {}
        // Too many requests, or a server in trouble.
        429 | 500.. | 0 => return Err(Miss::Later),
        200..=299 if output.status.code() != Some(63) => return Err(Miss::Later),
        _ => return Err(Miss::Gone),
    }
    let from = address::web(from).ok_or(Miss::Gone)?;
    if !private && address::is_private(&from) {
        return Err(Miss::Gone);
    }
    Ok(Got {
        bytes: output.stdout,
        from,
    })
}

pub(super) fn picture(url: &str, px: u32) -> Result<Vec<u8>, Miss> {
    let mut url = address::web(url).ok_or(Miss::Gone)?;
    if address::is_private(&url) {
        return Err(Miss::Gone);
    }
    if is_avatar(&url) {
        // GitHub makes the small picture, so we do not load the large one.
        let others = url
            .query_pairs()
            .filter(|(name, _)| name != "s" && name != "size")
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect::<Vec<_>>();
        url.query_pairs_mut()
            .clear()
            .extend_pairs(others)
            .append_pair("s", &px.max(64).to_string());
    }
    get(&url).map(|got| got.bytes)
}

/// A picture in a text. Loading it tells its server who reads the text, so only
/// GitHub counts, which has the text itself.
pub(super) fn photo(url: &Url) -> Result<Vec<u8>, Miss> {
    let host = url.host_str().unwrap_or_default();
    let known = host == "github.com" || host.ends_with(".githubusercontent.com");
    if url.scheme() != "https" || !known {
        return Err(Miss::Gone);
    }
    get(url).map(|got| got.bytes)
}

pub(super) fn is_avatar(url: &Url) -> bool {
    url.host_str() == Some("avatars.githubusercontent.com")
}

/// Each picture that a site calls its icon, best first, until `use_it` takes
/// one.
pub(super) fn favicon<T>(
    site: &str,
    px: u32,
    use_it: impl Fn(&[u8]) -> Option<T>,
) -> Result<T, Miss> {
    let site = address::web(site).ok_or(Miss::Gone)?;
    let page = get(&site)?;
    let private = address::is_private(&page.from);
    let html = String::from_utf8_lossy(&page.bytes);
    let mut wanted = links(&html, px)
        .into_iter()
        .filter_map(|href| page.from.join(&href).ok())
        .collect::<Vec<_>>();
    wanted.extend(page.from.join("/favicon.ico").ok());
    let mut miss = Miss::Gone;
    for url in wanted {
        let bytes = if url.scheme() == "data" {
            data(&url)
        } else if address::is_private(&url) && !private {
            continue;
        } else {
            get(&url).map(|got| got.bytes)
        };
        match bytes {
            Ok(bytes) => {
                if let Some(used) = use_it(&bytes) {
                    return Ok(used);
                }
            }
            Err(Miss::Later) => miss = Miss::Later,
            Err(Miss::Gone) => {}
        }
    }
    Err(miss)
}

/// A picture that is written into its address.
fn data(url: &Url) -> Result<Vec<u8>, Miss> {
    debug_assert_eq!(url.scheme(), "data");
    let url = NSURL::URLWithString(&NSString::from_str(url.as_str())).ok_or(Miss::Gone)?;
    NSData::dataWithContentsOfURL(&url)
        .map(|data| data.to_vec())
        .ok_or(Miss::Gone)
}

/// The addresses in the `<link rel="icon">` tags, best for `px` first.
fn links(html: &str, px: u32) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = lower[at..].find("<link").map(|start| at + start + 5) {
        let tag = attributes(&html[start..]);
        at = start;
        let get = |name: &str| {
            tag.iter()
                .find(|(have, _)| have == name)
                .map(|(_, value)| value.as_str())
        };
        let rel = get("rel").unwrap_or_default().to_ascii_lowercase();
        let touch = rel
            .split_whitespace()
            .any(|word| word.starts_with("apple-touch-icon"));
        if !touch && !rel.split_whitespace().any(|word| word == "icon") {
            continue;
        }
        let Some(href) = get("href").filter(|href| !href.is_empty()) else {
            continue;
        };
        let size = get("sizes")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .split_whitespace()
            .filter_map(|size| size.split('x').next()?.parse::<u32>().ok())
            .max()
            .unwrap_or(if touch { 180 } else { 32 });
        let drawn = href.contains(".svg") || get("type") == Some("image/svg+xml");
        // A picture for a dark browser bar can be white.
        let special = get("media").is_some_and(|media| media.contains("dark"));
        let fit = match (drawn, size >= px) {
            (true, _) => 0,
            (false, true) => size,
            (false, false) => 10_000 - size.min(9_000),
        };
        found.push(((special, fit), href.to_string()));
    }
    found.sort_by_key(|(fit, _)| *fit);
    found.into_iter().map(|(_, href)| href).collect()
}

/// The attributes of a tag, from after its name to its `>`.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|ch: char| ch.is_whitespace() || ch == '/');
        if rest.is_empty() || rest.starts_with('>') {
            return found;
        }
        let end = rest
            .find(|ch: char| ch.is_whitespace() || matches!(ch, '=' | '>'))
            .unwrap_or(rest.len());
        let name = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let quote = after.chars().next().filter(|ch| matches!(ch, '"' | '\''));
            let (text, end) = match quote {
                Some(quote) => {
                    let text = &after[1..];
                    let end = text.find(quote).unwrap_or(text.len());
                    (text, (end, (end + 1).min(text.len())))
                }
                None => {
                    let end = after
                        .find(|ch: char| ch.is_whitespace() || ch == '>')
                        .unwrap_or(after.len());
                    (after, (end, end))
                }
            };
            value = &text[..end.0];
            rest = &text[end.1..];
        } else if end == 0 {
            // A lone sign, such as a quote. Go past it.
            let next = rest.chars().next().map_or(0, char::len_utf8);
            rest = &rest[next..];
        }
        found.push((name, value.replace("&amp;", "&")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_icon_of_a_page_comes_first() {
        let html = r##"<HEAD><link rel="stylesheet" href="/a.css">
            <link rel=icon href=/small.png sizes=16x16>
            <link rel="shortcut icon" href='/big.png?a=1&amp;b=2' sizes="96x96">
            <link rel="apple-touch-icon" href="/touch.png">
            <link rel="mask-icon" href="/mask.svg" color="#000">
            <link rel="icon" media="(prefers-color-scheme: dark)" href="/dark.svg">
            <link rel="icon" type="image/svg+xml" href="/logo.svg" /><link rel="icon"><link"##;
        assert_eq!(
            links(html, 32),
            [
                "/logo.svg",
                "/big.png?a=1&b=2",
                "/touch.png",
                "/small.png",
                "/dark.svg"
            ]
        );
    }

    #[test]
    fn an_icon_may_be_in_the_address() {
        let url = Url::parse("data:image/svg+xml,%3Csvg/%3E").expect("an address");
        assert_eq!(data(&url).as_deref(), Ok(&b"<svg/>"[..]));
    }

    #[test]
    fn a_text_loads_pictures_only_from_github() {
        for url in [
            "https://tracker.example/pixel.png",
            "http://github.com/a/b/raw/main/x.png",
            "https://github.com.evil.example/x.png",
        ] {
            let url = Url::parse(url).expect("an address");
            assert_eq!(photo(&url), Err(Miss::Gone), "{url}");
        }
    }

    #[test]
    fn a_stranger_cannot_make_us_ask_in_the_own_network() {
        for url in ["http://127.0.0.1:1/x.png", "http://router/x", "file:///x"] {
            assert_eq!(picture(url, 32), Err(Miss::Gone), "{url}");
        }
    }
}
