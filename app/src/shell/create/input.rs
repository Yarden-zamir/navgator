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
    /// Matching input kinds, most specific first.
    pub kinds: Vec<InputKind>,
    /// Short badge label shown next to the input when something specific was
    /// recognized.
    pub badge: Option<&'static str>,
    /// Whether the input is a strong signal that should override the default
    /// creator when the default doesn't accept `kinds[0]`.
    pub strong: bool,
}

/// Classify what the user typed or pasted into the create sheet's smart field.
pub fn classify(raw: &str) -> Detected {
    let text = raw.trim();
    if text.is_empty() {
        return Detected {
            kinds: Vec::new(),
            badge: None,
            strong: false,
        };
    }

    // Pull request / issue URLs (GitHub / GitLab style).
    if is_url(text) {
        let lower = text.to_ascii_lowercase();
        if is_pull_url(&lower) {
            return Detected {
                kinds: vec![InputKind::Pull, InputKind::Url, InputKind::Repo],
                badge: Some("Pull request"),
                strong: true,
            };
        }
        if is_issue_url(&lower) {
            return Detected {
                kinds: vec![InputKind::Issue, InputKind::Url, InputKind::Repo],
                badge: Some("Issue"),
                strong: true,
            };
        }
        if looks_like_repo_url(&lower) {
            return Detected {
                kinds: vec![InputKind::Repo, InputKind::Url],
                badge: Some("Repo URL"),
                strong: true,
            };
        }
        return Detected {
            kinds: vec![InputKind::Url],
            badge: Some("URL"),
            strong: true,
        };
    }

    // SSH git URL (`git@github.com:owner/repo.git`).
    if text.starts_with("git@") && text.contains(':') {
        return Detected {
            kinds: vec![InputKind::Repo, InputKind::Url],
            badge: Some("Git SSH"),
            strong: true,
        };
    }

    // Pull request or issue number (`#12`).
    if let Some(rest) = text.strip_prefix('#') {
        if !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_digit()) {
            return Detected {
                kinds: vec![InputKind::Pull, InputKind::Issue],
                badge: Some("PR / Issue"),
                strong: true,
            };
        }
    }

    // Contains a slash: either `owner/repo` or a branch like `feat/tides`.
    if let Some((first, rest)) = text.split_once('/') {
        if !text.contains(char::is_whitespace) && !first.is_empty() && !rest.is_empty() {
            let is_two_part = !rest.contains('/');
            let clean = |part: &str| {
                !part.is_empty()
                    && !part.starts_with('.')
                    && part
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || "-_.".contains(ch))
            };
            let is_branch_prefix = BRANCH_PREFIXES
                .iter()
                .any(|prefix| prefix.eq_ignore_ascii_case(first));
            if is_two_part && !is_branch_prefix && clean(first) && clean(rest) {
                return Detected {
                    kinds: vec![InputKind::Repo, InputKind::Branch],
                    badge: Some("owner/repo"),
                    strong: true,
                };
            }
            return Detected {
                kinds: vec![InputKind::Branch],
                badge: Some("Branch"),
                strong: true,
            };
        }
    }

    // Plain single-segment name or branch.
    Detected {
        kinds: vec![InputKind::Name, InputKind::Branch],
        badge: None,
        strong: false,
    }
}

fn is_url(text: &str) -> bool {
    text.starts_with("https://")
        || text.starts_with("http://")
        || text.starts_with("ssh://")
        || text.starts_with("git://")
}

fn is_pull_url(lower: &str) -> bool {
    lower.contains("/pull/") || lower.contains("/pulls/") || lower.contains("/merge_requests/")
}

fn is_issue_url(lower: &str) -> bool {
    lower.contains("/issues/")
}

