//! What the graphical front ends do. Every function blocks; call it off the
//! UI thread or the async runtime.

use super::*;
use crate::actions::{
    action_file_condition_matches, filtered_action_indexes, resolve_action, ResolvedAction,
    RunnableAction,
};
use crate::commands::open_url;
use crate::content::{
    display_path_for_user, erd_output, preview_targets_for_path, remote_branch_recent_commits,
};
use crate::create::{run_create_recipe, CreateValues};
use crate::git::{
    add_worktree_for_remote_with_progress, checkout_remote_branch_with_progress,
    remove_worktree_safely_with_progress, selectable_worktree_path_for_project,
};
use crate::github::{github_content_for_path, github_url_for_path};
use crate::metadata::{format_date_display, format_epoch_minutes};
use crate::model::{ActionDefinition, ActionKind, BranchSelectBehavior, CreateDefinition};
use crate::search::{
    entry_match_context, filter_and_sort_visible, highlight_mask, parse_query_tokens,
    visible_entry_count, ResultSortContext,
};
use crate::tags::save_tags_for_path;
use crate::usage::record_access;
use ratatui::style::{Color, Modifier, Style};
use std::{path::Path, process::Stdio};

const TREE_MAX_LINES: usize = 200;

impl Engine {
    /// The rows that match `query`, in `sort` order.
    pub fn results(&self, query: &str, sort: SortMode, remotes: bool) -> Results {
        let store = self.store();
        let filtered = filter_and_sort_visible(
            &store.entries,
            query,
            sort,
            &store.meta,
            &store.tags,
            ResultSortContext {
                show_remote_branches: remotes,
                sort_settings: &store.sort_settings,
                // A graphical front end has no working directory to pin.
                current_project_path: None,
            },
        );
        let tokens = parse_query_tokens(query);
        let text_tokens = tokens
            .folder
            .iter()
            .chain(tokens.any.iter())
            .map(String::as_str)
            .collect::<Vec<_>>();
        let rows = filtered
            .iter()
            .map(|&index| {
                let entry = &store.entries[index];
                let tags = store
                    .tags
                    .get(&entry.metadata_path)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let date = match sort {
                    SortMode::AccessedDesc | SortMode::Recents => store
                        .meta
                        .get(&entry.metadata_path)
                        .and_then(|meta| match sort {
                            SortMode::AccessedDesc => meta.accessed_epoch,
                            _ => meta.recent_epoch(),
                        })
                        .map(format_epoch_minutes),
                    _ => store.dates.get(&entry.metadata_path).cloned(),
                }
                .filter(|date| date != DATE_PLACEHOLDER)
                .map(|date| format_date_display(&date).trim().to_string());
                ResultRow {
                    id: entry.id.clone(),
                    kind: entry_kind(entry),
                    display: text_runs(
                        &entry.display,
                        &highlight_mask(&entry.display, &text_tokens),
                    ),
                    context: entry
                        .context
                        .clone()
                        .or_else(|| entry_match_context(entry, tags, &tokens)),
                    tags: tags
                        .iter()
                        .map(|tag| TagView {
                            name: tag.clone(),
                            matched: tokens
                                .tags
                                .iter()
                                .any(|token| gator::fuzzy_match(token, tag)),
                        })
                        .collect(),
                    date,
                    metadata_path: entry.metadata_path.clone(),
                }
            })
            .collect();
        Results {
            rows,
            total: visible_entry_count(&store.entries, remotes),
            remote: RemoteView {
                message: store.remote.message.clone(),
                fetching: store.remote.fetching,
                error: store.remote.error,
            },
        }
    }

    pub fn preview(&self, entry: &NavigateEntry) -> Preview {
        match &entry.kind {
            NavigateEntryKind::RemoteBranch {
                remote_branch,
                bare_path,
                ..
            } => Preview::Remote(RemotePreview {
                remote_branch: remote_branch.clone(),
                target_display: display_path_for_user(&entry.selection_path),
                target_path: entry.selection_path.clone(),
                recent_commits: remote_branch_recent_commits(bare_path, remote_branch)
                    .map(|output| output.lines().map(str::to_string).collect()),
            }),
            NavigateEntryKind::Project | NavigateEntryKind::Worktree { .. } => {
                let path = entry.preview_root_path.clone();
                let targets = preview_targets_for_path(
                    &path,
                    self.settings().preview.shorten_worktree_tab_labels,
                );
                Preview::Local(LocalPreview {
                    selected_repo_is_bare: targets.selected_repo_is_bare,
                    tabs: targets
                        .tabs
                        .into_iter()
                        .map(|target| PreviewTabView {
                            path: target.path,
                            label: target.label,
                        })
                        .collect(),
                    preferred_path: entry.preferred_preview_path.clone(),
                    root_path: path,
                })
            }
        }
    }

    /// Indexes into the configured actions that the picker shows for `path`.
    pub fn visible_actions(&self, path: &str, query: &str) -> Vec<usize> {
        visible_actions(&self.settings().actions, path, query, false)
    }

