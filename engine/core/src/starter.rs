//! A new plugin to start from: a manifest and a program that works.

use crate::{
    plugin::{APP, PROTOCOL},
    problem::Problem,
    user,
    world::{Place, World},
};

/// The folder of the plugins inside that of the config.
pub const FOLDER: &str = "plugins";

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The app answers to these itself: its commands, and what the user wrote in the
/// config.
pub fn is_reserved(id: &str) -> bool {
    [APP, user::ID].contains(&id)
}

/// Write the files of a new plugin. Gives the name of its folder inside that
/// of the config.
pub fn create(world: &dyn World, id: &str) -> Result<String, Problem> {
    let bad = |cause: &str| Problem::new(format!("Cannot make the plugin {id:?}")).because(cause);
    if !valid_id(id) {
        return Err(bad("A plugin id has letters, digits, - and _ and nothing else."));
    }
    if is_reserved(id) {
        return Err(bad("The app has this id for itself."));
    }
    let folder = format!("{FOLDER}/{id}");
    if !world.list(Place::Config, &folder)?.is_empty() {
        return Err(bad("There is one with this name."));
    }
    let program = include_str!("starter.rb").replace("PLUGIN_ID", id);
    world.write(Place::Config, &format!("{folder}/main.rb"), &program)?;
    let manifest = format!(
        r#"id = "{id}"
name = "{id}"
protocol = {PROTOCOL}
run = ["ruby", "main.rb"]
timeout_ms = 5000

[source]
type = "object"
"#
    );
    // It comes last: with a manifest, the folder is a plugin.
    world.write(Place::Config, &format!("{folder}/plugin.toml"), &manifest)?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Memory;

    #[test]
    fn a_new_plugin_takes_the_place_of_none() {
        let world = Memory::new(|job| job());
        assert_eq!(create(&world, "tide"), Ok("plugins/tide".to_string()));
        for id in ["tide", "../tide", "", "app", "yours"] {
            assert!(create(&world, id).is_err(), "{id:?}");
        }
    }
}
