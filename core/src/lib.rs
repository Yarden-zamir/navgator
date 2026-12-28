//! What navgator is about, without the outside world: items in a tree, the
//! query language, rules, commands with their keys, and the plugin contract.
//!
//! Everything that brings, shows, changes or creates items is a [`plugin::Plugin`].
//! [`host::Host`] runs the plugins, merges what they bring and tells the front
//! end. The outside world comes in through [`world::World`].

mod ansi;
pub mod catalog;
pub mod command;
pub mod config;
pub mod doc;
pub mod edit;
pub mod host;
pub mod item;
pub mod list;
mod list_complete;
mod list_rules;
pub mod memory;
pub mod plugin;
pub mod problem;
pub mod query;
pub mod rank;
pub mod rebind;
pub mod remote;
pub mod starter;
pub mod sync;
pub mod theme;
pub mod user;
mod user_preview;
pub mod world;
