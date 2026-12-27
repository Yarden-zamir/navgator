//! Finds the picture of a project in its own files.

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

/// Parts of a project that can have a front end of their own.
const PARTS: &[&str] = &[
    "",
    "web",
    "site",
    "www",
    "website",
    "docs",
    "app",
    "ui",
    "client",
    "frontend",
    "apps/web",
    "packages/web",
];
/// Where a part keeps its pictures.
const FOLDERS: &[&str] = &[
    "",
    "public",
    "static",
    "assets",
    "app",
    "src",
    "src/app",
    "src/assets",
    "resources",
    "images",
    "icons",
    "build",
    "media",
    ".github",
    ".idea",
    "src-tauri/icons",
    "public/images",
    "assets/images",
];
/// Best first.
const NAMES: &[&str] = &[
    "favicon",
    "icon",
    "logo",
    "app-icon",
    "appicon",
    "apple-icon",
];
const ENDINGS: &[&str] = &["svg", "icns", "png", "ico", "webp", "jpg"];

/// Large pictures are banners or photos.
pub(super) const LARGEST: u64 = 4_000_000;

/// It reads some folders and no file. A container of worktrees has the picture
/// of its main worktree.
pub(super) fn find(root: &Path) -> Option<PathBuf> {
    in_checkout(root).or_else(|| {
        let mut checkouts = ["main", "master"]
            .map(|name| root.join(name))
            .into_iter()
            .chain(folders(root))
            // A linked worktree has a file here, a clone a folder.
            .filter(|path| path.join(".git").is_file());
        in_checkout(&checkouts.next()?)
    })
}

fn folders(root: &Path) -> Vec<PathBuf> {
    // A repo of its own has no worktrees inside that speak for it.
    if root.join(".git").is_dir() {
        return Vec::new();
    }
    let mut folders = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .take(200)
        .collect::<Vec<_>>();
    folders.sort();
    folders
}

fn in_checkout(root: &Path) -> Option<PathBuf> {
    PARTS.iter().find_map(|part| {
        let part = root.join(part);
        if !part.is_dir() {
            return None;
        }
        FOLDERS
            .iter()
            .filter_map(|folder| best_in(&part.join(folder)))
            // The earlier folder wins between equal names.
            .min_by_key(|(name, _)| *name)
            .map(|(_, path)| path)
    })
}

fn best_in(folder: &Path) -> Option<((usize, usize), PathBuf)> {
    fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let lower = |text: Option<&OsStr>| Some(text?.to_str()?.to_ascii_lowercase());
            let (name, ending) = (lower(path.file_stem())?, lower(path.extension())?);
            let name = NAMES.iter().position(|have| *have == name)?;
            let ending = ENDINGS.iter().position(|have| *have == ending)?;
            let size = fs::metadata(&path)
                .ok()
                .filter(fs::Metadata::is_file)?
                .len();
            (0 < size && size <= LARGEST).then_some(((name, ending), path))
        })
        .min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_shows_its_own_picture() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path();
        let put = |name: &str| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
            fs::write(&path, "x").expect("writable");
            path
        };
        assert_eq!(find(root), None);
        put("src/icon.rs");
        assert_eq!(find(root), None);
        let web = put("web/public/favicon.ico");
        assert_eq!(find(root), Some(web));
        let logo = put("assets/Logo.png");
        assert_eq!(find(root), Some(logo), "the project before its parts");
        let icon = put("public/favicon.svg");
        assert_eq!(find(root), Some(icon));
    }

    #[test]
    fn a_container_has_the_picture_of_its_main_worktree() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path();
        for name in ["feat", "main"] {
            fs::create_dir_all(root.join(name)).expect("a folder");
            fs::write(root.join(name).join(".git"), "gitdir: x").expect("writable");
            fs::write(root.join(name).join("icon.png"), "x").expect("writable");
        }
        assert_eq!(find(root), Some(root.join("main/icon.png")));
        fs::remove_dir_all(root.join("main")).expect("removable");
        assert_eq!(find(root), Some(root.join("feat/icon.png")));
    }
}
