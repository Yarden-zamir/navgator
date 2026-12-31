//! The app of navgator: the panel of the engine with the plugins of the launcher.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    if let Some(done) = navgator_plugins::picture_text::helper() {
        return done;
    }
    navgator_panel::run(navgator_plugins::mac(), navgator_plugins::start)
}

#[cfg(not(target_os = "macos"))]
fn main() {}
