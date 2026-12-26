//! Start at login: a file that tells launchd to open the installed app.

use super::panel::is_offscreen;
use navgator_core::problem::Problem;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// `scripts/install-app.sh --login` writes the same file.
const NAME: &str = "com.yarden-zamir.navgator";

/// What a test turned on. It must not touch the login of this Mac.
static PRETEND: AtomicBool = AtomicBool::new(false);

fn file() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(home.join(format!("Library/LaunchAgents/{NAME}.plist")))
}

/// The installed app that runs now. A build in a target folder is none.
fn app() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    super::process::bundle_of(&program).map(Path::to_path_buf)
}

/// `None` when this is no installed app, so there is nothing to start.
pub fn starts_at_login() -> Option<bool> {
    if is_offscreen() {
        return Some(PRETEND.load(Ordering::SeqCst));
    }
    app()?;
    Some(file()?.is_file())
}

pub fn set_start_at_login(on: bool) -> Result<(), Problem> {
    if is_offscreen() {
        PRETEND.store(on, Ordering::SeqCst);
        return Ok(());
    }
    let bad = |cause: String| Problem::new("Cannot change what starts at login").because(cause);
    let (Some(file), Some(app)) = (file(), app()) else {
        return Err(bad(
            "Only the installed Navgator.app can start by itself.".to_string()
        ));
    };
    write(&file, on.then_some(app.as_path())).map_err(|error| bad(error.to_string()))
}

fn write(file: &Path, app: Option<&Path>) -> std::io::Result<()> {
    let Some(app) = app else {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    };
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(file, plist(&app.to_string_lossy()))
}

fn plist(app: &str) -> String {
    let app = app
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{NAME}</string>
  <key>ProgramArguments</key>
  <array>
    <string>/usr/bin/open</string>
    <string>-g</string>
    <string>{app}</string>
    <string>--args</string>
    <string>start</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>LimitLoadToSessionType</key><string>Aqua</string>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_comes_and_goes() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("LaunchAgents/nav.plist");
        write(&file, Some(Path::new("/Apps/R&D/Navgator.app"))).expect("it writes");
        let text = fs::read_to_string(&file).expect("it is there");
        assert!(text.contains("<string>/Apps/R&amp;D/Navgator.app</string>"));
        let valid = std::process::Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(&file)
            .output()
            .expect("plutil runs");
        assert!(valid.status.success(), "{valid:?}");
        write(&file, None).expect("it goes");
        write(&file, None).expect("it may be gone already");
        assert!(!file.exists());
    }
}
