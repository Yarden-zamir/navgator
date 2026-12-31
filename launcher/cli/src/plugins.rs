use crate::{shown, Said};
use navgator_core::{
    plugin::Plugin,
    starter::{self, valid_id},
    world::{Place, World},
};
use navgator_mac::{external::External, world::Mac};
use std::path::Path;

pub fn command(mac: &Mac, args: &[String]) -> Said {
    let [op, id] = args else {
        return Err("use plugin list|new ID|check DIR".into());
    };
    let config = mac.folder(Place::Config);
    match op.as_str() {
        "check" => {
            let own = config.join(starter::FOLDER).join(id);
            let dir = Some(Path::new(id)).filter(|path| path.is_dir()).unwrap_or(&own);
            shown::json(&External::load(dir)?.info())
        }
        "new" if valid_id(id) => {
            Ok(mac.path(Place::Config, &starter::create(mac, id)?).map(shown::exact))
        }
        _ => Err("use plugin new ID (letters, digits, - or _) or plugin check DIR".into()),
    }
}
