//! Downloads pictures and finds the favicon of a site.

// spec: docs/specs/strangers.md

use crate::{address, html};
use objc2_foundation::{NSData, NSString, NSURL};
use std::{
    io,
    net::{IpAddr, ToSocketAddrs},
    process::{Command, Stdio},
};
use url::{Host, Url};

const LARGEST: &str = "3000000";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Miss {
    /// The answer was no. Asking again soon gives the same.
    Gone,
    /// No answer, for example without a network.
    Later,
}

#[derive(Debug)]
struct Got {
    bytes: Vec<u8>,
    /// Where it came from after all redirects.
    from: Url,
}

const REDIRECTS: usize = 5;

/// Follow the redirects here and not in `curl`, so that each address is
/// checked before anyone asks there.
fn get(url: &Url) -> Result<Got, Miss> {
    follow(url, |url, private| ask(url, private, &resolve))
}

fn follow(url: &Url, ask: impl Fn(&Url, bool) -> Result<Answer, Miss>) -> Result<Got, Miss> {
    let private = address::is_private(url);
    let mut from = url.clone();
    for _ in 0..=REDIRECTS {
        let to = match ask(&from, private)? {
            Answer::Bytes(bytes) => return Ok(Got { bytes, from }),
            Answer::Redirect(to) => address::web(&to).ok_or(Miss::Gone)?,
        };
        if !private && address::is_private(&to) {
            return Err(Miss::Gone);
        }
        from = to;
    }
    Err(Miss::Gone)
}

#[derive(Debug)]
enum Answer {
    Bytes(Vec<u8>),
    Redirect(String),
}

type Resolve<'a> = &'a dyn Fn(&str, u16) -> io::Result<Vec<IpAddr>>;

fn resolve(host: &str, port: u16) -> io::Result<Vec<IpAddr>> {
    let all = (host, port).to_socket_addrs()?;
    Ok(all.map(|address| address.ip()).collect())
}

/// The computers behind the name, for `curl --resolve`. A public name can lead
/// into the own network, so look at them first, and let `curl` ask exactly
/// these: a second question could get another answer.
fn pin(url: &Url, private: bool, resolve: Resolve) -> Result<Option<String>, Miss> {
    let Some(Host::Domain(host)) = url.host() else {
        return Ok(None);
    };
    let port = url.port_or_known_default().ok_or(Miss::Gone)?;
    let all = resolve(host, port).map_err(|_| Miss::Later)?;
    if all.is_empty() {
        return Err(Miss::Later);
    }
    if !private && all.iter().copied().any(address::private_ip) {
        return Err(Miss::Gone);
    }
    let all = all.iter().map(|ip| match ip {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    });
    let all = all.collect::<Vec<_>>().join(",");
    Ok(Some(format!("{host}:{port}:{all}")))
}

/// `curl` comes with macOS and knows its certificates.
fn ask(url: &Url, private: bool, resolve: Resolve) -> Result<Answer, Miss> {
    let pin = pin(url, private, resolve)?;
    let pin = pin.iter().flat_map(|pin| ["--resolve", pin.as_str()]);
    let output = Command::new("/usr/bin/curl")
        // Not the settings of the user, which can print more than the file.
        .arg("-q")
        .args(["--silent", "--globoff", "--proto", "=http,https"])
        .args(["--connect-timeout", "5", "--max-time", "15"])
        .args(["--max-filesize", LARGEST, "--compressed"])
        .args(["--write-out", "%{stderr}%{http_code} %{redirect_url}"])
        // A proxy would look the name up once more.
        .args(["--noproxy", "*"])
        .args(pin)
        .args(["--url", url.as_str()])
        .stdin(Stdio::null())
        .output()
        .map_err(|_| Miss::Later)?;
    let news = String::from_utf8_lossy(&output.stderr);
    let (code, to) = news.trim_start().split_once(' ').ok_or(Miss::Later)?;
    let code = code.parse::<u16>().map_err(|_| Miss::Later)?;
    match code {
        200..=299 if output.status.success() => Ok(Answer::Bytes(output.stdout)),
        301 | 302 | 303 | 307 | 308 if !to.trim().is_empty() => {
            Ok(Answer::Redirect(to.trim().to_string()))
        }
        // Too many requests, or a server in trouble.
        429 | 500.. | 0 => Err(Miss::Later),
        200..=299 if output.status.code() != Some(63) => Err(Miss::Later),
        _ => Err(Miss::Gone),
    }
}

pub(super) fn picture(url: &str, px: u32) -> Result<Vec<u8>, Miss> {
    let mut url = address::web(url).filter(|url| !address::is_private(url)).ok_or(Miss::Gone)?;
    if is_avatar(&url) {
        // GitHub makes the small picture, so we do not load the large one.
        let all = url.query_pairs().into_owned();
        let others = all.filter(|(name, _)| name != "s" && name != "size").collect::<Vec<_>>();
        let size = px.max(64).to_string();
        url.query_pairs_mut().clear().extend_pairs(others).append_pair("s", &size);
    }
    get(&url).map(|got| got.bytes)
}

