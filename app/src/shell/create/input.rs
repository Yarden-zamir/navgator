//! Smart input classification for the create sheet.
//!
//! Recognizes what the user typed or pasted (a plain name, `owner/name`, a
//! GitHub or Git URL, a pull request or issue URL or `#12`, a branch) and
//! matches it against the `takes` hints that creators declare on their fields.

use navgator_core::plugin::{Action, Field, FieldKind, InputKind};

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detected {
    /// What the text can be, most specific first.
    kinds: Vec<InputKind>,
    /// Its name, when it is something specific. That is a strong signal, which
    /// can take another creator than the default one.
    pub badge: Option<&'static str>,
}

/// Classify what the user typed or pasted into the first field.
pub fn classify(text: &str) -> Detected {
    use InputKind::{Branch, Issue, Name, Pull, Repo, Url};
    let text = text.trim();
    let is = |badge, kinds: &[InputKind]| Detected { kinds: kinds.to_vec(), badge: Some(badge) };
    if let Some(("http" | "https" | "ssh" | "git", rest)) = text.split_once("://") {
        let rest = rest.to_ascii_lowercase();
        let has = |parts: &[&str]| parts.iter().any(|part| rest.contains(part));
        return if has(&["/pull/", "/pulls/", "/merge_requests/"]) {
            is("Pull request", &[Pull, Url, Repo])
        } else if has(&["/issues/"]) {
            is("Issue", &[Issue, Url, Repo])
        } else if is_repo(&rest) {
            is("Repo URL", &[Repo, Url])
        } else {
            is("URL", &[Url])
        };
    }
    if text.starts_with("git@") && text.contains(':') {
        return is("Git SSH", &[Repo, Url]);
    }
    let number = text.strip_prefix('#').unwrap_or_default();
    if !number.is_empty() && number.chars().all(|ch| ch.is_ascii_digit()) {
        return is("PR / Issue", &[Pull, Issue]);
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
                is("owner/repo", &[Repo, Branch])
            } else {
                is("Branch", &[Branch])
            };
        }
    }
    let kinds = if text.is_empty() { Vec::new() } else { vec![Name, Branch] };
    Detected { kinds, badge: None }
}

/// An address without its scheme, in small letters: `github.com/owner/name`.
fn is_repo(address: &str) -> bool {
    let parts = address.split('/').filter(|part| !part.is_empty()).collect::<Vec<_>>();
    let forges = ["github", "gitlab", "bitbucket", "codeberg", "sr.ht"];
    address.ends_with(".git")
        || (parts.len() > 2 && forges.iter().any(|forge| parts[0].contains(forge)))
}

fn takes(creator: &Action, kind: InputKind) -> bool {
    creator.fields.iter().any(|field| field.takes.contains(&kind))
}

/// The field of a creator that gets the text: the one that takes what it is,
/// else the first that is required, else the first.
pub fn first_field(creator: &Action, detected: &Detected) -> Option<usize> {
    let find = |fits: &dyn Fn(&Field) -> bool| {
        let types = |kind: &FieldKind| {
            matches!(kind, FieldKind::Text | FieldKind::Pick | FieldKind::Folder)
        };
        creator.fields.iter().position(|field| types(&field.kind) && fits(field))
    };
    let mut kinds = detected.kinds.iter();
    let takes = kinds.find_map(|kind| find(&|field| field.takes.contains(kind)));
    takes.or_else(|| find(&|field| field.required)).or_else(|| find(&|_| true))
}

/// The creator that fits best. They come best first.
pub fn best_kind(creators: &[Action], detected: &Detected) -> usize {
    let kinds = &detected.kinds;
    let hints = creators[0].fields.iter().any(|field| !field.takes.is_empty());
    let fits = !hints || kinds.iter().any(|&kind| takes(&creators[0], kind));
    if detected.badge.is_none() && fits {
        return 0;
    }
    let find = |&kind| creators.iter().position(|creator| takes(creator, kind));
    kinds.iter().find_map(find).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn creator(id: &str, takes: Vec<InputKind>) -> Action {
        Action {
            fields: vec![Field {
                id: "main".to_string(),
                label: "Main".to_string(),
                required: true,
                takes,
                ..Field::default()
            }],
            ..Action::new(id, id, "")
        }
    }

    #[test]
    fn classifies_common_inputs() {
        assert_eq!(classify("https://github.com/acorn/tidepool/pull/12").kinds[0], InputKind::Pull);
        assert_eq!(
            classify("https://github.com/acorn/tidepool/issues/7").kinds[0],
            InputKind::Issue
        );
        assert_eq!(classify("https://github.com/acorn/tidepool").kinds[0], InputKind::Repo);
        assert_eq!(classify("git@github.com:acorn/tidepool.git").kinds[0], InputKind::Repo);
        assert_eq!(classify("#42").kinds, [InputKind::Pull, InputKind::Issue]);
        assert_eq!(classify("acorn/tidepool").kinds, [InputKind::Repo, InputKind::Branch]);
        assert_eq!(classify("feat/dusk").kinds, [InputKind::Branch]);
        assert_eq!(classify("fix/leak").kinds, [InputKind::Branch]);
        assert_eq!(classify("lantern").kinds, [InputKind::Name, InputKind::Branch]);
    }

    #[test]
    fn picks_best_creator_without_hardcoded_names() {
        let creators = vec![
            creator("worktree", vec![InputKind::Branch, InputKind::Pull]),
            creator("new", vec![InputKind::Name]),
            creator("clone", vec![InputKind::Repo, InputKind::Url]),
            Action::new("scratch", "Scratch", ""),
        ];
        // Plain word keeps default (worktree accepts Branch).
        assert_eq!(best_kind(&creators, &classify("lamp")), 0);
        // Branch stays on worktree.
        assert_eq!(best_kind(&creators, &classify("feat/dusk")), 0);
        // PR stays on worktree.
        assert_eq!(best_kind(&creators, &classify("#12")), 0);
        // GitHub URL switches to clone.
        assert_eq!(best_kind(&creators, &classify("https://github.com/acorn/tidepool")), 2);
        // owner/name switches to clone.
        assert_eq!(best_kind(&creators, &classify("acorn/tidepool")), 2);
    }
}
