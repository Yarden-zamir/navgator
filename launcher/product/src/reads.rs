//! What a text is that the user typed or pasted: a plain name, `owner/name`, the
//! address of a repo, a pull request, an issue or `#12`, or a branch.

use navgator_core::plugin::Reading;

/// The words that a field of a creator can take, besides those of the engine.
pub mod takes {
    /// A branch name (`feat/tides`, `main`).
    pub const BRANCH: &str = "branch";
    /// A repo address (`owner/name`, `https://github.com/owner/name`, `git@...`).
    pub const REPO: &str = "repo";
    /// A pull request reference (`#12`, `.../pull/12`).
    pub const PULL: &str = "pull";
    /// An issue reference (`#12`, `.../issues/12`).
    pub const ISSUE: &str = "issue";
}

/// Common branch prefixes that should be treated as a branch (`feat/x`)
/// rather than a GitHub `owner/repo`.
const BRANCH_PREFIXES: &[&str] = &[
    "feat",
    "feature",
    "fix",
    "bugfix",
    "bug",
    "hotfix",
    "chore",
    "docs",
    "doc",
    "refactor",
    "test",
    "tests",
    "ci",
    "build",
    "perf",
    "style",
    "release",
    "wip",
    "revert",
    "origin",
    "upstream",
    "dependabot",
    "renovate",
    "codex",
    "claude",
];

/// See [`navgator_core::plugin::Plugin::reads`].
pub fn reads(text: &str) -> Reading {
    use takes::{BRANCH, ISSUE, PULL, REPO};
    let (name, url) = (Reading::NAME, Reading::URL);
    let text = text.trim();
    let is = |what, kinds: &[&str]| Reading::new(Some(what), kinds);
    if let Some(("http" | "https" | "ssh" | "git", rest)) = text.split_once("://") {
        let (whole, rest) = (text.to_ascii_lowercase(), rest.to_ascii_lowercase());
        let has = |parts: &[&str]| parts.iter().any(|part| whole.contains(part));
        return if has(&["/pull/", "/pulls/", "/merge_requests/"]) {
            is("Pull request", &[PULL, url, REPO])
        } else if has(&["/issues/"]) {
            is("Issue", &[ISSUE, url, REPO])
        } else if is_repo(&rest) {
            is("Repo URL", &[REPO, url])
        } else {
            is("URL", &[url])
        };
    }
    if text.starts_with("git@") && text.contains(':') {
        return is("Git SSH", &[REPO, url]);
    }
    let number = text.strip_prefix('#').unwrap_or_default();
    if !number.is_empty() && number.chars().all(|ch| ch.is_ascii_digit()) {
        return is("PR / Issue", &[PULL, ISSUE]);
    }
    // Either `owner/repo` or a branch like `feat/tides`.
    if let Some((first, rest)) = text.split_once('/') {
        if !text.contains(char::is_whitespace) && !first.is_empty() && !rest.is_empty() {
            let clean = |part: &str| {
                let fits = |ch: char| ch.is_ascii_alphanumeric() || "-_.".contains(ch);
                !part.starts_with('.') && part.chars().all(fits)
            };
            let branch = BRANCH_PREFIXES.iter().any(|prefix| prefix.eq_ignore_ascii_case(first));
            return if !branch && clean(first) && clean(rest) {
                is("owner/repo", &[REPO, BRANCH])
            } else {
                is("Branch", &[BRANCH])
            };
        }
    }
    match text {
        "" => Reading::default(),
        _ => Reading::new(None, &[name, BRANCH]),
    }
}

/// An address without its scheme, in small letters: `github.com/owner/name`.
fn is_repo(address: &str) -> bool {
    let parts = address.split('/').filter(|part| !part.is_empty()).collect::<Vec<_>>();
    let forges = ["github", "gitlab", "bitbucket", "codeberg", "sr.ht"];
    address.ends_with(".git")
        || (parts.len() > 2 && forges.iter().any(|forge| parts[0].contains(forge)))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/forms.md#5
    #[test]
    fn a_text_is_what_it_looks_like() {
        use takes::{BRANCH, ISSUE, PULL, REPO};
        let (name, url) = (Reading::NAME, Reading::URL);
        for (text, kinds) in [
            ("https://github.com/acorn/tidepool/pull/12", &[PULL, url, REPO][..]),
            ("https://github.com/acorn/tidepool/issues/7", &[ISSUE, url, REPO]),
            ("https://github.com/acorn/tidepool", &[REPO, url]),
            ("https://pull/7", &[PULL, url, REPO]),
            ("https://issues/7", &[ISSUE, url, REPO]),
            ("https://acorn.dev/tidepool", &[url]),
            ("https://acorn.dev/tidepool.git", &[REPO, url]),
            ("git@github.com:acorn/tidepool.git", &[REPO, url]),
            ("#42", &[PULL, ISSUE]),
            ("acorn/tidepool", &[REPO, BRANCH]),
            ("feat/dusk", &[BRANCH]),
            ("acorn/tidepool/dusk", &[BRANCH]),
            ("lantern", &[name, BRANCH]),
            ("", &[]),
        ] {
            assert_eq!(reads(text).kinds, kinds, "{text}");
        }
    }
}
