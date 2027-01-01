//! What a page in the preview may open. It loads without a click, so it gets
//! less than a page in a browser.

// spec: docs/specs/strangers.md

use navgator_mac::address;
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Frame {
    Main,
    Inner,
    /// The link asks for a new window.
    New,
}

pub(super) struct Ask<'a> {
    pub url: &'a str,
    pub frame: Frame,
    /// The user clicked on a link.
    pub click: bool,
    pub download: bool,
    /// The page that asks is on this Mac or in its network.
    pub from_private: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Allow,
    Block,
    /// The browser of the user does this better.
    Outside,
}

pub(super) fn judge(ask: &Ask) -> Verdict {
    let Some(url) = address::web(ask.url) else {
        let scheme = Url::parse(ask.url).map(|url| url.scheme().to_string());
        return match (scheme.as_deref(), ask.frame) {
            (Ok("mailto"), _) if ask.click => Verdict::Outside,
            (Ok("about"), _) | (Ok("blob" | "data"), Frame::Inner) => Verdict::Allow,
            // Other apps, files of this Mac, and whatever comes next.
            _ => Verdict::Block,
        };
    };
    if address::is_private(&url) && !ask.from_private {
        return Verdict::Block;
    }
    match (ask.frame, ask.download, ask.click) {
        (_, true, true) | (Frame::New, _, true) => Verdict::Outside,
        (_, true, false) => Verdict::Block,
        // A script asks for a window. WebKit lets it only after a click, and
        // then asks for the window itself.
        _ => Verdict::Allow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Frame::*;
    use Verdict::*;

    // spec: docs/specs/strangers.md#2,8
    #[test]
    fn a_page_reaches_only_its_own_world_and_leaves_it_with_a_click() {
        let of = |url, frame, click, download, from_private| {
            judge(&Ask { url, frame, click, download, from_private })
        };
        for frame in [Main, Inner, New] {
            for url in ["http://localhost:3000/", "http://192.168.1.1/reboot"] {
                assert_eq!(of(url, frame, true, false, false), Block, "{url}");
                assert_eq!(of(url, frame, false, false, true), Allow, "{url}");
            }
            for url in ["vscode://x", "file:///etc/hosts", "no address"] {
                assert_eq!(of(url, frame, true, false, true), Block, "{url}");
            }
            assert_eq!(of("about:blank", frame, false, false, false), Allow);
            let data = of("data:text/html,x", frame, true, false, true);
            assert_eq!(data == Allow, frame == Inner);
            for (click, verdict) in [(true, Outside), (false, Block)] {
                assert_eq!(of("mailto:a@b.example", frame, click, false, false), verdict);
                assert_eq!(of("https://a.example/", frame, click, true, false), verdict);
            }
            let click = of("https://a.example/", frame, true, false, false);
            assert_eq!(click, if frame == New { Outside } else { Allow });
            assert_eq!(of("https://a.example/", frame, false, false, false), Allow);
        }
    }
}
