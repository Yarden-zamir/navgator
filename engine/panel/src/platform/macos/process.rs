//! Start the app, or hand the command to the one that runs.

use super::{hotkey, login, socket};
use crate::shell::Request;
use gpui::{
    px, size, App, Bounds, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
};
use navgator_core::{
    host::Host,
    problem::Problem,
    product::Product,
    remote::{self, Reply, SOCKET},
    world::{Place, World},
};
use navgator_mac::world::Mac;
use std::{
    ffi::OsStr,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::{Arc, OnceLock},
    time::Duration,
};

/// The start is over by then, and the first list is there.
const IDLE: Duration = Duration::from_secs(3);

/// `NAME` is the program and `ABOUT` what it is.
const HELP: &str = "\
NAME: ABOUT

Usage: NAME [COMMAND]

Without a command it starts the app, or shows the panel of the running app.

Commands:
  show                  Show the panel
  toggle                Show or hide the panel
  search TEXT           Show the panel with this search
  actions [PATH]        Show the actions for PATH or for the selected item
  create [ID] [PATH]    Create something near PATH
  settings              Show the settings
  quit                  Quit the running app
  start                 Start the app without showing the panel
  login on|off          Start the app by itself when you log in
  --version, --help
";

static CACHE: OnceLock<PathBuf> = OnceLock::new();
static PRODUCT: OnceLock<&'static Product> = OnceLock::new();

/// The one that [`run`] got. A test has none.
pub(super) fn product() -> Option<&'static Product> {
    PRODUCT.get().copied()
}

/// Set at the start of `run`. A test has no app, so it gets the temp folder.
pub(super) fn cache_folder() -> PathBuf {
    CACHE.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("engine"))
}

fn parse(args: &[String]) -> Result<remote::Request, String> {
    let mut args = args.iter().map(String::as_str);
    let request = match args.next() {
        None | Some("show" | "start") => remote::Request::Show,
        Some("toggle") => remote::Request::Toggle,
        Some("search") => {
            remote::Request::Search { text: args.next().ok_or("search needs a text")?.to_string() }
        }
        Some("settings") => remote::Request::Settings,
        Some("quit") => remote::Request::Quit,
        Some("actions") => remote::Request::Actions { path: args.next().map(absolute) },
        Some("create") => remote::Request::Create {
            recipe: args.next().map(str::to_string),
            path: args.next().map(absolute),
        },
        Some(other) => return Err(format!("unknown command {other:?}")),
    };
    match args.next() {
        None => Ok(request),
        Some(extra) => Err(format!("unexpected argument {extra:?}")),
    }
}

/// The app runs in another folder than the shell.
fn absolute(path: &str) -> String {
    // The path may not exist yet.
    let full = std::fs::canonicalize(path).or_else(|_| std::path::absolute(path));
    full.map_or_else(|_| path.to_string(), |path| path.to_string_lossy().into_owned())
}

fn help(product: &Product) -> String {
    HELP.replace("NAME", &program(product)).replace("ABOUT", product.about)
}

fn program(product: &Product) -> String {
    format!("{}-app", product.id)
}

/// Be the app of a product. `start` makes its host, with the plugins that it
/// has.
pub fn run(mac: Mac, start: fn(Arc<Mac>) -> Arc<Host>) -> ExitCode {
    let product = mac.product();
    let name = program(product);
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.first().map(String::as_str) {
        Some("--help" | "-h" | "help") => {
            print!("{}", help(product));
            return ExitCode::SUCCESS;
        }
        Some("--version" | "-V" | "version") => {
            println!("{name} {}", product.version);
            return ExitCode::SUCCESS;
        }
        // Of this app and not of the one that runs, so nobody has to run.
        Some("login") if matches!(&args[1..], [on] if on == "on" || on == "off") => {
            return ended(product, login::set_start_at_login(product, args[1] == "on"));
        }
        _ => {}
    }
    let request = match parse(&args) {
        Ok(request) => request,
        Err(error) => {
            eprintln!("{name}: {error}\n\n{}", help(product));
            return ExitCode::from(2);
        }
    };
    let program = std::env::current_exe().and_then(|program| program.canonicalize());
    let home = std::env::var_os(Mac::own_home(product));
    if let Err(problem) = is_meant(product, program.ok().as_deref(), home.as_deref()) {
        // Without a notification: nobody asked for this one.
        return ended(product, Err(problem));
    }
    let end = begin(mac, start, &args, request);
    if let Err(problem) = &end {
        alert(product, problem);
    }
    ended(product, end)
}