/// A picture in a text. Loading it tells its server who reads the text, so only
/// GitHub counts, which has the text itself.
pub(super) fn photo(url: &str) -> Result<Vec<u8>, Miss> {
    let is_known = |url: &Url| {
        let host = url.host_str().unwrap_or_default();
        let is_github = host == "github.com" || host.ends_with(".githubusercontent.com");
        url.scheme() == "https" && is_github
    };
    let url = address::web(url).filter(is_known).ok_or(Miss::Gone)?;
    get(&url).map(|got| got.bytes)
}

pub(super) fn is_avatar(url: &Url) -> bool {
    url.host_str() == Some("avatars.githubusercontent.com")
}

/// Each picture that a site calls its icon, best first, until `use_it` takes
/// one.
pub(super) fn favicon<T>(
    site: &str,
    px: u32,
    use_it: impl Fn(&[u8]) -> Result<T, Miss>,
) -> Result<T, Miss> {
    let page = get(&address::web(site).ok_or(Miss::Gone)?)?;
    let mut miss = Miss::Gone;
    for url in wanted(&page.from, &String::from_utf8_lossy(&page.bytes), px) {
        let bytes = match url.scheme() {
            "data" => data(&url),
            _ => get(&url).map(|got| got.bytes),
        };
        match bytes.and_then(|bytes| use_it(&bytes)) {
            Err(Miss::Gone) => {}
            Err(Miss::Later) => miss = Miss::Later,
            used => return used,
        }
    }
    Err(miss)
}

/// The icons of a page, best first. A public one must not lead into the own
/// network.
fn wanted(page: &Url, html: &str, px: u32) -> Vec<Url> {
    let mut links = links(html, px);
    links.push("/favicon.ico".to_string());
    let icons = links.iter().filter_map(|link| page.join(link).ok());
    let may = |url: &Url| {
        url.scheme() == "data" || address::is_private(page) || !address::is_private(url)
    };
    icons.filter(may).collect()
}

/// A picture that is written into its address.
fn data(url: &Url) -> Result<Vec<u8>, Miss> {
    let url = NSURL::URLWithString(&NSString::from_str(url.as_str())).ok_or(Miss::Gone)?;
    NSData::dataWithContentsOfURL(&url).map(|data| data.to_vec()).ok_or(Miss::Gone)
}

