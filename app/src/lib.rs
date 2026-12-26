//! `navgator-app`: the navigator as a native macOS panel. It reads the same
//! config, caches, tags and usage history as the terminal UI.

pub mod keys;
pub mod navigator;
pub mod platform;
pub mod readme;
pub mod schema;
pub mod settings_view;
#[path = "platform/macos/site/mod.rs"]
pub mod site;
pub mod theme;
pub mod view;

use gpui::{
    prelude::*, px, size, App, Bounds, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions,
};
use gpui_component::Root;
use navgator::engine::Engine;
use navigator::{Navigator, Request};
use std::process::ExitCode;

const HELP: &str = "\
navgator-app: the navgator project navigator as a macOS panel

Usage: navgator-app [COMMAND]

Without a command it starts the app, or shows the panel of the running app.

Commands:
  show                    Show the panel
  toggle                  Show or hide the panel
  actions [PATH]          Open the action picker for PATH or the first result
  create [RECIPE] [PATH]  Open the create picker or one recipe
  settings                Open the settings
  quit                    Quit the running app
  start                   Start the app without showing the panel
  --version, --help
";

pub fn run() -> ExitCode {
    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.first().map(String::as_str) {
        Some("--help" | "-h" | "help") => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Some("--version" | "-V" | "version") => {
            println!("navgator-app {}", navgator::VERSION);
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    // At login, `start` waits in the background for the hotkey.
    let quiet = args == ["start"];
    if quiet {
        args.clear();
    }
    let mut args = platform::with_absolute_paths(args);
    let request = match Request::parse(&args) {
        Ok(request) => request,
        Err(error) => {
            eprintln!("navgator-app: {error}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    if !quiet {
        match platform::send_to_running(&args) {
            Ok(true) => return ExitCode::SUCCESS,
            Ok(false) => {}
            Err(error) => {
                eprintln!("navgator-app: {error}");
                return ExitCode::FAILURE;
            }
        }
        if request == Request::Quit {
            return ExitCode::SUCCESS;
        }
    }
    if quiet {
        // `open` shows the panel of an app that runs already.
        if matches!(platform::become_the_app(), Ok(None)) {
            return ExitCode::SUCCESS;
        }
        args.push("start".to_string());
    }
    if platform::relaunch_from_bundle(&args) {
        return ExitCode::SUCCESS;
    }
    let _ownership = match platform::become_the_app() {
        Ok(Some(ownership)) => ownership,
        // Another process started a moment ago. Give it time to listen.
        Ok(None) => {
            return if quiet {
                ExitCode::SUCCESS
            } else {
                hand_over(&args)
            }
        }
        Err(error) => {
            eprintln!("navgator-app: {error}");
            return ExitCode::FAILURE;
        }
    };
    extend_path();

    // Listen first: the first read of the folders can wait for a macOS
    // permission prompt, and a later process must find this one meanwhile.
    let (requests, mut incoming) = tokio::sync::mpsc::unbounded_channel();
    if !quiet {
        // Ahead of the requests that arrive while the app starts.
        requests.send(request).expect("the receiver exists");
    }
    if let Err(error) = platform::listen(requests.clone()) {
        eprintln!("navgator-app: {error}");
        return ExitCode::FAILURE;
    }
    let engine = match Engine::start(Vec::new()) {
        Ok(engine) => engine,
        Err(error) => {
            eprintln!("navgator-app: {error}");
            platform::alert(&error);
            return ExitCode::FAILURE;
        }
    };

    let application = gpui_platform::application();
    // A click on the app in Finder or Spotlight while it runs.
    application.on_reopen({
        let requests = requests.clone();
        move |_| {
            let _ = requests.send(Request::Show);
        }
    });
    application.run(move |cx: &mut App| {
        // No Dock icon and no menu bar: the panel floats over the other apps.
        cx.set_activation_policy(gpui::ActivationPolicy::Accessory);
        let settings = engine.settings();
        init(&settings, cx);
        platform::listen_for_hotkey(requests);
        if let Err(error) = platform::set_hotkey(settings.app.hotkey) {
            platform::alert(&error);
        }

        let opening = cx.open_window(window_options(cx), move |window, cx| {
            let view = cx.new(|cx| Navigator::new(engine, window, cx));
            cx.new(|cx| Root::new(view, window, cx))
        });
        cx.spawn(async move |cx| {
            let window = opening.await.expect("the panel opens");
            let navigator = window
                .update(cx, |root, _, _| root.view().clone().downcast::<Navigator>())
                .expect("the panel is open")
                .expect("the panel shows the navigator");
            let keys = cx.update(|cx| Navigator::intercept_keys(&navigator.downgrade(), cx));
            while let Some(request) = incoming.recv().await {
                let updated = window.update(cx, |_, window, cx| {
                    navigator.update(cx, |navigator, cx| navigator.request(request, window, cx));
                });
                if updated.is_err() {
                    break;
                }
            }
            drop(keys);
        })
        .detach();
    });
    ExitCode::SUCCESS
}

/// Send the request to an app that is still starting.
fn hand_over(args: &[String]) -> ExitCode {
    for _ in 0..50 {
        if platform::send_to_running(args) == Ok(true) {
            return ExitCode::SUCCESS;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    eprintln!("navgator-app: the running app does not answer");
    ExitCode::FAILURE
}

/// Set up the component library, the fonts and the colors.
pub fn init(settings: &navgator::engine::Settings, cx: &mut App) {
    gpui_component::init(cx);
    theme::load_fonts(cx);
    theme::Palette::for_settings(settings.app.theme, settings).install(cx);
}

fn window_options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(640.)),
            cx,
        ))),
        titlebar: None,
        focus: false,
        show: false,
        is_movable: true,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

/// launchd starts apps with a bare PATH. Add the folders where git, gh, erd
/// and the user's own tools live.
fn extend_path() {
    let current = std::env::var("PATH").unwrap_or_default();
    let mut parts = current
        .split(':')
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    let home = std::env::var("HOME").unwrap_or_default();
    for extra in [
        "/opt/homebrew/bin".to_string(),
        "/usr/local/bin".to_string(),
        format!("{home}/.local/bin"),
        format!("{home}/.cargo/bin"),
        format!("{home}/.bun/bin"),
    ] {
        if !parts.contains(&extra) {
            parts.push(extra);
        }
    }
    // Runs before any other thread starts.
    std::env::set_var("PATH", parts.join(":"));
}
