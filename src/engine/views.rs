//! What the graphical front ends show: rows, previews and run results. Each
//! type derives its TypeScript twin for the web UI.

use crate::github::GithubRepoSummary;
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Results {
    pub rows: Vec<ResultRow>,
    /// Entries that could show with the current remote toggle, before the query.
    pub total: usize,
    pub remote: RemoteView,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RemoteView {
    pub message: Option<String>,
    pub fetching: bool,
    pub error: bool,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResultRow {
    pub id: String,
    pub kind: EntryKind,
    /// The display text split into runs that match the query or not.
    pub display: Vec<TextRun>,
    pub context: Option<String>,
    pub tags: Vec<TagView>,
    pub date: Option<String>,
    pub metadata_path: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum EntryKind {
    Project,
    Worktree,
    RemoteBranch,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TextRun {
    pub text: String,
    pub hit: bool,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct TagView {
    pub name: String,
    pub matched: bool,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Preview {
    Local(LocalPreview),
    Remote(RemotePreview),
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LocalPreview {
    pub root_path: String,
    pub selected_repo_is_bare: bool,
    pub tabs: Vec<PreviewTabView>,
    /// The tab to select first: the worktree of a worktree result.
    pub preferred_path: Option<String>,
}

#[derive(Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PreviewTabView {
    pub path: String,
    pub label: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RemotePreview {
    pub remote_branch: String,
    pub target_path: String,
    pub target_display: String,
    pub recent_commits: Option<Vec<String>>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TreeView {
    pub display_path: String,
    pub is_dir: bool,
    /// `None` when `erd` is not installed or fails.
    pub lines: Option<Vec<Vec<StyledSegment>>>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    /// Set when the command still runs after the wait limit.
    pub still_running: bool,
    pub output: Option<String>,
}

/// Picker rows name an action by index; configured keybindings name it by id.
#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "by", rename_all = "kebab-case")]
pub enum ActionRef {
    Index { index: usize },
    Id { id: String },
}

/// The GitHub page of a repo: `gh` facts, the README text and the web URL.
pub struct GithubPage {
    pub summary: Option<GithubRepoSummary>,
    /// README Markdown.
    pub readme: Option<String>,
    /// The `https://github.com/owner/repo` page of the `origin` remote.
    pub url: Option<String>,
}

/// One run of text with the color that `erd` gave it.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct StyledSegment {
    pub text: String,
    /// A CSS color value, or `None` for the default text color.
    pub color: Option<String>,
    pub bold: bool,
}