/// The addresses in the `<link rel="icon">` tags, best for `px` first.
fn links(page: &str, px: u32) -> Vec<String> {
    let icons = html::tags(page, "link").filter_map(|tag| {
        let get = |name: &str| {
            let (_, value) = tag.iter().find(|(have, _)| have == name)?;
            Some(page[value.clone()].replace("&amp;", "&"))
        };
        let words = |name: &str| get(name).unwrap_or_default().to_ascii_lowercase();
        let rel = words("rel");
        let touch = rel.split_whitespace().any(|word| word.starts_with("apple-touch-icon"));
        if !touch && !rel.split_whitespace().any(|word| word == "icon") {
            return None;
        }
        let href = get("href").filter(|href| !href.is_empty())?;
        let sizes = words("sizes");
        let sizes =
            sizes.split_whitespace().filter_map(|size| size.split('x').next()?.parse().ok());
        let size = sizes.max().unwrap_or(if touch { 180 } else { 32 });
        // A picture for a dark browser bar can be white.
        let special = words("media").contains("dark");
        let fit = if href.contains(".svg") || words("type") == "image/svg+xml" {
            0
        } else if size >= px {
            size
        } else {
            10_000 - size.min(9_000)
        };
        Some((special, fit, href))
    });
    let mut icons = icons.collect::<Vec<_>>();
    icons.sort_by_key(|(special, fit, _)| (*special, *fit));
    icons.into_iter().map(|(.., href)| href).collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        },
    };

    fn url(text: &str) -> Url {
        Url::parse(text).expect("an address")
    }

    /// Answers each path with a status, more headers and a body, and counts the
    /// requests.
    pub fn server(
        answer: impl Fn(&str) -> (&'static str, String) + Send + 'static,
    ) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = format!("http://{}", listener.local_addr().expect("an address"));
        let asked = Arc::<AtomicUsize>::default();
        let count = Arc::clone(&asked);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.expect("a request");
                let mut text = [0; 4_096];
                let size = stream.read(&mut text).unwrap_or(0);
                count.fetch_add(1, Ordering::SeqCst);
                let text = String::from_utf8_lossy(&text[..size]);
                let (status, body) = answer(text.split(' ').nth(1).unwrap_or_default());
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
            }
        });
        (address, asked)
    }

    /// One in the own network.
    fn inside() -> (String, Arc<AtomicUsize>) {
        server(|_| ("200 OK", "hi".to_string()))
    }

    #[test]
    fn the_best_icon_of_a_page_comes_first() {
        let html = r##"<HEAD><link rel="stylesheet" href="/a.css">
            <link rel=icon href=/small.png sizes=16x16>
            <link rel="shortcut icon" href='/big.png?a=1&amp;b=2' sizes="96x96">
            <link rel="apple-touch-icon" href="/touch.png">
            <link rel="mask-icon" href="/mask.svg" color="#000">
            <link rel="icon" media="(prefers-color-scheme: dark)" href="/dark.svg">
            <link rel="icon" type="image/svg+xml" href="/logo.svg" /><link rel="icon"><link"##;
        let best = ["/logo.svg", "/big.png?a=1&b=2", "/touch.png", "/small.png", "/dark.svg"];
        assert_eq!(links(html, 32), best);
    }

    // spec: docs/specs/strangers.md#2
    #[test]
    fn a_public_page_names_no_icon_in_the_own_network() {
        let html = "<link rel=icon href=http://192.168.1.1/x.svg><link rel=icon href=data:,x>";
        let icons = |page: &str| {
            let icons = wanted(&url(page), html, 32).into_iter();
            icons.map(String::from).collect::<Vec<_>>()
        };
        let own = "https://tides.example.com/favicon.ico";
        assert_eq!(icons("https://tides.example.com/map"), ["data:,x", own]);
        let router = ["http://192.168.1.1/x.svg", "data:,x", "http://router/favicon.ico"];
        assert_eq!(icons("http://router/"), router);
    }

    #[test]
    fn a_huge_file_is_not_loaded() {
        let (address, _) = server(|_| ("200 OK", "x".repeat(3_000_001)));
        assert_eq!(get(&url(&address)).err(), Some(Miss::Gone));
    }

    #[test]
    fn an_icon_may_be_in_the_address() {
        let icon = data(&url("data:image/svg+xml,%3Csvg/%3E"));
        assert_eq!(icon.as_deref(), Ok(&b"<svg/>"[..]));
    }

    #[test]
    fn a_stranger_cannot_choose_whom_we_ask() {
        for url in [
            "https://tracker.example/pixel.png",
            "http://github.com/a/b/raw/main/x.png",
            "https://github.com.evil.example/x.png",
        ] {
            assert_eq!(photo(url), Err(Miss::Gone), "{url}");
        }
        for url in ["http://127.0.0.1:1/x.png", "http://router/x", "file:///x"] {
            assert_eq!(picture(url, 32), Err(Miss::Gone), "{url}");
        }
    }

    // spec: docs/specs/strangers.md#2
    #[test]
    fn a_redirect_never_leads_into_the_own_network() {
        let (inside, asked) = inside();
        let public = url("https://tides.example.com/icon.png");
        // The first answer comes from outside, the next ones from the network.
        let got = follow(&public, |url, private| match url == &public {
            true => Ok(Answer::Redirect(inside.clone())),
            false => ask(url, private, &resolve),
        });
        assert_eq!(got.err(), Some(Miss::Gone));
        assert_eq!(asked.load(Ordering::SeqCst), 0, "nobody asked there");
        assert_eq!(get(&url(&inside)).map(|got| got.bytes), Ok(b"hi".to_vec()));
    }

    // spec: docs/specs/strangers.md#2
    #[test]
    fn a_public_name_never_leads_into_the_own_network() {
        let (inside, asked) = inside();
        let port = url(&inside).port().expect("a port");
        let url = url(&format!("http://tides.example.com:{port}/icon.png"));
        let here = IpAddr::from([127, 0, 0, 1]);
        let away = IpAddr::from([93, 184, 216, 34]);
        for all in [vec![here], vec![away, here]] {
            let answer = ask(&url, false, &|_, _| Ok(all.clone()));
            assert_eq!(answer.err(), Some(Miss::Gone));
        }
        assert_eq!(asked.load(Ordering::SeqCst), 0, "nobody asked there");
        let lost = ask(&url, false, &|_, _| Err(io::ErrorKind::NotFound.into()));
        assert_eq!(lost.err(), Some(Miss::Later));
        // `curl` asks the address that was looked at, and no other one.
        let answer = ask(&url, true, &|_, _| Ok(vec![here]));
        assert!(matches!(answer, Ok(Answer::Bytes(bytes)) if bytes == b"hi"));
        let six = "2606:4700::1111".parse().expect("an address");
        let pinned = pin(&url, false, &|_, _| Ok(vec![away, six]));
        let wanted = format!("tides.example.com:{port}:93.184.216.34,[2606:4700::1111]");
        assert_eq!(pinned, Ok(Some(wanted)));
    }

    #[test]
    fn redirects_lead_on_and_come_to_an_end() {
        let (start, asked) = server(|path| match path {
            "/a" => ("302 Found\r\nLocation: /b/c", String::new()),
            "/b/c" => ("200 OK", "hi".to_string()),
            _ => ("301 Moved\r\nLocation: /loop", String::new()),
        });
        let got = get(&url(&format!("{start}/a"))).expect("a picture");
        assert_eq!((got.bytes.as_slice(), got.from.path()), (&b"hi"[..], "/b/c"));
        assert_eq!(get(&url(&format!("{start}/loop"))).err(), Some(Miss::Gone));
        assert_eq!(asked.load(Ordering::SeqCst), 2 + REDIRECTS + 1);
    }
}
