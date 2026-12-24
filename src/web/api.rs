//! JSON API for the web UI. Every request and response type derives its
//! TypeScript twin into `web/ui/src/api/` (`cargo test` writes them).

use crate::content::{git_summary_for_path, GitSummary};
use crate::create::{
    initial_prompt_values, path_suggestions_for_input, refill_dependent_defaults,
    validate_create_values, PathSuggestion,
};
use crate::engine::{
    github_page, run_captured, target_path, tree_view, ActionRef, Engine, Preview, Results,
    RunResult, TreeView,
};
use crate::github::GithubRepoSummary;
use crate::model::keybindings::{BindingContext, BindingTarget, CoreAction};
use crate::model::{
    ActionKind, BranchSelectBehavior, CreatePromptKind, NavigateEntry, NavigateEntryKind, SortMode,
};
use crate::settings::{SettingsUpdate, SettingsView};
use crate::tags::collect_tag_suggestions;
use crate::web::progress::stream_progress;
use crate::web::render::markdown_to_html;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    Json,
};
use serde::{Deserialize, Serialize};
use std::{convert::Infallible, sync::Arc, time::Duration};
use tokio_stream::{wrappers::BroadcastStream, Stream, StreamExt};

type AppState = State<Arc<Engine>>;

/// An error the UI shows as it is.
pub struct ApiError {
    status: StatusCode,
    message: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ErrorBody {
    pub error: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ErrorBody {
                error: self.message,
            }),
        )
            .into_response()
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

/// Run blocking work (git, gh, the file system) off the async runtime.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work)
        .await
        .expect("navgator web blocking task panicked")
}

fn entry_or_404(app: &Engine, id: &str) -> Result<NavigateEntry, ApiError> {
    app.entry(id)
        .ok_or_else(|| ApiError::not_found(format!("No result with id {id:?}; it may be gone")))
}