    /// Resolve a configured action for `path`, or say why it cannot run.
    pub fn runnable_action(
        &self,
        action: &ActionRef,
        path: &str,
    ) -> Result<RunnableAction, String> {
        let settings = self.settings();
        let items = &settings.actions.items;
        let action = match action {
            ActionRef::Index { index } => items.get(*index),
            ActionRef::Id { id } => items
                .iter()
                .find(|action| action.id.as_deref() == Some(id.as_str())),
        }
        .ok_or("Unknown action")?;
        resolve_runnable(action, path)
    }

    /// Record that an action ran on `path`, for the usage-based sort modes.
    pub fn record_run(&self, path: &str) -> Result<(), String> {
        record_access(path).map_err(|error| format!("Failed to record access: {error}"))?;
        self.reload_access_history()
    }

    /// Create a worktree for (or check out) a remote branch, as `behavior`
    /// said when the user chose it. Returns the checkout path.
    pub fn select_branch(
        self: &Arc<Self>,
        entry: &NavigateEntry,
        behavior: BranchSelectBehavior,
        progress: &mut dyn FnMut(String),
    ) -> Result<String, String> {
        let NavigateEntryKind::RemoteBranch {
            remote_branch,
            bare_path,
            container_path,
            ..
        } = &entry.kind
        else {
            return Err("Not a remote branch".to_string());
        };
        let bare = Path::new(bare_path);
        let path = match behavior {
            BranchSelectBehavior::Worktree => add_worktree_for_remote_with_progress(
                bare,
                Path::new(container_path),
                remote_branch,
                progress,
            ),
            BranchSelectBehavior::Checkout => {
                checkout_remote_branch_with_progress(bare, remote_branch, progress)
            }
        }?;
        self.reload()?;
        Ok(path)
    }

    pub fn delete_worktree(
        &self,
        entry: &NavigateEntry,
        progress: &mut dyn FnMut(String),
    ) -> Result<String, String> {
        if !matches!(entry.kind, NavigateEntryKind::Worktree { .. }) {
            return Err("Only worktree results can be deleted".to_string());
        }
        let path =
            remove_worktree_safely_with_progress(Path::new(&entry.selection_path), progress)?;
        self.remove_entries_at(&path);
        Ok(path)
    }

    /// Run a create recipe with values that `validate_create_values` returned.
    pub fn create(
        self: &Arc<Self>,
        item: &CreateDefinition,
        path: Option<&str>,
        values: &CreateValues,
        progress: &mut dyn FnMut(String),
    ) -> Result<String, String> {
        let path = run_create_recipe(item, path, values, progress)?;
        self.reload()?;
        Ok(path)
    }

    pub fn save_tags(&self, path: String, tags: Vec<String>) -> Result<(), String> {
        save_tags_for_path(&path, &tags)
            .map_err(|error| format!("Failed to save tags: {error}"))?;
        self.set_tags(path, tags);
        Ok(())
    }
}

/// Indexes into `actions` that the picker shows for `path`. A front end that
/// cannot take the user to a folder leaves out the `navigate` actions.
pub fn visible_actions(
    actions: &ActionSettings,
    path: &str,
    query: &str,
    can_navigate: bool,
) -> Vec<usize> {
    filtered_action_indexes(&actions.items, actions.picker.as_deref(), query, Some(path))
        .into_iter()
        .filter(|&index| can_navigate || !matches!(actions.items[index].kind, ActionKind::Navigate))
        .collect()
}

/// Resolve `action` for `path`, or say why it cannot run.
pub fn resolve_runnable(action: &ActionDefinition, path: &str) -> Result<RunnableAction, String> {
    if !action_file_condition_matches(action, Some(path)) {
        return Err(format!(
            "Action {:?} is unavailable because its file condition is not met",
            action.label
        ));
    }
    match resolve_action(action, Some(path)) {
        None => Err(format!(
            "Action {:?} requires target metadata that is unavailable",
            action.label
        )),
        Some(ResolvedAction::Navigate(_)) => Err(format!(
            "Action {:?} changes the shell directory; this app has no shell",
            action.label
        )),
        Some(ResolvedAction::Run(runnable)) => Ok(runnable),
    }
}

/// The path that actions and create recipes run on, as in the terminal UI:
/// the focused preview tab, else the default worktree of a project, else the
/// result path.
pub fn target_path(entry: &NavigateEntry, tab: Option<String>) -> String {
    if let Some(tab) = tab {
        return tab;
    }
    match entry.kind {
        NavigateEntryKind::Project => {
            selectable_worktree_path_for_project(Path::new(&entry.selection_path))
                .unwrap_or_else(|| entry.selection_path.clone())
        }
        NavigateEntryKind::Worktree { .. } | NavigateEntryKind::RemoteBranch { .. } => {
            entry.selection_path.clone()
        }
    }
}

pub fn tree_view(path: &str) -> TreeView {
    let dir = Path::new(path);
    let is_dir = dir.is_dir();
    TreeView {
        display_path: display_path_for_user(path),
        is_dir,
        lines: is_dir
            .then(|| erd_output(dir))
            .flatten()
            .map(|output| tree_lines(&output, TREE_MAX_LINES)),
    }
}

