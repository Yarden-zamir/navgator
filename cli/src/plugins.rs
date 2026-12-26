use crate::Result;
use navgator_core::{
    plugin::{Plugin, PROTOCOL},
    world::Place,
};
use navgator_local::{
    external::{valid_id, External},
    world::Mac,
};
use std::{fs, path::Path};

pub fn command(mac: &Mac, args: &[String]) -> Result<()> {
    let [op, id] = args else {
        return Err("use plugin list|new ID|check DIR".into());
    };
    let root = mac.folder(Place::Config).join("plugins");
    match op.as_str() {
        "check" => {
            let path = Path::new(id);
            let dir = if path.is_dir() {
                path.to_owned()
            } else {
                root.join(id)
            };
            println!("{}", serde_json::to_string(&External::load(&dir)?.info())?);
        }
        "new" if valid_id(id) => {
            fs::create_dir_all(&root)?;
            let dir = root.join(id);
            fs::create_dir(&dir)?;
            fs::write(
                dir.join("main.rb"),
                include_str!("starter.rb").replace("PLUGIN_ID", id),
            )?;
            fs::write(
                dir.join("plugin.toml"),
                format!(
                    r#"id = "{id}"
name = "{id}"
protocol = {PROTOCOL}
run = ["ruby", "main.rb"]
timeout_ms = 5000

[source]
type = "object"
"#
                ),
            )?;
            println!("{}", dir.display());
        }
        _ => return Err("use plugin new ID (letters, digits, - or _) or plugin check DIR".into()),
    }
    Ok(())
}
