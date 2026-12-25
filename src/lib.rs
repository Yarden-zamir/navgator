//! Shared navgator core: config, git and worktree logic, search ranking,
//! tags, usage history and preview data. The terminal UI (`src/main.rs`),
//! the web app (`navgator web`, `src/web/`) and the native macOS app (`app/`)
//! build on it.

/// The version of navgator that the front ends report.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod actions;
pub mod appearance;
pub mod commands;
pub mod config;
pub mod content;
pub mod create;
pub mod engine;
pub mod git;
pub mod github;
pub mod metadata;
pub mod model;
pub mod path_identity;
pub mod provider_runtime;
pub mod results;
pub mod search;
pub mod settings;
pub mod tags;
pub mod usage;
pub mod web;