/// A build or a copy that a tool starts must not open the panel of the app that
/// the user works with, or write into its files.
fn is_meant(
    product: &Product,
    program: Option<&Path>,
    home: Option<&OsStr>,
) -> Result<(), Problem> {
    if program.is_some_and(|program| bundle_of(program).is_some())
        || home.is_some_and(|home| !home.is_empty())
    {
        return Ok(());
    }
    Err(Problem::new("This is not the installed app, so it leaves that one and its files alone")
        .because(format!(
            "Set {}=<folder> to try it with files of its own, or install it with {}.",
            Mac::own_home(product),
            product.install
        )))
}

fn ended(product: &Product, end: Result<(), Problem>) -> ExitCode {
    match end {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{}: {problem}", program(product));
            ExitCode::FAILURE
        }
    }
}

fn answered(reply: Reply) -> Result<(), Problem> {
    match reply {
        Reply::Failed(problem) => Err(problem),
        _ => Ok(()),
    }
}

fn begin(
    mac: Mac,
    start: fn(Arc<Mac>) -> Arc<Host>,
    args: &[String],
    request: remote::Request,
) -> Result<(), Problem> {
    let product = mac.product();
    PRODUCT.get_or_init(|| product);
    let mac = Arc::new(mac);
    let cache = CACHE.get_or_init(|| mac.folder(Place::Cache).to_path_buf());
    let socket = cache.join(SOCKET);
    // At login, `start` waits in the background for the key.
    let quiet = args.first().is_some_and(|arg| arg == "start");
    if !quiet {
        if let Some(reply) = socket::send(&socket, &request)? {
            return answered(reply);
        }
        if request == remote::Request::Quit {
            return Ok(());
        }
    }
    let lock = socket.with_extension("lock");
    if quiet && socket::own(&lock)?.is_none() {
        return Ok(());
    }
    if relaunch_from_bundle(args) {
        return Ok(());
    }
    let Some(_ownership) = socket::own(&lock)? else {
        // Another process started a moment ago. Give it time to listen.
        return if quiet { Ok(()) } else { hand_over(&socket, &request) };
    };
    note_crashes(product);
    // The workers of the world wait for their first job and read no variables.
    std::env::set_var("PATH", navgator_mac::run::path());

    // Listen first: the first look at the folders can wait for a permission of
    // macOS, and a later process must find this one meanwhile.
    let (requests, mut incoming) = tokio::sync::mpsc::unbounded_channel();
    if !quiet {
        let first = Request::from_remote(request, Box::new(|_| {}));
        // Ahead of the requests that arrive while the app starts.
        drop(requests.send(first));
    }
    socket::listen(&socket, requests.clone())?;

    let application = gpui_platform::application();
    // A click on the app in Finder or Spotlight while it runs.
    application.on_reopen({
        let requests = requests.clone();
        move |_| drop(requests.send(Request::Show))
    });
    application.run(move |cx: &mut App| {
        // No Dock icon and no menu bar: the panel floats over the other apps.
        cx.set_activation_policy(gpui::ActivationPolicy::Accessory);
        // The first look at the folders can make macOS ask the user. AppKit
        // asks macOS about permissions too when it starts, and would wait for
        // the user then, so it goes first.
        let host = start(mac);
        crate::init(&host.config(), cx);
        super::popup::listen(&host, cx);
        super::pictures::install(Arc::clone(host.world()), &cache_folder(), cx);
        // Those that the app could not remove before it ended.
        std::thread::spawn(super::effects::forget_scripts);
        if let Err(problem) = hotkey::listen(requests) {
            // It starts a program, which can take its time.
            std::thread::spawn(move || alert(product, &problem));
        }
        let options = window_options(cx);
        let opening = cx.open_window(options, move |window, cx| crate::open(host, window, cx));
        cx.spawn(async move |cx| {
            let window = opening.await.expect("the panel opens");
            let shell =
                window.update(cx, |root, _, _| crate::shell(root)).expect("the panel is open");
            let preview = shell.read_with(cx, |shell, _| shell.preview.downgrade());
            cx.spawn(async move |cx| {
                cx.background_executor().timer(IDLE).await;
                // An app that quits by now needs no page.
                let _ = preview.update(cx, |preview, cx| preview.warm_up(cx));
            })
            .detach();
            while let Some(request) = incoming.recv().await {
                let updated = window.update(cx, |_, window, cx| {
                    shell.update(cx, |shell, cx| shell.request(request, window, cx));
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    });
    Ok(())
}

/// macOS keeps a report of a crash, but not what went wrong. Write that down,
/// and what the user had in the panel stays out of it.
fn note_crashes(product: &'static Product) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let seconds = std::time::UNIX_EPOCH.elapsed().map_or(0, |time| time.as_secs());
        let place = info.location().map(ToString::to_string).unwrap_or_default();
        let text = info.payload().downcast_ref::<&str>().map(|text| (*text).to_string());
        let text = text.or_else(|| info.payload().downcast_ref::<String>().cloned());
        // What comes after a ` can be a text of the user.
        let text = text.unwrap_or_default();
        let text = text.split('`').next().unwrap_or_default();
        let version = product.version;
        let note = format!("{seconds} {version} {place}: {text}\n");
        let mut options = std::fs::OpenOptions::new();
        let file =
            options.create(true).append(true).mode(0o600).open(cache_folder().join("crashes"));
        if let Ok(mut file) = file {
            // There is nobody left to tell.
            let _ = file.write_all(note.as_bytes());
        }
        before(info);
    }));
}

/// Send the request to an app that is still starting.
fn hand_over(socket: &Path, request: &remote::Request) -> Result<(), Problem> {
    for _ in 0..50 {
        if let Ok(Some(reply)) = socket::send(socket, request) {
            return answered(reply);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(Problem::new("The running app does not answer"))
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

/// Started from a shell or a script: let macOS start the installed app, so the
/// command returns and the app outlives the terminal. `false` when this
/// process should be the app, which launchd starts directly.
fn relaunch_from_bundle(args: &[String]) -> bool {
    if std::os::unix::process::parent_id() == 1 {
        return false;
    }
    let program = std::env::current_exe().ok();
    let Some(bundle) = program.as_deref().and_then(bundle_of) else {
        return false;
    };
    let mut open = Command::new("/usr/bin/open");
    open.arg("-g").arg(bundle);
    if !args.is_empty() {
        open.arg("--args").args(args);
    }
    open.status().is_ok_and(|status| status.success())
}

/// `/x/Reef.app` for `/x/Reef.app/Contents/MacOS/reef-app`.
pub(super) fn bundle_of(program: &Path) -> Option<&Path> {
    program
        .ancestors()
        .nth(3)
        .filter(|bundle| bundle.extension().is_some_and(|extension| extension == "app"))
}

/// Say why the app cannot start. There is no window yet, and nobody reads the
/// log.
fn alert(product: &Product, problem: &Problem) {
    let shown = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 1 of argv) with title (item 2 of argv)",
            "-e",
            "end run",
            &problem.to_string(),
            product.name,
        ])
        .status();
    if let Err(error) = shown {
        eprintln!("{}: cannot show a notification: {error}", program(product));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/panel.md#16
    #[test]
    fn only_the_installed_app_or_one_with_its_own_files_starts() {
        let (app, build) = ("/x/Reef.app/Contents/MacOS/reef-app", "/x/target/debug/reef-app");
        for (program, home, starts) in [
            (Some(app), None, true),
            (Some(build), Some("/tmp/reef"), true),
            (Some(build), None, false),
            (Some(build), Some(""), false),
            (Some("/tmp/reef-app"), None, false),
            (None, None, false),
        ] {
            let end = is_meant(&Product::BARE, program.map(Path::new), home.map(OsStr::new));
            assert_eq!(end.is_ok(), starts, "{program:?} {home:?}");
            assert!(end.err().is_none_or(|why| why.to_string().contains("ENGINE_HOME=<folder>")));
        }
    }

    #[test]
    fn the_command_line_becomes_a_request() {
        use remote::Request::*;
        let text = |text: &str| Some(text.to_string());
        for (line, request) in [
            ("", Some(Show)),
            ("start", Some(Show)),
            ("toggle", Some(Toggle)),
            ("search tide", Some(Search { text: "tide".to_string() })),
            ("search", None),
            ("actions /", Some(Actions { path: text("/") })),
            ("create worktree /", Some(Create { recipe: text("worktree"), path: text("/") })),
            ("settings", Some(Settings)),
            ("quit", Some(Quit)),
            ("quit now", None),
            ("dance", None),
        ] {
            let args = line.split_whitespace().map(str::to_string).collect::<Vec<_>>();
            assert_eq!(parse(&args).ok(), request, "{line}");
        }
        let path = absolute("not/there");
        assert!(path.starts_with('/') && path.ends_with("/not/there"), "{path}");
        for (program, app) in [
            ("/x/Reef.app/Contents/MacOS/reef-app", Some("/x/Reef.app")),
            ("/x/target/release/reef-app", None),
        ] {
            assert_eq!(bundle_of(Path::new(program)), app.map(Path::new));
        }
    }
}
