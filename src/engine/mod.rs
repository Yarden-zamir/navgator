//! The state behind the graphical front ends (`navgator web` and
//! `navgator-app`). The same background providers as the terminal UI feed one
//! store; every change bumps a broadcast so the front end reads it again.

mod ops;
mod views;

pub use ops::*;
pub use views::*;

use crate::metadata::spawn_bulk_metadata_fetch;
use crate::model::keybindings::Keymap;
use crate::model::{
    ActionSettings, AppSettings, BranchSettings, BuildItemsResult, CreateSettings, MetaResult,
    NavigateEntry, NavigateEntryKind, PreviewSettings, RemoteSettings, ResultUpdate, SortMeta,
    SortMode, SortSettings, TagResult, ThemeColors, WebSettings, DATE_PLACEHOLDER,
};
use crate::results::{
    build_items_with_config_entries, spawn_remote_branch_result_provider,
    spawn_worktree_result_provider, REMOTE_BRANCH_PROVIDER_PREFIX,
};
use crate::tags::spawn_bulk_tag_fetch;
use crate::usage::AccessHistory;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex, MutexGuard, RwLock,
    },
    thread,
};
use tokio::sync::broadcast;

/// Config values from the last config load. `App::reload` replaces them.
pub struct Settings {
    pub config_entries: Vec<String>,
    pub preview: PreviewSettings,
    pub remote: RemoteSettings,
    pub branch: BranchSettings,
    pub actions: ActionSettings,
    pub create: CreateSettings,
    pub keymap: Keymap,
    pub default_sort: SortMode,
    pub web: WebSettings,
    pub app: AppSettings,
    pub theme: ThemeColors,
}

#[derive(Default)]
pub struct RemoteStatus {
    pub message: Option<String>,
    pub fetching: bool,
    pub error: bool,
}

pub struct Store {
    pub entries: Vec<NavigateEntry>,
    pub sort_settings: SortSettings,
    pub meta: HashMap<String, SortMeta>,
    pub dates: HashMap<String, String>,
    pub tags: HashMap<String, Vec<String>>,
    pub remote: RemoteStatus,
    dates_in_flight: HashSet<String>,
    tags_in_flight: HashSet<String>,
    /// Paths whose date and tags a reload wants to read again. The old values
    /// stay until the new ones arrive.
    stale: HashSet<String>,
}

impl Store {
    fn set_accessed(&mut self, accessed: HashMap<String, SortMeta>) {
        for (path, access) in accessed {
            self.meta.entry(path).or_default().accessed_epoch = access.accessed_epoch;
        }
    }
}

impl Settings {
    fn new(config_entries: Vec<String>, built: &BuildItemsResult) -> Self {
        Self {
            config_entries,
            preview: built.preview_settings,
            remote: built.remote_settings,
            branch: built.branch_settings,
            actions: built.action_settings.clone(),
            create: built.create_settings.clone(),
            keymap: built.keymap.clone(),
            default_sort: built.sort_settings.default_mode,
            web: built.web_settings.clone(),
            app: built.app_settings.clone(),
            theme: built.theme_colors,
        }
    }
}

pub struct Engine {
    settings: RwLock<Arc<Settings>>,
    store: Mutex<Store>,
    changes: broadcast::Sender<()>,
    /// Counts the scans of each provider, so an old scan cannot replace the
    /// result of a newer one.
    worktree_scan: AtomicU64,
    remote_scan: AtomicU64,
    reloading: Mutex<()>,
    meta_tx: mpsc::Sender<MetaResult>,
    tag_tx: mpsc::Sender<TagResult>,
}

