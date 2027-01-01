//! Which apps this Mac has.

use crate::paths;
use navgator_core::{item::Icon, plugin::Suggestion};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

pub const FOLDERS: &[&str] = &[
    "/Applications",
    "~/Applications",
    "/System/Applications",
    "/System/Library/CoreServices/Finder.app",
];

fn is_app(path: &Path) -> bool {
    path.extension().is_some_and(|end| end == "app")
}

/// Apps can lie in a folder of their maker, and no deeper.
pub fn bundles() -> Vec<PathBuf> {
    let mut found = BTreeSet::new();
    for folder in FOLDERS.iter().filter_map(|text| paths::full(text)) {
        if is_app(&folder) {
            found.insert(folder);
            continue;
        }
        let list = |folder: &Path| {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            entries.map(|entry| entry.path()).collect::<Vec<_>>()
        };
        for path in list(&folder) {
            if is_app(&path) {
                found.insert(path);
            } else if path.is_dir() {
                found.extend(list(&path).into_iter().filter(|path| is_app(path)));
            }
        }
    }
    found.into_iter().collect()
}

/// The apps of this Mac whose name has these letters, for a field that takes
/// some of them.
pub fn named(typed: &str) -> Vec<Suggestion> {
    let typed = typed.to_lowercase();
    let all = bundles().into_iter().filter_map(|path| {
        let name = path.file_stem()?.to_string_lossy().into_owned();
        let icon = Some(Icon::App(path.to_string_lossy().into_owned()));
        let fits = name.to_lowercase().contains(typed.trim());
        fits.then(|| Suggestion { icon, ..Suggestion::new(name) })
    });
    let mut all = all.collect::<Vec<_>>();
    all.sort_by_key(|one| {
        let name = one.value.to_lowercase();
        (!name.starts_with(typed.trim()), name)
    });
    all
}
