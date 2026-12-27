//! Finds the website that a project names in its files.

use super::address;
use crate::{files::paths, git::read::Repo};
use serde_json::Value;
use std::{
    io::Read,
    path::{Path, PathBuf},
};

/// No manifest is larger.
const LARGEST: u64 = 1 << 20;

/// The website, and the checkout whose files name it.
pub fn website(folder: &Path) -> Option<(String, PathBuf)> {
    let mut folders = vec![folder.to_path_buf()];
    folders.extend(checkouts(folder));
    folders.iter().find_map(|folder| {
        let names = [
            // Made for exactly this.
            "CNAME",
            "docs/CNAME",
            "public/CNAME",
            "static/CNAME",
        ];
        let named = names.iter().find_map(|name| {
            let text = read(&folder.join(name))?;
            address::website(text.lines().next()?)
        });
        let site = named
            .or_else(|| package_json(&read(&folder.join("package.json"))?))
            .or_else(|| cargo_toml(&read(&folder.join("Cargo.toml"))?))?;
        Some((site, folder.clone()))
    })
}

/// The files are those that the owner of the repo let in. Without an answer
/// they are not.
pub fn on_default_branch(checkout: &Path) -> bool {
    let real = paths::real(checkout);
    let repo = Repo::around(&real).ok().flatten();
    repo.is_some_and(|repo| {
        let checkouts = repo.checkouts().unwrap_or_default();
        let here = checkouts.iter().find(|one| one.path == real);
        let branch = here.and_then(|here| here.branch());
        branch.is_some_and(|branch| repo.is_default(branch))
    })
}

fn read(file: &Path) -> Option<String> {
    let mut text = String::new();
    let file = paths::open(file).ok()?;
    file.take(LARGEST).read_to_string(&mut text).ok()?;
    Some(text)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn found(files: &[(&str, &str)]) -> Option<String> {
        let folder = tempfile::tempdir().expect("a folder");
        for (name, text) in files {
            let file = folder.path().join(name);
            fs::create_dir_all(file.parent().expect("a folder")).expect("ours");
            fs::write(file, text).expect("writable");
        }
        website(folder.path()).map(|(site, _)| site)
    }

    #[test]
    fn each_file_can_name_it() {
        let cases: [(&str, &str); 5] = [
            ("CNAME", "tides.example.com\n"),
            ("docs/CNAME", "tides.example.com"),
            ("package.json", r#"{"homepage": "https://tides.example.com"}"#),
            ("Cargo.toml", "[package]\nhomepage = \"https://tides.example.com\""),
            (
                "Cargo.toml",
                "[package]\nhomepage.workspace = true\n[workspace.package]\nhomepage = \"https://tides.example.com\"",
            ),
        ];
        for case in cases {
            let site = found(&[case]);
            assert_eq!(
                site.as_deref(),
                Some("https://tides.example.com"),
                "{case:?}"
            );
        }
    }

    #[test]
    fn a_page_of_the_code_or_a_broken_file_is_no_website() {
        let code = r#"{"homepage": "https://github.com/acorn/tidepool#readme"}"#;
        assert_eq!(found(&[("package.json", code)]), None);
        assert_eq!(found(&[("package.json", "{"), ("Cargo.toml", "[")]), None);
        assert_eq!(found(&[]), None);
        let next = found(&[("package.json", code), ("CNAME", "a.example.com")]);
        assert_eq!(next.as_deref(), Some("https://a.example.com"));
    }

    #[test]
    fn the_main_checkout_speaks_for_a_bare_repo() {
        for head in [".bare/HEAD", "HEAD"] {
            let site = found(&[
                (head, "ref: refs/heads/trunk\n"),
                ("trunk/CNAME", "trunk.example.com"),
                ("main/CNAME", "main.example.com"),
            ]);
            assert_eq!(site.as_deref(), Some("https://trunk.example.com"));
        }
    }

    #[test]
    fn a_pipe_names_no_website_and_holds_up_nobody() {
        let folder = tempfile::tempdir().expect("a folder");
        paths::pipe(&folder.path().join("CNAME"));
        let (send, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(website(folder.path())));
        let answer = answer.recv_timeout(std::time::Duration::from_secs(20));
        assert_eq!(answer.expect("an answer"), None);
    }
}
