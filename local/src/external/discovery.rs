use super::*;
use crate::world::Mac;
use navgator_core::world::Place;
use std::{collections::HashSet, sync::Arc};

struct Unavailable(Info);

impl Plugin for Unavailable {
    fn info(&self) -> Info {
        self.0.clone()
    }
    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        sink.done(Err(self
            .0
            .problem
            .clone()
            .expect("unavailable plugin has a reason")))
    }
}

fn broken(path: &Path, problem: Problem) -> Arc<dyn Plugin> {
    // Preserve a valid id so a configured source gets the same diagnostic.
    let table = fs::read_to_string(path.join("plugin.toml"))
        .ok()
        .and_then(|s| toml::from_str::<toml::Table>(&s).ok());
    let key = |k: &str| table.as_ref()?.get(k)?.as_str().map(str::to_owned);
    let id = key("id").filter(|s| valid_id(s)).unwrap_or_else(|| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    });
    let name = key("name").unwrap_or_else(|| id.clone());
    Arc::new(Unavailable(Info {
        id,
        name,
        problem: Some(problem),
        folder: Some(path.to_string_lossy().into_owned()),
        ..Info::default()
    }))
}

/// The folder of the plugins inside that of the config.
pub const FOLDER: &str = "plugins";

pub fn find(world: &Mac) -> Vec<Arc<dyn Plugin>> {
    discover(&world.folder(Place::Config).join(FOLDER))
}

pub(crate) fn discover(root: &Path) -> Vec<Arc<dyn Plugin>> {
    let error = |e: std::io::Error| {
        broken(
            root,
            Problem::new(format!("Cannot list {}", root.display())).because(e),
        )
    };
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return vec![],
        Err(e) => return vec![error(e)],
    };
    let mut plugins = Vec::new();
    let mut dirs = Vec::new();
    for entry in entries {
        match entry {
            Ok(e) => match e.path().metadata() {
                Ok(meta) if meta.is_dir() => dirs.push(e.path()),
                Ok(_) => (),
                Err(err) => plugins.push(broken(
                    &e.path(),
                    Problem::new(format!("Cannot inspect {}", e.path().display())).because(err),
                )),
            },
            Err(e) => plugins.push(error(e)),
        }
    }
    dirs.sort();
    let mut ids = HashSet::new();
    for dir in dirs {
        let plugin: Arc<dyn Plugin> = match External::load(&dir) {
            Ok(plugin) => Arc::new(plugin),
            Err(problem) => broken(&dir, problem),
        };
        let id = plugin.info().id;
        if ids.insert(id.clone()) {
            plugins.push(plugin);
        } else {
            plugins.push(broken(
                &dir,
                Problem::new(format!("Duplicate plugin id {id}")).because(dir.display()),
            ));
        }
    }
    plugins
}
