//! Where the apps of this Mac are.

use crate::paths;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSString;
use std::path::PathBuf;

/// The path as the user writes it: `~` is the home folder.
pub fn full_path(path: &str) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            paths::home().join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(path),
    }
}

/// An app from its bundle id, name or path.
pub fn find(app: &str) -> Option<PathBuf> {
    if app.contains('/') {
        return Some(full_path(app)).filter(|path| path.is_dir());
    }
    let by_id = NSWorkspace::sharedWorkspace()
        .URLForApplicationWithBundleIdentifier(&NSString::from_str(app));
    if let Some(path) = by_id.and_then(|url| url.path()) {
        return Some(path.to_string().into());
    }
    let name = format!("{}.app", app.trim_end_matches(".app"));
    [
        "/Applications",
        "~/Applications",
        "/System/Applications",
        "/System/Applications/Utilities",
        "/System/Library/CoreServices",
    ]
    .iter()
    .map(|folder| full_path(folder).join(&name))
    .find(|path| path.is_dir())
}
