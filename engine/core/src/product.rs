//! What is built with the engine: its name, and what it does before the user
//! said anything. The engine itself knows none of its products.

// spec: docs/specs/engine.md

/// All of it is known when the program is built.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Product {
    /// As people read it.
    pub name: &'static str,
    /// Its command, and the name of its folders for the config and the rest.
    pub id: &'static str,
    /// The name of its bundle, for macOS.
    pub bundle: &'static str,
    pub version: &'static str,
    /// What puts its app on a Mac, as people type it.
    pub install: &'static str,
    /// What it is, in a few words.
    pub about: &'static str,
    /// The config that counts where that of the user says nothing: its sources
    /// and its rules, as TOML.
    pub defaults: &'static str,
    /// Sets of plugins to choose from, as the name of a file and its TOML.
    pub presets: &'static [(&'static str, &'static str)],
    /// Rules to offer once they would hide something: a label and a search.
    pub ideas: &'static [(&'static str, &'static str)],
    /// What can be typed or pasted to make something new.
    pub takes: &'static str,
    /// The same behind the name of a field that wants something else first.
    pub pastes: &'static str,
    /// Editors that open a file at a line, the best first.
    pub editors: &'static [Editor],
}

/// The bundle id of an editor, the program inside that takes `file:line`, and
/// what that wants before it.
pub type Editor = (&'static str, &'static str, &'static [&'static str]);

impl Product {
    /// The engine alone: no sources, no rules and no presets.
    pub const BARE: Self = Self {
        name: "Engine",
        id: "engine",
        bundle: "engine",
        version: env!("CARGO_PKG_VERSION"),
        install: "a script of its own",
        about: "a list with previews, one key away",
        defaults: "",
        presets: &[],
        ideas: &[],
        takes: "a name or an address",
        pastes: "an address",
        editors: &[],
    };
}
