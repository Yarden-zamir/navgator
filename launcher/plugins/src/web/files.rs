//! Finds the website that a project names in its files.

use super::address;
use crate::{git::read::Repo, paths};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// No manifest is larger.
const LARGEST: u64 = 1 << 20;

/// The website, and the checkout whose files name it.
pub fn website(folder: &Path) -> Option<(String, PathBuf)> {
    let mut folders = vec![folder.to_path_buf()];
    folders.extend(checkouts(folder));
    folders.into_iter().find_map(|folder| Some((named_in(&folder)?, folder)))
}

fn named_in(folder: &Path) -> Option<String> {
    // Made for exactly this.
    let names = ["CNAME", "docs/CNAME", "public/CNAME", "static/CNAME"];
    let read = |name: &str| read(&folder.join(name));
    let mut named = names.iter().filter_map(|name| address::website(read(name)?.lines().next()?));
    named
        .next()
        .or_else(|| package_json(&read("package.json")?))
        .or_else(|| cargo_toml(&read("Cargo.toml")?))
}

/// The files are those that the owner of the repo let in. Without an answer
/// they are not.
pub fn on_default_branch(checkout: &Path) -> bool {
    let real = paths::real(checkout);
    let repo = Repo::around(&real).ok().flatten();
    repo.is_some_and(|repo| {
        let checkouts = repo.checkouts().unwrap_or_default();
        let here = checkouts.iter().find(|one| one.path == real);
        here.and_then(|here| here.branch()).is_some_and(|branch| repo.is_default(branch))
    })
}

fn read(file: &Path) -> Option<String> {
    paths::text(file, LARGEST).ok()
}

fn package_json(text: &str) -> Option<String> {
    let package = serde_json::from_str::<Value>(text).ok()?;
    address::website(package["homepage"].as_str()?)
}

fn cargo_toml(text: &str) -> Option<String> {
    let cargo = text.parse::<toml::Table>().ok()?;
    let homepage = |table: &toml::Table| {
        let homepage = table.get("package")?.get("homepage")?.as_str()?;
        address::website(homepage)
    };
    // `homepage.workspace = true` in the package leads to the second one.
    homepage(&cargo).or_else(|| homepage(cargo.get("workspace")?.as_table()?))
}

/// A bare repo has no files. Its checkouts stand in or next to it, and the one
/// of the main branch speaks for the project.
fn checkouts(folder: &Path) -> Vec<PathBuf> {
    let git = [folder.join(".bare"), folder.to_path_buf()];
    let Some(head) = git.iter().find_map(|git| read(&git.join("HEAD"))) else {
        return Vec::new();
    };
    let branch = head.trim().strip_prefix("ref: refs/heads/");
    let mut names = branch.into_iter().collect::<Vec<_>>();
    names.extend(["main", "master"]);
    names.into_iter().map(|name| folder.join(name)).collect()
}
