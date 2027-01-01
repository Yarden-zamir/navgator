//! Where new things go.

use super::read::{Layout, Repo};
use crate::paths;
use navgator_core::{item::Item, problem::Problem};
use navgator_product::kind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum NewLayout {
    /// A folder with files and .git.
    #[default]
    Clone,
    /// A folder with .bare (git clone --bare) and a folder for each worktree.
    Bare,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Where a worktree goes (git worktree add), such as "~/trees/{name}/{branch}". {repo} is the
    /// folder of the repo and {name} its name. The default is beside a plain
    /// clone as name.branch, and inside the folder of a bare repo.
    #[schemars(title = "Folder for a new worktree")]
    pub worktrees: Option<String>,
    /// Where a clone or a new repo goes, such as "~/code/{owner}/{name}". The
    /// default is beside the selected project.
    #[schemars(title = "Folder for a clone or a new repo")]
    pub repos: Option<String>,
    /// How to make a clone or a new repo.
    #[schemars(title = "Shape of a new repo")]
    pub layout: NewLayout,
    /// A program that makes worktrees in place of git, with its arguments, such
    /// as wt-new {branch} {base}. It runs in a checkout of the repo.
    #[schemars(title = "Program that makes worktrees")]
    pub run: Vec<String>,
}

impl Settings {
    pub fn read(value: &Value) -> Result<Self, Problem> {
        if value.is_null() {
            return Ok(Self::default());
        }
        let bad = |cause: String| {
            Problem::new("The git settings in the config have a mistake").because(cause)
        };
        let settings = serde_json::from_value::<Self>(value.clone())
            .map_err(|error| bad(error.to_string()))?;
        for (key, needs, text) in
            [("worktrees", "{branch}", &settings.worktrees), ("repos", "{name}", &settings.repos)]
        {
            let Some(text) = text else { continue };
            if !text.starts_with("{repo}") && paths::full(text).is_none() {
                return Err(bad(format!("{key} must start with / or ~/")));
            }
            if !text.contains(needs) {
                return Err(bad(format!("{key} needs {needs}, or two {key} collide")));
            }
        }
        Ok(settings)
    }

    pub fn schema() -> Value {
        let schema = schemars::schema_for!(Settings);
        let mut schema = serde_json::to_value(schema).expect("the schema is JSON");
        schema["properties"]["run"]["command"] = true.into();
        schema
    }

    /// The folder for a new worktree of `branch`.
    pub fn worktree(&self, repo: &Repo, branch: &str) -> PathBuf {
        let flat = branch.replace('/', "-");
        if let Some(template) = &self.worktrees {
            let text = template
                .replace("{repo}", &repo.root.to_string_lossy())
                .replace("{name}", &repo.name())
                .replace("{branch}", &flat);
            return paths::full(&text).unwrap_or_else(|| PathBuf::from(text));
        }
        // The last part is short and usually enough.
        let last = branch.rsplit('/').next().unwrap_or(branch);
        let named = |branch: &str| match repo.layout {
            Layout::Container => repo.root.join(branch),
            Layout::Clone | Layout::Bare => {
                repo.root.with_file_name(format!("{}.{branch}", repo.name()))
            }
        };
        let short = named(last);
        if short.symlink_metadata().is_ok() {
            named(&flat)
        } else {
            short
        }
    }

    /// The folder for a repo that is new on this disk. `None` when nothing
    /// says where: no setting, and nothing selected.
    pub fn repo(&self, near: Option<&Item>, owner: Option<&str>, name: &str) -> Option<PathBuf> {
        if let Some(template) = &self.repos {
            let owner = owner.map(str::to_string).or_else(|| owner_of(near?));
            if owner.is_some() || !template.contains("{owner}") {
                let text = template
                    .replace("{owner}", owner.as_deref().unwrap_or_default())
                    .replace("{name}", name);
                return paths::full(&text);
            }
        }
        let near = near?;
        let group = group_of(near)?;
        // Beside `acorn/tidepool`, a repo of `ferry` goes to `ferry/`.
        let in_owner = near.kind == kind::GROUP || near.prefix.is_some();
        match (owner, group.parent()) {
            (Some(owner), Some(parent))
                if in_owner && !super::read::name(&group).eq_ignore_ascii_case(owner) =>
            {
                Some(parent.join(owner).join(name))
            }
            _ => Some(group.join(name)),
        }
    }
}