/// `None` when the path has neither a GitHub remote nor a README.
pub fn github_page(path: &str) -> Option<GithubPage> {
    let content = github_content_for_path(path)?;
    (content.summary.is_some() || content.readme.is_some()).then(|| GithubPage {
        summary: content.summary,
        readme: content.readme,
        url: github_url_for_path(Path::new(path)),
    })
}

/// Run without a terminal: stdin is closed, output is captured.
pub fn run_captured(runnable: RunnableAction) -> Result<String, String> {
    match runnable {
        RunnableAction::OpenUrl(url) => open_url(&url).map(|()| String::new()),
        RunnableAction::Command {
            command,
            args,
            current_dir,
        } => {
            let mut cmd = std::process::Command::new(&command);
            cmd.args(&args).stdin(Stdio::null());
            if let Some(dir) = current_dir {
                cmd.current_dir(dir);
            }
            let output = cmd
                .output()
                .map_err(|error| format!("Failed to run {command}: {error}"))?;
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if output.status.success() {
                Ok(stdout)
            } else {
                Err(format!(
                    "{command} exited with {}{}",
                    output.status,
                    if stderr.is_empty() {
                        String::new()
                    } else {
                        format!(": {stderr}")
                    }
                ))
            }
        }
    }
}

fn entry_kind(entry: &NavigateEntry) -> EntryKind {
    match entry.kind {
        NavigateEntryKind::Project => EntryKind::Project,
        NavigateEntryKind::Worktree { .. } => EntryKind::Worktree,
        NavigateEntryKind::RemoteBranch { .. } => EntryKind::RemoteBranch,
    }
}

fn text_runs(value: &str, mask: &[bool]) -> Vec<TextRun> {
    let mut runs: Vec<TextRun> = Vec::new();
    for (index, ch) in value.chars().enumerate() {
        let hit = mask.get(index).copied().unwrap_or(false);
        match runs.last_mut() {
            Some(run) if run.hit == hit => run.text.push(ch),
            _ => runs.push(TextRun {
                text: ch.to_string(),
                hit,
            }),
        }
    }
    runs
}

/// Parse ANSI output (from `erd --color force`) into styled lines.
pub fn tree_lines(output: &str, max_lines: usize) -> Vec<Vec<StyledSegment>> {
    gator::text::lines_from_ansi_output(output, Style::default(), max_lines)
        .into_iter()
        .map(|line| {
            line.spans
                .into_iter()
                .filter(|span| !span.content.is_empty())
                .map(|span| StyledSegment {
                    text: span.content.into_owned(),
                    color: span.style.fg.and_then(css_color),
                    bold: span.style.add_modifier.contains(Modifier::BOLD),
                })
                .collect()
        })
        .collect()
}

/// The 16 named ANSI colors map to `--ansi-*` variables so the theme decides them.
fn css_color(color: Color) -> Option<String> {
    let named = |name: &str| Some(format!("var(--ansi-{name})"));
    match color {
        Color::Reset => None,
        Color::Black => named("black"),
        Color::Red => named("red"),
        Color::Green => named("green"),
        Color::Yellow => named("yellow"),
        Color::Blue => named("blue"),
        Color::Magenta => named("magenta"),
        Color::Cyan => named("cyan"),
        Color::Gray => named("white"),
        Color::DarkGray => named("bright-black"),
        Color::LightRed => named("bright-red"),
        Color::LightGreen => named("bright-green"),
        Color::LightYellow => named("bright-yellow"),
        Color::LightBlue => named("bright-blue"),
        Color::LightMagenta => named("bright-magenta"),
        Color::LightCyan => named("bright-cyan"),
        Color::White => named("bright-white"),
        Color::Rgb(red, green, blue) => Some(format!("#{red:02x}{green:02x}{blue:02x}")),
        Color::Indexed(index) => Some(indexed_color(index)),
    }
}

/// xterm 256-color palette for indexes past the 16 named colors.
fn indexed_color(index: u8) -> String {
    const NAMED: [&str; 16] = [
        "black",
        "red",
        "green",
        "yellow",
        "blue",
        "magenta",
        "cyan",
        "white",
        "bright-black",
        "bright-red",
        "bright-green",
        "bright-yellow",
        "bright-blue",
        "bright-magenta",
        "bright-cyan",
        "bright-white",
    ];
    match index {
        0..=15 => format!("var(--ansi-{})", NAMED[usize::from(index)]),
        16..=231 => {
            let cube = index - 16;
            let level = |value: u8| if value == 0 { 0 } else { 55 + value * 40 };
            format!(
                "#{:02x}{:02x}{:02x}",
                level(cube / 36),
                level((cube / 6) % 6),
                level(cube % 6)
            )
        }
        232..=255 => {
            let gray = 8 + (index - 232) * 10;
            format!("#{gray:02x}{gray:02x}{gray:02x}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::indexed_color;

    #[test]
    fn xterm_palette_covers_cube_and_grays() {
        assert_eq!(indexed_color(16), "#000000");
        assert_eq!(indexed_color(231), "#ffffff");
        assert_eq!(indexed_color(232), "#080808");
        assert_eq!(indexed_color(1), "var(--ansi-red)");
    }
}
