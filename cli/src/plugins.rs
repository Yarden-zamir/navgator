use crate::Result;
use navgator_core::{
    plugin::Plugin,
    starter::{self, valid_id},
    world::Place,
};
use navgator_local::{external::External, world::Mac};
use std::path::Path;

pub fn command(mac: &Mac, args: &[String]) -> Result<()> {
    let [op, id] = args else {
        return Err("use plugin list|new ID|check DIR".into());
    };
    let config = mac.folder(Place::Config);
    match op.as_str() {
        "check" => {
            let path = Path::new(id);
            let dir = if path.is_dir() {
                path.to_owned()
            } else {
                config.join(starter::FOLDER).join(id)
            };
            println!("{}", serde_json::to_string(&External::load(&dir)?.info())?);
        }
        "new" if valid_id(id) => {
            println!("{}", config.join(starter::create(mac, id)?).display());
        }
        _ => return Err("use plugin new ID (letters, digits, - or _) or plugin check DIR".into()),
    }
    Ok(())
}