fn looks_like_repo_url(lower: &str) -> bool {
    if lower.ends_with(".git") {
        return true;
    }
    let Some((_, after)) = lower.split_once("://") else {
        return false;
    };
    let mut parts = after.split('/').filter(|part| !part.is_empty());
    let (Some(host), Some(_owner), Some(_repo)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    host.contains("github")
        || host.contains("gitlab")
        || host.contains("bitbucket")
        || host.contains("codeberg")
        || host.contains("sr.ht")
}

/// The field of a creator that receives the smart input's text.
pub fn primary_field_index(creator: &Action, detected: &Detected) -> Option<usize> {
    // Prefer a text/pick/folder field whose `takes` matches the detected input.
    for kind in &detected.kinds {
        if let Some(at) = creator
            .fields
            .iter()
            .position(|field| is_text_field(field) && field.takes.contains(kind))
        {
            return Some(at);
        }
    }
    // Otherwise the first required text/pick/folder field, or the first one.
    creator
        .fields
        .iter()
        .position(|field| is_text_field(field) && field.required)
        .or_else(|| creator.fields.iter().position(is_text_field))
}

fn is_text_field(field: &Field) -> bool {
    matches!(
        field.kind,
        FieldKind::Text | FieldKind::Pick | FieldKind::Folder
    )
}

/// Choose the best creator index for `detected`, given `creators` sorted best-first.
pub fn pick_creator(creators: &[Action], detected: &Detected) -> usize {
    if creators.is_empty() || detected.kinds.is_empty() {
        return 0;
    }
    let accepts_any = |creator: &Action, kinds: &[InputKind]| {
        creator
            .fields
            .iter()
            .any(|field| kinds.iter().any(|kind| field.takes.contains(kind)))
    };
    let accepts = |creator: &Action, kind: InputKind| {
        creator
            .fields
            .iter()
            .any(|field| field.takes.contains(&kind))
    };

    if !detected.strong {
        // Ambiguous plain text: keep the default creator if it accepts any
        // matching kind or declares no `takes` hints.
        let default_has_hints = creators[0]
            .fields
            .iter()
            .any(|field| !field.takes.is_empty());
        if !default_has_hints || accepts_any(&creators[0], &detected.kinds) {
            return 0;
        }
    }

    for &kind in &detected.kinds {
        if let Some(at) = creators.iter().position(|creator| accepts(creator, kind)) {
            return at;
        }
    }
    0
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
        assert_eq!(
            classify("https://github.com/acorn/tidepool/pull/12").kinds[0],
            InputKind::Pull
        );
        assert_eq!(
            classify("https://github.com/acorn/tidepool/issues/7").kinds[0],
            InputKind::Issue
        );
        assert_eq!(
            classify("https://github.com/acorn/tidepool").kinds[0],
            InputKind::Repo
        );
        assert_eq!(
            classify("git@github.com:acorn/tidepool.git").kinds[0],
            InputKind::Repo
        );
        assert_eq!(classify("#42").kinds, [InputKind::Pull, InputKind::Issue]);
        assert_eq!(
            classify("acorn/tidepool").kinds,
            [InputKind::Repo, InputKind::Branch]
        );
        assert_eq!(classify("feat/dusk").kinds, [InputKind::Branch]);
        assert_eq!(classify("fix/leak").kinds, [InputKind::Branch]);
        assert_eq!(
            classify("lantern").kinds,
            [InputKind::Name, InputKind::Branch]
        );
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
        assert_eq!(pick_creator(&creators, &classify("lamp")), 0);
        // Branch stays on worktree.
        assert_eq!(pick_creator(&creators, &classify("feat/dusk")), 0);
        // PR stays on worktree.
        assert_eq!(pick_creator(&creators, &classify("#12")), 0);
        // GitHub URL switches to clone.
        assert_eq!(
            pick_creator(&creators, &classify("https://github.com/acorn/tidepool")),
            2
        );
        // owner/name switches to clone.
        assert_eq!(pick_creator(&creators, &classify("acorn/tidepool")), 2);
    }
}
