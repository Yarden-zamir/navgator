//! Downloads pictures and finds the favicon of a site.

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
    let private = address::is_private(&page.from);
    let mut wanted = links(&String::from_utf8_lossy(&page.bytes), px);
    wanted.push("/favicon.ico".to_string());
    let mut miss = Miss::Gone;
    for url in wanted.iter().filter_map(|link| page.from.join(link).ok()) {
        let bytes = if url.scheme() == "data" {
            data(&url)
        } else if address::is_private(&url) && !private {
            continue;
        } else {
            get(&url).map(|got| got.bytes)
        };
        match bytes.and_then(|bytes| use_it(&bytes)) {
            Err(Miss::Gone) => {}
            Err(Miss::Later) => miss = Miss::Later,
            used => return used,
        }
    }
    Err(miss)
}

/// A picture that is written into its address.
fn data(url: &Url) -> Result<Vec<u8>, Miss> {
    let url = NSURL::URLWithString(&NSString::from_str(url.as_str())).ok_or(Miss::Gone)?;
    NSData::dataWithContentsOfURL(&url).map(|data| data.to_vec()).ok_or(Miss::Gone)
}

/// The addresses in the `<link rel="icon">` tags, best for `px` first.
fn links(page: &str, px: u32) -> Vec<String> {
    let icons = html::tags(page, "link").filter_map(|tag| {
        let tag = html::attributes(page, tag);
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
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        },
    };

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
            ["/logo.svg", "/big.png?a=1&b=2", "/touch.png", "/small.png", "/dark.svg"]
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
            assert_eq!(photo(url), Err(Miss::Gone), "{url}");
        }
    }

    /// Answers each request with `answer`, and counts them.
    fn server(answer: impl Fn(&str) -> String + Send + 'static) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let address = format!("http://{}", listener.local_addr().expect("an address"));
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.expect("a request");
                let mut text = [0; 2_048];
                let size = stream.read(&mut text).expect("readable");
                let text = String::from_utf8_lossy(&text[..size]).into_owned();
                count.fetch_add(1, Ordering::SeqCst);
                let path = text.split(' ').nth(1).unwrap_or_default();
                stream.write_all(answer(path).as_bytes()).expect("writable");
            }
        });
        (address, asked)
    }

    #[test]
    fn a_redirect_never_leads_into_the_own_network() {
        let (inside, asked) = server(|_| "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi".into());
        let public = Url::parse("https://tides.example.com/icon.png").expect("an address");
        let to = inside.clone();
        // The first answer comes from outside, the next ones from the network.
        let got = follow(&public, |url, private| match url == &public {
            true => Ok(Answer::Redirect(to.clone())),
            false => ask(url, private, &resolve),
        });
        assert_eq!(got.err(), Some(Miss::Gone));
        assert_eq!(asked.load(Ordering::SeqCst), 0, "nobody asked there");
        let direct = get(&Url::parse(&inside).expect("an address"));
        assert_eq!(direct.map(|got| got.bytes).ok(), Some(b"hi".to_vec()));
    }

    #[test]
    fn a_public_name_never_leads_into_the_own_network() {
        let (inside, asked) = server(|_| "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi".into());
        let port = Url::parse(&inside).expect("an address").port();
        let mut url = Url::parse("http://tides.example.com/icon.png").expect("an address");
        url.set_port(port).expect("a port");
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
        let pinned = pin(&url, false, &|_, _| Ok(vec![away, six])).expect("public");
        let port = port.expect("a port");
        let wanted = format!("tides.example.com:{port}:93.184.216.34,[2606:4700::1111]");
        assert_eq!(pinned, Some(wanted));
    }

    #[test]
    fn redirects_lead_on_and_come_to_an_end() {
        let (start, asked) = server(|path| match path {
            "/a" => "HTTP/1.1 302 Found\r\nLocation: /b/c\r\nContent-Length: 0\r\n\r\n".into(),
            "/b/c" => "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi".into(),
            _ => "HTTP/1.1 301 Moved\r\nLocation: /loop\r\nContent-Length: 0\r\n\r\n".into(),
        });
        let url = |path: &str| Url::parse(&format!("{start}{path}")).expect("an address");
        let got = get(&url("/a")).expect("a picture");
        assert_eq!((got.bytes.as_slice(), got.from.path()), (&b"hi"[..], "/b/c"));
        assert_eq!(get(&url("/loop")).err(), Some(Miss::Gone));
        assert_eq!(asked.load(Ordering::SeqCst), 2 + REDIRECTS + 1);
    }

    #[test]
    fn a_stranger_cannot_make_us_ask_in_the_own_network() {
        for url in ["http://127.0.0.1:1/x.png", "http://router/x", "file:///x"] {
            assert_eq!(picture(url, 32), Err(Miss::Gone), "{url}");
        }
    }
}