/// The folder that holds the projects around `near`.
fn group_of(near: &Item) -> Option<PathBuf> {
    let path = PathBuf::from(near.path.as_ref().or_else(|| near.facts.get("repo"))?);
    if near.kind == kind::GROUP {
        return Some(path);
    }
    let project = match Repo::around(&path) {
        Ok(Some(repo)) => repo.root,
        _ => path,
    };
    project.parent().map(Path::to_path_buf)
}

fn owner_of(near: &Item) -> Option<String> {
    if near.kind == kind::GROUP {
        return Some(near.name.clone());
    }
    let prefix = near.prefix.as_deref()?.trim_end_matches('/');
    Some(prefix.rsplit('/').next()?.to_string()).filter(|owner| !owner.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{super::fixture::*, *};
    use serde_json::json;

    // spec: docs/specs/checkouts.md#1
    #[test]
    fn a_worktree_goes_where_its_repo_has_the_others() {
        let desk = Desk::new();
        let clone = repo(&desk.clone_of("acorn/tidepool"));
        let bare = repo(&desk.container_of("acorn/lantern"));
        let usual = Settings::default();
        let own = json!({ "worktrees": "/trees/{name}/{branch}" });
        let own = Settings::read(&own).expect("valid");
        for (settings, repo, branch, place) in [
            (&usual, &clone, "feat/reef", "tidepool.reef"),
            (&usual, &bare, "feat/reef", "lantern/reef"),
            // The short name is taken.
            (&usual, &bare, "fix/main", "lantern/fix-main"),
            (&own, &clone, "feat/reef", "/trees/tidepool/feat-reef"),
        ] {
            assert_eq!(settings.worktree(repo, branch), desk.path("code/acorn").join(place));
        }
    }

    #[test]
    fn a_repo_goes_to_its_owner() {
        let desk = Desk::new();
        let prefix = Some("acorn/".to_string());
        let repo = Item { prefix, ..item(&desk.clone_of("acorn/tidepool"), kind::REPO) };
        let group = item(&desk.path("code/acorn"), kind::GROUP);
        let flat = item(&desk.path("code/loose"), kind::FOLDER);
        let usual = Settings::default();
        let own = Settings::read(&json!({ "repos": "/src/{owner}/{name}" })).expect("valid");
        for (settings, near, owner, place) in [
            (&usual, Some(&repo), None, Some("acorn/new")),
            (&usual, Some(&repo), Some("Acorn"), Some("acorn/new")),
            (&usual, Some(&repo), Some("ferry"), Some("ferry/new")),
            (&usual, Some(&group), None, Some("acorn/new")),
            (&usual, Some(&group), Some("ferry"), Some("ferry/new")),
            (&usual, Some(&flat), Some("ferry"), Some("new")),
            (&usual, None, Some("ferry"), None),
            (&own, None, Some("ferry"), Some("/src/ferry/new")),
            (&own, Some(&repo), None, Some("/src/acorn/new")),
            (&own, None, None, None),
        ] {
            let place = place.map(|place| desk.path("code").join(place));
            assert_eq!(settings.repo(near, owner, "new"), place, "{owner:?}");
        }
    }

    #[test]
    fn mistakes_have_a_name() {
        assert!(Settings::read(&Value::Null).is_ok());
        for (value, part) in [
            (json!({ "worktrees": "trees/{branch}" }), "worktrees"),
            (json!({ "worktrees": "~/trees" }), "{branch}"),
            (json!({ "repos": "~/code" }), "{name}"),
            (json!({ "wt": 1 }), "wt"),
        ] {
            let problem = Settings::read(&value).expect_err("a mistake");
            assert!(problem.to_string().contains(part), "{problem}");
        }
    }
}
