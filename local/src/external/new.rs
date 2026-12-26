//! A new plugin to start from.

use super::valid_id;
use navgator_core::{plugin::PROTOCOL, problem::Problem};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Make a small plugin that works, in a folder of its own below `root`.
pub fn create(root: &Path, id: &str) -> Result<PathBuf, Problem> {
    let bad = |cause: String| Problem::new(format!("Cannot make the plugin {id:?}")).because(cause);
    if !valid_id(id) {
        return Err(bad(
            "A plugin id has letters, digits, - and _ and nothing else.".to_string(),
        ));
    }
    let folder = root.join(id);
    let write = || {
        fs::create_dir_all(root)?;
        fs::create_dir(&folder)?;
        let program = include_str!("starter.rb").replace("PLUGIN_ID", id);
        fs::write(folder.join("main.rb"), program)?;
        // The manifest comes last: with it, the folder is a plugin.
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
        fs::write(folder.join("plugin.toml"), manifest)
    };
    write().map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => bad(format!("There is a folder {}", folder.display())),
        _ => bad(error.to_string()),
    })?;
    Ok(folder)
}
