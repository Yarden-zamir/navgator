//! Start at login: a file that tells launchd to open the installed app.

use super::panel::is_offscreen;
use navgator_core::{problem::Problem, product::Product};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// What a test turned on. It must not touch the login of this Mac.
static PRETEND: AtomicBool = AtomicBool::new(false);

/// The name of the bundle.
fn file(name: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(home.join(format!("Library/LaunchAgents/{name}.plist")))
}

/// The installed app that runs now. A build in a target folder is none.
fn app() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    super::process::bundle_of(&program).map(Path::to_path_buf)
}

/// `None` when this is no installed app, so there is nothing to start.
pub fn starts_at_login(product: &Product) -> Option<bool> {
    if is_offscreen() {
        return Some(PRETEND.load(Ordering::SeqCst));
    }
    app()?;
    Some(file(product.bundle)?.is_file())
}

pub fn set_start_at_login(product: &Product, on: bool) -> Result<(), Problem> {
    if is_offscreen() {
        PRETEND.store(on, Ordering::SeqCst);
        return Ok(());
    }
    let bad = |cause: String| Problem::new("Cannot change what starts at login").because(cause);
    let (Some(file), Some(app)) = (file(product.bundle), app()) else {
        return Err(bad(format!("Only the installed {}.app can start by itself.", product.name)));
    };
    write(&file, product.bundle, on.then_some(app.as_path()))
        .map_err(|error| bad(error.to_string()))
}

fn write(file: &Path, name: &str, app: Option<&Path>) -> std::io::Result<()> {
    let Some(app) = app else {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    };
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(file, plist(name, &app.to_string_lossy()))
}

fn plist(name: &str, app: &str) -> String {
    let app = app.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{name}</string>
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
    use crate::desk::Desk;

    #[test]
    fn the_file_comes_and_goes() {
        let (desk, app) = (Desk::new(), "/Apps/R&D <new>/Reef.app");
        let file = desk.path("LaunchAgents/nav.plist");
        write(&file, "reef", Some(Path::new(app))).unwrap();
        for (key, value) in [
            ("ProgramArguments", "5"),
            ("ProgramArguments.0", "/usr/bin/open"),
            ("ProgramArguments.2", app),
            ("ProgramArguments.4", "start"),
            ("RunAtLoad", "true"),
        ] {
            let mut plutil = std::process::Command::new("/usr/bin/plutil");
            let said = plutil.args(["-extract", key, "raw"]).arg(&file).output().unwrap();
            assert_eq!(String::from_utf8(said.stdout).unwrap().trim(), value, "{key}");
        }
        // The second time, it is gone already.
        for _ in 0..2 {
            write(&file, "reef", None).unwrap();
            assert!(!file.exists());
        }
    }
}
