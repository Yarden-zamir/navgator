#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    navgator_app::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {}
