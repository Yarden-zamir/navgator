//! The keys of a `[[sources]]` entry for folders.

use crate::files::paths;
use navgator_core::problem::Problem;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Entry {
    /// A folder with projects, one project, or a file, such as ~/code.
    #[schemars(title = "Folder")]
    path: String,
    /// How many levels to list. 0 is the folder itself. Without it, navgator
    /// looks for repos, at most 4 levels deep.
    #[serde(default)]
    #[schemars(title = "Levels")]
    depth: Option<usize>,
    /// Names or paths to leave out, such as "archive", "*.old" or "~/code/tmp".
    #[serde(default)]
    #[schemars(title = "Leave out")]
    hide: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub path: PathBuf,
    pub depth: Option<usize>,
    hide: Vec<String>,
}

impl Options {
    pub fn read(value: &Value) -> Result<Self, Problem> {
        let bad = |cause: String| {
            Problem::new("A folder source in the config has a mistake").because(cause)
        };
        let entry = serde_json::from_value::<Entry>(value.clone())
            .map_err(|error| bad(error.to_string()))?;
        let path = paths::full(&entry.path)
            .ok_or_else(|| bad(format!("{:?} must start with / or ~/", entry.path)))?;
        let hide = entry.hide.iter().map(|text| match paths::full(text) {
            Some(path) => path.to_string_lossy().into_owned(),
            None => text.trim_matches('/').to_string(),
        });
        Ok(Self {
            path,
            depth: entry.depth,
            hide: hide.collect(),
        })
    }

    pub fn schema() -> Value {
        let schema = schemars::schema_for!(Entry);
        let mut schema = serde_json::to_value(schema).expect("the schema is JSON");
        schema["properties"]["path"]["suggest"] = true.into();
        schema
    }

    /// Look a few levels into this folder.
    pub fn below(path: PathBuf, depth: usize) -> Self {
        Self {
            path,
            depth: Some(depth),
            hide: Vec::new(),
        }
    }

    pub fn hides(&self, path: &Path, name: &str) -> bool {
        self.hide.iter().any(|hide| {
            if hide.starts_with('/') {
                like(hide, &path.to_string_lossy())
            } else {
                like(hide, name)
            }
        })
    }
}

/// `*` stands for anything.
fn like(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts = parts.collect::<Vec<_>>();
    let Some(last) = parts.pop() else {
        return rest.is_empty();
    };
    for part in parts {
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_and_paths_can_hide() {
        let options = json!({ "path": "/code", "hide": ["old", "*.tmp", "/code/a/*"] });
        let options = Options::read(&options).expect("valid");
        for (path, hidden) in [
            ("/code/old", true),
            ("/code/older", false),
            ("/code/x.tmp", true),
            ("/code/a/b", true),
            ("/code/b/a", false),
        ] {
            let path = Path::new(path);
            assert_eq!(options.hides(path, &read_name(path)), hidden, "{path:?}");
        }
        assert!(like("a*b*c", "a--b--c") && !like("a*b*c", "a--c--b"));
    }

    fn read_name(path: &Path) -> String {
        crate::git::read::name(path)
    }

    #[test]
    fn mistakes_have_a_name() {
        for (value, part) in [
            (json!({}), "path"),
            (json!({ "path": "code" }), "~/"),
            (json!({ "path": "~/code", "deep": 2 }), "deep"),
        ] {
            let problem = Options::read(&value).expect_err("a mistake");
            assert!(problem.to_string().contains(part), "{problem}");
        }
    }
}
