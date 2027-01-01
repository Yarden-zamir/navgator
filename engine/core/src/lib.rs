//! What a list with previews is about, without the outside world: items in a tree, the
//! query language, rules, commands with their keys, and the plugin contract.
//!
//! Everything that brings, shows, changes or creates items is a [`plugin::Plugin`].
//! [`host::Host`] runs the plugins, merges what they bring and tells the front
//! end. The outside world comes in through [`world::World`].

mod ansi;
mod base;
pub mod catalog;
pub mod command;
pub mod config;
#[cfg(test)]
#[path = "../tests/dice/mod.rs"]
mod dice;
pub mod doc;
pub mod edit;
pub mod flow;
pub mod host;
pub mod item;
pub mod list;
mod list_complete;
mod list_rules;
pub mod memory;
pub mod name;
pub mod plugin;
pub mod popup;
pub mod presets;
pub mod problem;
pub mod product;
pub mod query;
mod rank;
pub mod rebind;
pub mod remote;
pub mod secret;
pub mod starter;
pub mod sync;
pub mod theme;
pub mod user;
mod user_preview;
pub mod words;
pub mod world;

#[cfg(test)]
mod tests;

/// This name, or the first of `name-2`, `name-3` and so on that is not taken.
fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut all =
        std::iter::once(name.to_string()).chain((2_u32..).map(|number| format!("{name}-{number}")));
    all.find(|name| !taken(name)).unwrap_or_default()
}
