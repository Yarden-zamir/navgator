//! Which web addresses lead into this Mac or its network. A page or a README
//! of a stranger must never make us ask something there.

// spec: docs/specs/strangers.md

use std::net::IpAddr;
use url::{Host, Url};

/// Only web pages; `file:`, `javascript:` and the like are no website.
pub fn web(address: &str) -> Option<Url> {
    Url::parse(address)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
}

pub fn is_private(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => private_ip(IpAddr::V4(ip)),
        Some(Host::Ipv6(ip)) => private_ip(IpAddr::V6(ip)),
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            // A name without a dot can only be one of the own network.
            !name.contains('.')
                || ["localhost", "local", "internal", "lan", "home.arpa"].iter().any(|end| {
                    name.strip_suffix(end)
                        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
                })
        }
        None => true,
    }
}

pub fn private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || a == 0
                // Shared addresses, which VPNs such as Tailscale use.
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => private_ip(IpAddr::V4(ip)),
            None => {
                let first = ip.segments()[0];
                ip.is_loopback()
                    || ip.is_unspecified()
                    || first & 0xfe00 == 0xfc00
                    || first & 0xffc0 == 0xfe80
            }
        },
    }
}

/// The same places as patterns for the content blocker of WebKit, which knows
/// no `|`. WebKit writes each address in its normal form before it compares.
pub fn private_patterns() -> Vec<String> {
    let hosts = [
        r"localhost\.?",
        r"[^/:]*\.localhost\.?",
        r"[^/:]*\.local\.?",
        r"[^/:]*\.internal\.?",
        r"[^/:]*\.lan\.?",
        r"[^/:]*\.home\.arpa\.?",
        // One word, such as a router.
        r"[^/:.\[]+",
        r"0\.[0-9.]+",
        r"127\.[0-9.]+",
        r"10\.[0-9]+\.[0-9]+\.[0-9]+",
        r"192\.168\.[0-9.]+",
        r"169\.254\.[0-9.]+",
        r"172\.1[6-9]\.[0-9.]+",
        r"172\.2[0-9]\.[0-9.]+",
        r"172\.3[01]\.[0-9.]+",
        r"100\.6[4-9]\.[0-9.]+",
        r"100\.[7-9][0-9]\.[0-9.]+",
        r"100\.1[01][0-9]\.[0-9.]+",
        r"100\.12[0-7]\.[0-9.]+",
        r"\[::[0-9a-f:.]*\]",
        r"\[f[cd][0-9a-f][0-9a-f]:[0-9a-f:.]*\]",
        r"\[fe[89ab][0-9a-f]:[0-9a-f:.]*\]",
    ];
    hosts.iter().map(|host| format!("^[a-z]+://([^/@]*@)?{host}[:/]")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/strangers.md#9
    #[test]
    fn private_places_are_known_in_any_spelling() {
        let private = "localhost:3000 localhost. app.localhost printer.local a.internal a.lan \
            a.home.arpa router 127.0.0.1 0x7f.1 2130706433 0.0.0.1 10.1.2.3 172.20.0.1 192.168.1.1 \
            169.254.169.254 255.255.255.255 100.64.0.1 100.127.9.9 [::] [::1]:8080 \
            [::ffff:10.0.0.1] [fd00::1] [fe80::1]";
        let public = "example.com 172.32.0.1 99.100.0.1 101.100.0.1 100.63.0.1 100.128.0.1 \
            locals.example notlocalhost.com [2606:4700::1111] [fec0::1]";
        for (hosts, is) in [(private, true), (public, false)] {
            for host in hosts.split_whitespace() {
                let url = web(&format!("http://{host}/x")).expect(host);
                assert_eq!(is_private(&url), is, "{host}");
            }
        }
        for bad in ["file:///etc/hosts", "javascript:alert(1)", "example.com", ""] {
            assert!(web(bad).is_none(), "{bad}");
        }
    }
}