impl Engine {
    /// Load the config, build the first entries and start the providers.
    pub fn start(config_entries: Vec<String>) -> Result<Arc<Self>, String> {
        let built = build_items_with_config_entries(&config_entries)
            .map_err(|error| format!("failed to load navgator config: {error}"))?;
        let (meta_tx, meta_rx) = mpsc::channel();
        let (tag_tx, tag_rx) = mpsc::channel();
        let (changes, _) = broadcast::channel(64);
        let app = Arc::new(Self {
            settings: RwLock::new(Arc::new(Settings::new(config_entries, &built))),
            store: Mutex::new(Store {
                entries: Vec::new(),
                sort_settings: built.sort_settings,
                meta: HashMap::new(),
                dates: HashMap::new(),
                tags: HashMap::new(),
                remote: RemoteStatus::default(),
                dates_in_flight: HashSet::new(),
                tags_in_flight: HashSet::new(),
                stale: HashSet::new(),
            }),
            changes,
            worktree_scan: AtomicU64::new(0),
            remote_scan: AtomicU64::new(0),
            reloading: Mutex::new(()),
            meta_tx,
            tag_tx,
        });

        pump(&app, meta_rx, |_, store, result| {
            store.dates.insert(
                result.path.clone(),
                result
                    .display
                    .unwrap_or_else(|| DATE_PLACEHOLDER.to_string()),
            );
            let meta = store.meta.entry(result.path.clone()).or_default();
            meta.modified_epoch = result.modified_epoch;
            meta.created_epoch = result.created_epoch;
            store.dates_in_flight.remove(&result.path);
        });
        pump(&app, tag_rx, |_, store, result| {
            // `set_tags` ends the wait: its tags are newer than this read.
            if store.tags_in_flight.remove(&result.path) {
                store.tags.insert(result.path, result.tags);
            }
        });

        app.store().entries = built.entries;
        app.refresh_derived();
        app.scan_worktrees();
        Ok(app)
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        self.store
            .lock()
            .expect("navgator engine store mutex is poisoned")
    }

    pub fn settings(&self) -> Arc<Settings> {
        Arc::clone(
            &self
                .settings
                .read()
                .expect("navgator engine settings lock is poisoned"),
        )
    }

    pub fn subscribe(&self) -> broadcast::Receiver<()> {
        self.changes.subscribe()
    }

    pub fn notify(&self) {
        // An error only means that no front end listens right now.
        let _ = self.changes.send(());
    }

    pub fn entry(&self, id: &str) -> Option<NavigateEntry> {
        self.store()
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
    }

    /// Start the remote branch provider for `entry` and drop older remote rows.
    pub fn load_remote_branches(self: &Arc<Self>, entry: NavigateEntry) {
        {
            let mut store = self.store();
            store
                .entries
                .retain(|candidate| !candidate.id.starts_with(REMOTE_BRANCH_PROVIDER_PREFIX));
            store.remote = RemoteStatus {
                message: Some("loading local remotes...".to_string()),
                fetching: self.settings().remote.refresh_on_toggle,
                error: false,
            };
            // From here on, results of the previous scan no longer count.
            self.remote_scan.fetch_add(1, Ordering::SeqCst);
        }
        self.notify();
        let updates = self.start_scan(|engine| &engine.remote_scan);
        spawn_remote_branch_result_provider(entry, updates, self.settings().remote);
    }

    fn scan_worktrees(self: &Arc<Self>) {
        let entries = self.store().entries.clone();
        let updates = self.start_scan(|engine| &engine.worktree_scan);
        spawn_worktree_result_provider(&entries, updates);
    }

    /// A channel for one scan. Its updates count until the next scan of the
    /// same provider starts.
    fn start_scan(
        self: &Arc<Self>,
        counter: fn(&Self) -> &AtomicU64,
    ) -> mpsc::Sender<ResultUpdate> {
        let scan = counter(self).fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = mpsc::channel();
        let engine = Arc::clone(self);
        thread::spawn(move || {
            for update in rx {
                {
                    let mut store = engine.store();
                    if counter(&engine).load(Ordering::SeqCst) != scan {
                        return;
                    }
                    apply_result_update(&mut store, update);
                }
                engine.refresh_derived();
                engine.notify();
            }
        });
        tx
    }

    /// Reload the config, re-read the project folders and rescan worktrees,
    /// for example after a config edit or a new worktree. Remote branch rows
    /// stay.
    pub fn reload(self: &Arc<Self>) -> Result<(), String> {
        // One at a time: an older read must not replace a newer config.
        let _one = self
            .reloading
            .lock()
            .expect("navgator engine reload lock is poisoned");
        let config_entries = self.settings().config_entries.clone();
        let built = build_items_with_config_entries(&config_entries)
            .map_err(|error| format!("failed to load navgator config: {error}"))?;
        *self
            .settings
            .write()
            .expect("navgator engine settings lock is poisoned") =
            Arc::new(Settings::new(config_entries, &built));
        {
            let mut store = self.store();
            store.sort_settings = built.sort_settings;
            store.stale = store
                .dates
                .keys()
                .chain(store.tags.keys())
                .cloned()
                .collect();
            let remote_entries = store
                .entries
                .drain(..)
                .filter(|entry| matches!(entry.kind, NavigateEntryKind::RemoteBranch { .. }))
                .collect::<Vec<_>>();
            store.entries = built.entries;
            store.entries.extend(remote_entries);
            self.worktree_scan.fetch_add(1, Ordering::SeqCst);
        }
        self.refresh_derived();
        self.scan_worktrees();
        self.notify();
        Ok(())
    }

