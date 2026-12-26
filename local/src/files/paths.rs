//! Paths as people write and read them.

use std::{
    env,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

/// `~/code` as a full path. `None` when it does not start at the top.
pub fn full(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    let path = match text.strip_prefix('~') {
        Some("") => home(),
        Some(rest) => home().join(rest.strip_prefix('/')?),
        None => PathBuf::from(text),
    };
    path.is_absolute().then_some(path)
}

/// `~/code` for a folder in the home folder.
pub fn show(path: &Path) -> String {
    match path.strip_prefix(home()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// Without links, also for something that does not exist (any more).
pub fn real(path: &Path) -> PathBuf {
    if let Ok(path) = path.canonicalize() {
        return path;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real(parent).join(name),
        _ => path.to_path_buf(),
    }
}

/// "3 repos", "1 repo".
pub fn count(number: usize, one: &str) -> String {
    let end = match one {
        "branch" if number != 1 => "es",
        _ if number != 1 => "s",
        _ => "",
    };
    format!("{number} {one}{end}")
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs() as i64)
}

/// "3 days ago".
pub fn ago(time: i64) -> String {
    let seconds = now().saturating_sub(time);
    let (size, word) = match seconds {
        ..60 => return "now".to_string(),
        60..3_600 => (60, "minute"),
        3_600..86_400 => (3_600, "hour"),
        86_400..604_800 => (86_400, "day"),
        604_800..2_592_000 => (604_800, "week"),
        2_592_000..31_536_000 => (2_592_000, "month"),
        _ => (31_536_000, "year"),
    };
    format!("{} ago", count((seconds / size) as usize, word))
}
