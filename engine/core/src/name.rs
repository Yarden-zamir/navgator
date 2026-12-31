//! What an action is called in the config and on the command line, and what a
//! name means where several plugins offer something.

// spec: docs/specs/keys.md

use crate::{command::Bound, plugin::Action};
use std::fmt;

/// `plugin:id`, or only the `id`, which is the first that has it. An id can
/// have a `:` of its own, as `run:dev` has, so only an action tells which of
/// the two it is.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ActionName(String);

impl From<&str> for ActionName {
    fn from(text: &str) -> Self {
        Self(text.to_string())
    }
}

impl fmt::Display for ActionName {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

impl ActionName {
    /// The name that nothing else has.
    pub fn whole(plugin: &str, id: &str) -> Self {
        Self(format!("{plugin}:{id}"))
    }

    /// The name to write for a key: the id alone, as long as that means an
    /// action. `copy` is a command, so an action `copy` needs its plugin.
    pub fn short(plugin: &str, id: &str) -> Self {
        match Bound::from(id) {
            Bound::Action(name) => name,
            Bound::Command(_) | Bound::Off => Self::whole(plugin, id),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn is_whole(&self, plugin: &str, id: &str) -> bool {
        let rest = self.0.strip_prefix(plugin).and_then(|rest| rest.strip_prefix(':'));
        rest == Some(id)
    }

    pub fn fits(&self, plugin: &str, id: &str) -> bool {
        self.0 == id || self.is_whole(plugin, id)
    }

    /// The action that it means here. A whole name counts more than an id that
    /// looks like one, and then the first wins.
    pub fn find<'a>(&self, all: &'a [Action]) -> Option<&'a Action> {
        self.all(all).into_iter().next()
    }

    /// The same, with all others that it could mean.
    pub fn all<'a>(&self, all: &'a [Action]) -> Vec<&'a Action> {
        let whole = |one: &&Action| self.is_whole(&one.plugin, &one.id);
        let found = all.iter().filter(whole).collect::<Vec<_>>();
        if found.is_empty() {
            return all.iter().filter(|one| self.0 == one.id).collect();
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/keys.md#1
    #[test]
    fn a_name_means_one_action() {
        let of = |plugin: &str, id: &str| Action::new(id, "", "").of(plugin);
        let all =
            [of("clips", "copy"), of("dev", "run:dev"), of("tools", "copy"), of("run", "dev")];
        for (name, plugin) in [
            ("copy", Some("clips")),
            ("tools:copy", Some("tools")),
            // The plugin `run` has an action `dev`, and that is its whole name.
            ("run:dev", Some("run")),
            ("dev:run:dev", Some("dev")),
            ("dev:copy", None),
            ("cop", None),
        ] {
            let found = ActionName::from(name).find(&all).map(|one| one.plugin.as_str());
            assert_eq!(found, plugin, "{name}");
        }
        assert_eq!(ActionName::from("copy").all(&all).len(), 2);
    }

    // spec: docs/specs/keys.md#1
    #[test]
    fn a_short_name_never_means_a_command() {
        for (plugin, id, name) in [
            ("clips", "copy", "clips:copy"),
            ("yours", "off", "yours:off"),
            ("odd", "app:copy", "odd:app:copy"),
            ("git", "fetch", "fetch"),
        ] {
            let short = ActionName::short(plugin, id);
            assert_eq!(short.as_str(), name);
            assert_eq!(Bound::from(name), Bound::Action(short.clone()));
            assert!(short.fits(plugin, id));
        }
    }
}