    pub fn remove_entries_at(&self, path: &str) {
        self.store()
            .entries
            .retain(|entry| entry.selection_path != path);
        self.notify();
    }

    pub fn set_tags(&self, path: String, tags: Vec<String>) {
        {
            let mut store = self.store();
            store.tags_in_flight.remove(&path);
            store.tags.insert(path, tags);
        }
        self.notify();
    }

    /// Reload usage history after `record_access` wrote to it.
    pub fn reload_access_history(&self) -> Result<(), String> {
        let history = AccessHistory::load()
            .map_err(|error| format!("failed to read navgator usage history: {error}"))?;
        let entries = self.store().entries.clone();
        let mut accessed = HashMap::new();
        history
            .apply_to_sort_meta(&entries, &mut accessed)
            .map_err(|error| format!("failed to apply usage history: {error}"))?;
        self.store().set_accessed(accessed);
        self.notify();
        Ok(())
    }

    /// Recompute what depends on the entry list: usage times, ignored paths,
    /// and metadata and tags for paths that have none yet. The disk reads run
    /// without the store lock, because every key press needs it.
    fn refresh_derived(&self) {
        let (entries, mut sort_settings) = {
            let store = self.store();
            (store.entries.clone(), store.sort_settings.clone())
        };
        let mut accessed = HashMap::new();
        // The list works without these; a broken history must not stop it.
        if let Err(error) = AccessHistory::load()
            .and_then(|history| history.apply_to_sort_meta(&entries, &mut accessed))
        {
            eprintln!("navgator: cannot read the usage history: {error}");
        }
        let resolved = sort_settings
            .resolve_ignored_paths(entries.iter().map(|entry| entry.metadata_path.as_str()));
        if let Err(error) = &resolved {
            eprintln!("navgator: cannot resolve an ignored path: {error}");
        }

        let mut seen = HashSet::new();
        let paths = entries
            .iter()
            .filter(|entry| seen.insert(entry.metadata_path.as_str()))
            .map(|entry| entry.metadata_path.clone())
            .collect::<Vec<_>>();
        let mut store = self.store();
        store.set_accessed(accessed);
        let Store {
            dates,
            tags,
            dates_in_flight,
            tags_in_flight,
            stale,
            ..
        } = &mut *store;
        let again = paths
            .iter()
            .filter(|path| stale.remove(path.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        spawn_bulk_metadata_fetch(&again, &HashMap::new(), dates_in_flight, &self.meta_tx);
        spawn_bulk_tag_fetch(&again, &HashMap::new(), tags_in_flight, &self.tag_tx);
        spawn_bulk_metadata_fetch(&paths, dates, dates_in_flight, &self.meta_tx);
        spawn_bulk_tag_fetch(&paths, tags, tags_in_flight, &self.tag_tx);
        if resolved.is_ok() {
            store.sort_settings.adopt_resolved(&sort_settings);
        }
    }
}

/// Apply every message from `rx` to the store on a dedicated thread.
fn pump<T: Send + 'static>(
    app: &Arc<Engine>,
    rx: mpsc::Receiver<T>,
    apply: impl Fn(&Engine, &mut Store, T) + Send + 'static,
) {
    let app = Arc::clone(app);
    thread::spawn(move || {
        for message in rx {
            apply(&app, &mut app.store(), message);
            app.notify();
        }
    });
}

fn apply_result_update(store: &mut Store, update: ResultUpdate) {
    match update {
        ResultUpdate::Entries { entries } => {
            for entry in entries {
                if !store
                    .entries
                    .iter()
                    .any(|candidate| candidate.id == entry.id)
                {
                    store.entries.push(entry);
                }
            }
        }
        ResultUpdate::ReplaceProviderEntries {
            provider_prefix,
            entries,
        } => {
            store
                .entries
                .retain(|entry| !entry.id.starts_with(&provider_prefix));
            store.entries.extend(entries);
        }
        ResultUpdate::Status {
            provider_id,
            message,
        } => {
            if provider_id == REMOTE_BRANCH_PROVIDER_PREFIX {
                let fetching = message.starts_with("refreshing ");
                store.remote = RemoteStatus {
                    error: !fetching && message != "remote branches loaded",
                    fetching,
                    message: Some(message),
                };
            }
        }
    }
}
