//! Addresses of websites, as people write them.

/// Hosts whose pages are no website of a project: its code, its packages.
const NO_WEBSITE: [&str; 9] = [
    "github.com",
    "www.github.com",
    "gitlab.com",
    "bitbucket.org",
    "npmjs.com",
    "www.npmjs.com",
    "crates.io",
    "pypi.org",
    "hub.docker.com",
];

/// A full address, or `None` when the text is no public website.
/// `example.com/docs` becomes `https://example.com/docs`.
pub fn website(text: &str) -> Option<String> {
    let text = text.trim();
    let (scheme, rest) = match text.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => ("https".to_string(), text),
    };
    if !matches!(scheme.as_str(), "http" | "https") {
        return None;
    }
    let host = host(rest);
    let name = host.split(':').next().unwrap_or_default();
    let fine = |ch: char| ch.is_alphanumeric() || matches!(ch, '-' | '.' | '_');
    let public = name.contains('.')
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..")
        && name.chars().all(fine)
        // `1.0` and `10.0.0.1` are no names.
        && name.rsplit('.').next().is_some_and(|end| end.chars().any(char::is_alphabetic));
    if !public || text.contains(char::is_whitespace) {
        return None;
    }
    let known = NO_WEBSITE.iter().any(|no| name.eq_ignore_ascii_case(no));
    (!known).then(|| format!("{scheme}://{rest}"))
}

/// The host and port of an address, with or without a scheme.
pub fn host(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_public_website_counts() {
        let good = [
            ("https://tides.example.com", "https://tides.example.com"),
            (" tides.example.com/map ", "https://tides.example.com/map"),
            ("HTTP://example.com", "http://example.com"),
            ("https://ada.github.io/reef", "https://ada.github.io/reef"),
        ];
        for (text, url) in good {
            assert_eq!(website(text).as_deref(), Some(url));
        }
        let bad = [
            "",
            ".",
            "/app",
            "./",
            "localhost:3000",
            "http://10.0.0.1/admin",
            "https://user@example.com",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "https://github.com/acorn/tidepool#readme",
            "see example.com",
            "..",
        ];
        for text in bad {
            assert_eq!(website(text), None, "{text}");
        }
    }
}
