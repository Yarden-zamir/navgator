use super::*;
use crate::world::{cannot, Mac};
use navgator_core::{
    starter::{valid_id, FOLDER},
    world::Place,
};
use std::{collections::HashSet, fs, io::ErrorKind, sync::Arc};

struct Unavailable(Info);

impl Plugin for Unavailable {
    fn info(&self) -> Info {
        self.0.clone()
    }
    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        sink.done(Err(self.0.problem.clone().expect("unavailable plugin has a reason")))
    }
}

fn broken(path: &Path, problem: Problem) -> Arc<dyn Plugin> {
    // Preserve a valid id so a configured source gets the same diagnostic.
    let table = paths::text(&path.join("plugin.toml"), LARGEST)
        .ok()
        .and_then(|s| toml::from_str::<toml::Table>(&s).ok());
    let key = |k: &str| table.as_ref()?.get(k)?.as_str().map(str::to_owned);
    let id = key("id")
        .filter(|s| valid_id(s))
        .unwrap_or_else(|| path.file_name().unwrap_or_default().to_string_lossy().into_owned());
    let name = key("name").unwrap_or_else(|| id.clone());
    Arc::new(Unavailable(Info {
        id,
        name,
        problem: Some(problem),
        folder: Some(path.to_string_lossy().into_owned()),
        ..Info::default()
    }))
}

/// Those in the folder of the user, beside the ones that are there already.
pub fn find(world: &Mac, there: &[Arc<dyn Plugin>]) -> Vec<Arc<dyn Plugin>> {
    let taken = there.iter().map(|plugin| plugin.info().id);
    discover(&world.folder(Place::Config).join(FOLDER), taken)
}

/// The plugins in a folder. One with a mistake says so, and so does one whose
/// id is `taken`.
pub fn discover(root: &Path, taken: impl IntoIterator<Item = String>) -> Vec<Arc<dyn Plugin>> {
    let error = |error| broken(root, cannot("list", root)(error));
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(none) if none.kind() == ErrorKind::NotFound => return vec![],
        Err(other) => return vec![error(other)],
    };
    let mut plugins = Vec::new();
    let mut dirs = Vec::new();
    for entry in entries {
        // The others still load.
        let path = match entry {
            Ok(entry) => entry.path(),
            Err(other) => {
                plugins.push(error(other));
                continue;
            }
        };
        match path.metadata() {
            Ok(meta) if meta.is_dir() => dirs.push(path),
            Ok(_) => (),
            Err(error) => plugins.push(broken(&path, cannot("inspect", &path)(error))),
        }
    }
    dirs.sort();
    let mut ids = taken.into_iter().collect::<HashSet<_>>();
    for dir in dirs {
        let plugin: Arc<dyn Plugin> = match External::load(&dir) {
            Ok(plugin) => Arc::new(plugin),
            Err(problem) => broken(&dir, problem),
        };
        let id = plugin.info().id;
        let twin = Problem::new(format!("Duplicate plugin id {id}")).because(dir.display());
        plugins.push(if ids.insert(id) { plugin } else { broken(&dir, twin) });
    }
    plugins
}
