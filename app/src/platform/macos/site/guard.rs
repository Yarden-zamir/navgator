//! What a page in the preview may open. It loads without a click, so it gets
//! less than a page in a browser.

use navgator_local::address;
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

    fn of(url: &str, frame: Frame, click: bool, from_private: bool) -> Verdict {
        judge(&Ask {
            url,
            frame,
            click,
            download: false,
            from_private,
        })
    }

    #[test]
    fn a_public_page_never_reaches_the_own_network() {
        for url in ["http://localhost:3000/", "http://192.168.1.1/reboot"] {
            for frame in [Frame::Main, Frame::Inner, Frame::New] {
                assert_eq!(of(url, frame, true, false), Verdict::Block, "{url}");
            }
            assert_eq!(of(url, Frame::Main, false, true), Verdict::Allow);
        }
        assert_eq!(
            of("https://a.example/", Frame::Main, false, false),
            Verdict::Allow
        );
    }

    #[test]
    fn only_a_click_leaves_the_preview() {
        let url = "https://a.example/";
        assert_eq!(of(url, Frame::New, true, false), Verdict::Outside);
        assert_eq!(of(url, Frame::New, false, false), Verdict::Allow);
        assert_eq!(
            of("mailto:a@b.example", Frame::Main, true, false),
            Verdict::Outside
        );
        assert_eq!(
            of("mailto:a@b.example", Frame::Main, false, false),
            Verdict::Block
        );
        for click in [true, false] {
            for url in ["vscode://x", "file:///etc/hosts", "data:text/html,x"] {
                assert_eq!(of(url, Frame::Main, click, true), Verdict::Block, "{url}");
            }
        }
        for (click, verdict) in [(true, Verdict::Outside), (false, Verdict::Block)] {
            let ask = Ask {
                url,
                frame: Frame::Main,
                click,
                download: true,
                from_private: false,
            };
            assert_eq!(judge(&ask), verdict);
        }
    }
}