// ---------------------------------------------------------------- bootstrap

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub version: String,
    pub keymap: Vec<KeyContext>,
    pub sort_modes: Vec<SortModeView>,
    pub default_sort: SortMode,
    pub remotes_by_default: bool,
    /// What selecting a remote branch does before the chosen action runs.
    pub branch_on_select: BranchOnSelect,
    pub actions: Vec<ActionView>,
    pub creates: Vec<CreateView>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct KeyContext {
    pub context: BindingContext,
    /// Contexts to search in order, starting with `context` itself.
    pub fallbacks: Vec<BindingContext>,
    pub bindings: Vec<KeyBinding>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct KeyBinding {
    /// Canonical chord, for example `ctrl+enter` or `shift+tab`.
    pub chord: String,
    /// Display label, for example `Ctrl+Enter`.
    pub label: String,
    pub target: KeyTarget,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum KeyTarget {
    Core { action: CoreAction },
    Configured { id: String },
    Disabled,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SortModeView {
    pub id: SortMode,
    pub label: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum BranchOnSelect {
    Worktree,
    Checkout,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ActionView {
    pub index: usize,
    pub id: Option<String>,
    pub label: String,
    pub icon: Option<String>,
    /// `navigate` actions hand a path to a shell; the web app cannot run them.
    pub navigate: bool,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CreateView {
    pub index: usize,
    pub label: String,
    pub icon: Option<String>,
    pub prompts: Vec<CreatePromptView>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CreatePromptView {
    pub name: String,
    pub label: String,
    pub path: bool,
    pub required: bool,
}

pub async fn bootstrap(State(app): AppState) -> Json<Bootstrap> {
    let settings = app.settings();
    let keymap = BindingContext::ORDERED
        .iter()
        .map(|&context| KeyContext {
            context,
            fallbacks: gator::keymap::BindingContext::fallback_contexts(context).to_vec(),
            bindings: settings
                .keymap
                .bindings_for_context(context)
                .iter()
                .map(|binding| KeyBinding {
                    chord: binding.chord.as_str(),
                    label: gator::keymap::format_chord_label(binding.chord),
                    target: match &binding.target {
                        BindingTarget::Core(action) => KeyTarget::Core { action: *action },
                        BindingTarget::Configured(id) => KeyTarget::Configured { id: id.clone() },
                        BindingTarget::Disabled => KeyTarget::Disabled,
                    },
                })
                .collect(),
        })
        .collect();
    Json(Bootstrap {
        version: env!("CARGO_PKG_VERSION").to_string(),
        keymap,
        sort_modes: SortMode::ALL
            .iter()
            .map(|&id| SortModeView {
                id,
                label: id.label().to_string(),
            })
            .collect(),
        default_sort: settings.default_sort,
        remotes_by_default: settings.remote.enabled_by_default,
        branch_on_select: match settings.branch.on_select {
            BranchSelectBehavior::Worktree => BranchOnSelect::Worktree,
            BranchSelectBehavior::Checkout => BranchOnSelect::Checkout,
        },
        actions: settings
            .actions
            .items
            .iter()
            .enumerate()
            .map(|(index, action)| ActionView {
                index,
                id: action.id.clone(),
                label: action.label.clone(),
                icon: action.icon.clone(),
                navigate: matches!(action.kind, ActionKind::Navigate),
            })
            .collect(),
        creates: settings
            .create
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| CreateView {
                index,
                label: item.label.clone(),
                icon: item.icon.clone(),
                prompts: item
                    .prompts
                    .iter()
                    .map(|prompt| CreatePromptView {
                        name: prompt.name.clone(),
                        label: prompt.label.clone(),
                        path: prompt.kind == CreatePromptKind::Path,
                        required: prompt.required,
                    })
                    .collect(),
            })
            .collect(),
    })
}

// ------------------------------------------------------------------ results

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResultsQuery {
    #[serde(default)]
    pub q: String,
    pub sort: SortMode,
    #[serde(default)]
    pub remotes: bool,
}

pub async fn results(State(app): AppState, Query(query): Query<ResultsQuery>) -> Json<Results> {
    Json(app.results(&query.q, query.sort, query.remotes))
}

/// Server-sent events: one `change` event per store update.
pub async fn events(State(app): AppState) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    // Browsers drop events with empty data, so each event carries a token.
    // A lagged receiver missed events; the refetch covers them as well.
    let stream = BroadcastStream::new(app.subscribe())
        .map(|_| Ok(Event::default().event("change").data("1")));
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RemotesRequest {
    pub entry_id: String,
}

pub async fn load_remotes(
    State(app): AppState,
    Json(request): Json<RemotesRequest>,
) -> Result<StatusCode, ApiError> {
    let entry = entry_or_404(&app, &request.entry_id)?;
    app.load_remote_branches(entry);
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ preview

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EntryQuery {
    pub entry: String,
}

pub async fn preview(State(app): AppState, Query(query): Query<EntryQuery>) -> ApiResult<Preview> {
    let entry = entry_or_404(&app, &query.entry)?;
    Ok(Json(blocking(move || app.preview(&entry)).await))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PathQuery {
    pub path: String,
}

pub async fn tree(Query(query): Query<PathQuery>) -> Json<TreeView> {
    Json(blocking(move || tree_view(&query.path)).await)
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GitQuery {
    pub path: String,
    pub selected_repo_is_bare: bool,
}

pub async fn git(Query(query): Query<GitQuery>) -> Json<Option<GitSummary>> {
    Json(blocking(move || git_summary_for_path(&query.path, query.selected_repo_is_bare)).await)
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GithubView {
    pub summary: Option<GithubRepoSummary>,
    /// README rendered to HTML. Raw HTML in the README is dropped.
    pub readme_html: Option<String>,
    /// The `https://github.com/owner/repo` page of the `origin` remote.
    pub url: Option<String>,
}

pub async fn github(Query(query): Query<PathQuery>) -> Json<Option<GithubView>> {
    Json(
        blocking(move || {
            github_page(&query.path).map(|page| GithubView {
                summary: page.summary,
                readme_html: page.readme.as_deref().map(markdown_to_html),
                url: page.url,
            })
        })
        .await,
    )
}

// ------------------------------------------------------------------ actions

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TargetQuery {
    pub entry: String,
    /// The preview tab path, when the preview or detail panel has focus.
    pub tab: Option<String>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Target {
    pub path: String,
}

pub async fn target(State(app): AppState, Query(query): Query<TargetQuery>) -> ApiResult<Target> {
    let entry = entry_or_404(&app, &query.entry)?;
    let path = blocking(move || target_path(&entry, query.tab)).await;
    Ok(Json(Target { path }))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ActionsQuery {
    pub path: String,
    #[serde(default)]
    pub q: String,
}

/// Indexes into `Bootstrap.actions` that the picker shows for `path`.
pub async fn actions(State(app): AppState, Query(query): Query<ActionsQuery>) -> Json<Vec<usize>> {
    Json(app.visible_actions(&query.path, &query.q))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunRequest {
    pub action: ActionRef,
    pub path: String,
}

/// How long a run request waits for its command. `t3-open-path` can take
/// up to 30 s when it starts T3, so the limit sits above that.
const RUN_WAIT: Duration = Duration::from_secs(45);

pub async fn run_action(
    State(app): AppState,
    Json(request): Json<RunRequest>,
) -> ApiResult<RunResult> {
    let action = app
        .runnable_action(&request.action, &request.path)
        .map_err(ApiError::bad_request)?;
    let handle = tokio::task::spawn_blocking(move || run_captured(action));
    let result = match tokio::time::timeout(RUN_WAIT, handle).await {
        Err(_elapsed) => RunResult {
            still_running: true,
            output: None,
        },
        Ok(joined) => {
            let output = joined
                .expect("navgator web action task panicked")
                .map_err(ApiError::internal)?;
            RunResult {
                still_running: false,
                output: Some(output).filter(|output| !output.is_empty()),
            }
        }
    };
    blocking(move || app.record_run(&request.path))
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(result))
}

// --------------------------------------------------- branches and worktrees

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EntryRequest {
    pub entry_id: String,
}

/// Create a worktree for (or check out) a remote branch. Streams progress;
/// `done` carries the checkout path.
pub async fn select_branch(
    State(app): AppState,
    Json(request): Json<EntryRequest>,
) -> Result<Response, ApiError> {
    let entry = entry_or_404(&app, &request.entry_id)?;
    if !matches!(entry.kind, NavigateEntryKind::RemoteBranch { .. }) {
        return Err(ApiError::bad_request("Not a remote branch"));
    }
    let behavior = app.settings().branch.on_select;
    Ok(stream_progress(move |progress| {
        app.select_branch(&entry, behavior, progress)
    }))
}

pub async fn delete_worktree(
    State(app): AppState,
    Json(request): Json<EntryRequest>,
) -> Result<Response, ApiError> {
    let entry = entry_or_404(&app, &request.entry_id)?;
    if !matches!(entry.kind, NavigateEntryKind::Worktree { .. }) {
        return Err(ApiError::bad_request(
            "Only worktree results can be deleted",
        ));
    }
    Ok(stream_progress(move |progress| {
        app.delete_worktree(&entry, progress)
    }))
}

// ------------------------------------------------------------------- create

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CreateValuesRequest {
    pub index: usize,
    pub path: Option<String>,
    /// Current values; omit them to get the initial defaults.
    pub values: Option<Vec<String>>,
    /// The values before the last edit, to tell defaults from typed text.
    #[serde(default)]
    pub previous: Option<Vec<String>>,
    #[serde(default)]
    pub active_prompt: usize,
}

pub async fn create_values(
    State(app): AppState,
    Json(request): Json<CreateValuesRequest>,
) -> ApiResult<Vec<String>> {
    let settings = app.settings();
    let item = settings
        .create
        .items
        .get(request.index)
        .ok_or_else(|| ApiError::bad_request("Unknown create recipe"))?;
    let path = request.path.as_deref();
    Ok(Json(match request.values {
        None => initial_prompt_values(item, path),
        Some(values) => refill_dependent_defaults(
            item,
            path,
            request.previous.as_deref().unwrap_or(&values),
            &values,
            request.active_prompt,
        ),
    }))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CompletionQuery {
    pub input: String,
}

pub async fn path_completions(Query(query): Query<CompletionQuery>) -> Json<Vec<PathSuggestion>> {
    Json(blocking(move || path_suggestions_for_input(&query.input)).await)
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CreateRunRequest {
    pub index: usize,
    pub path: Option<String>,
    pub values: Vec<String>,
}

/// Validate, then run the recipe shell. A missing value answers 422 with a
/// `MissingCreateValue`; otherwise the response streams progress.
pub async fn run_create(
    State(app): AppState,
    Json(request): Json<CreateRunRequest>,
) -> Result<Response, ApiError> {
    let item = app
        .settings()
        .create
        .items
        .get(request.index)
        .ok_or_else(|| ApiError::bad_request("Unknown create recipe"))?
        .clone();
    let values = match validate_create_values(&item, &request.values) {
        Ok(values) => values,
        Err(missing) => {
            return Ok((StatusCode::UNPROCESSABLE_ENTITY, Json(missing)).into_response())
        }
    };
    Ok(stream_progress(move |progress| {
        app.create(&item, request.path.as_deref(), &values, progress)
    }))
}

// --------------------------------------------------------------------- tags

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TagsRequest {
    pub path: String,
    pub tags: Vec<String>,
}

pub async fn save_tags(
    State(app): AppState,
    Json(request): Json<TagsRequest>,
) -> Result<StatusCode, ApiError> {
    blocking(move || app.save_tags(request.path, request.tags))
        .await
        .map_err(ApiError::internal)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn tag_suggestions(State(app): AppState) -> Json<Vec<String>> {
    Json(collect_tag_suggestions(&app.store().tags))
}

// ----------------------------------------------------------------- settings

pub async fn read_settings(State(app): AppState) -> ApiResult<SettingsView> {
    blocking(move || crate::settings::view(&app))
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

pub async fn update_settings(
    State(app): AppState,
    Json(update): Json<SettingsUpdate>,
) -> ApiResult<SettingsView> {
    blocking(move || crate::settings::update(&app, update))
        .await
        .map(Json)
        .map_err(ApiError::bad_request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::EntryKind;
    use crate::web::progress::Progress;
    use ts_rs::TS;

    /// Write the TypeScript types that `ui/src/api/` imports. Run
    /// `cargo test` after an API change and commit the result.
    #[test]
    fn export_typescript_bindings() {
        let config = ts_rs::Config::new()
            .with_out_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/web/ui/src/api"))
            .with_large_int("number");
        type Export = fn(&ts_rs::Config) -> Result<(), ts_rs::ExportError>;
        let exports: [Export; 33] = [
            Bootstrap::export_all,
            ErrorBody::export_all,
            ResultsQuery::export_all,
            Results::export_all,
            RemotesRequest::export_all,
            EntryQuery::export_all,
            Preview::export_all,
            PathQuery::export_all,
            TreeView::export_all,
            GitQuery::export_all,
            GitSummary::export_all,
            GithubView::export_all,
            TargetQuery::export_all,
            Target::export_all,
            ActionsQuery::export_all,
            RunRequest::export_all,
            RunResult::export_all,
            EntryRequest::export_all,
            CreateValuesRequest::export_all,
            CompletionQuery::export_all,
            PathSuggestion::export_all,
            CreateRunRequest::export_all,
            crate::create::MissingCreateValue::export_all,
            TagsRequest::export_all,
            Progress::export_all,
            SortMode::export_all,
            CoreAction::export_all,
            BindingContext::export_all,
            KeyTarget::export_all,
            EntryKind::export_all,
            crate::settings::SettingsView::export_all,
            crate::settings::SettingsUpdate::export_all,
            crate::settings::DefaultBinding::export_all,
        ];
        for export in exports {
            export(&config).expect("TypeScript bindings export");
        }
    }
}
