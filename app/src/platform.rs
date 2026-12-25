//! What the app needs from macOS and from the disk outside the navigator:
//! the panel frame, the system-wide hotkey, terminal windows, the socket for
//! a second process, and the saved panel sizes.

use crate::navigator::Request;
use crossterm::event::{KeyCode, KeyModifiers};
use gator::keymap::KeyChord;
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::{App, Window};
use navgator::actions::RunnableAction;
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSEvent, NSScreen, NSView, NSWindow, NSWorkspace};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    fs,
    io::{Read, Write},
    net::Shutdown,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};
use tokio::sync::mpsc::UnboundedSender;

const APP: &str = "navgator";

// -------------------------------------------------------------- the panel

fn native_window(window: &Window) -> Option<Retained<NSWindow>> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: gpui owns this view for as long as `window` lives, and gpui
    // windows exist only on the main thread.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    view.window()
}

static OFFSCREEN: AtomicBool = AtomicBool::new(false);

/// Tests call this first: from then on nothing here moves, shows or hides a
/// window, so a test can never appear on the screen of the person working.
pub fn stay_offscreen() {
    OFFSCREEN.store(true, Ordering::SeqCst);
}

/// Put the panel on the screen and give it the keyboard.
pub fn bring_up(window: &mut Window, cx: &mut App) {
    if OFFSCREEN.load(Ordering::SeqCst) {
        return;
    }
    place(window, cx);
    window.activate_window();
}

/// Fill the screen that has the pointer.
fn place(window: &mut Window, cx: &mut App) {
    let Some(marker) = MainThreadMarker::new() else {
        return;
    };
    let pointer = NSEvent::mouseLocation();
    let screens = NSScreen::screens(marker);
    let Some(screen) = screens
        .iter()
        .find(|screen| contains(screen.frame(), pointer))
        .or_else(|| NSScreen::mainScreen(marker))
    else {
        return;
    };
    if let Some(native) = native_window(window) {
        // `hide` may have hidden the whole app.
        NSApplication::sharedApplication(marker).unhideWithoutActivation();
        let frame = usable(
            screen.frame(),
            screen.visibleFrame(),
            screen.safeAreaInsets().top,
        );
        native.setFrame_display(frame, true);
        // gpui is busy with this update and misses the resize.
        window.defer(cx, |window, cx| window.bounds_changed(cx));
    }
}

fn contains(frame: NSRect, point: NSPoint) -> bool {
    (frame.origin.x..frame.origin.x + frame.size.width).contains(&point.x)
        && (frame.origin.y..frame.origin.y + frame.size.height).contains(&point.y)
}

/// The screen below the menu bar and the camera notch. macOS moves a taller
/// panel down, so its footer would leave the screen.
fn usable(screen: NSRect, visible: NSRect, notch: f64) -> NSRect {
    let top =
        (visible.origin.y + visible.size.height).min(screen.origin.y + screen.size.height - notch);
    NSRect::new(
        screen.origin,
        NSSize::new(screen.size.width, top - screen.origin.y),
    )
}

pub fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Take the panel off the screen. It is a non-activating panel, so the app
/// that had the keyboard before gets it back.
pub fn hide(window: &Window) {
    if OFFSCREEN.load(Ordering::SeqCst) {
        return;
    }
    if let Some(native) = native_window(window) {
        native.orderOut(None);
    }
    // Finder and Spotlight activate the app, unlike the hotkey. Without a
    // window it would keep the keyboard, so hide it to pass that on.
    if let Some(marker) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(marker);
        if app.isActive() {
            app.hide(None);
        }
    }
}

// -------------------------------------------------------------- the hotkey

struct Hotkeys {
    manager: GlobalHotKeyManager,
    current: Option<(KeyChord, HotKey)>,
}

thread_local! {
    static HOTKEYS: RefCell<Option<Hotkeys>> = const { RefCell::new(None) };
}

/// Start to listen for the system-wide hotkey. Call once, on the main thread.
pub fn listen_for_hotkey(requests: UnboundedSender<Request>) {
    match GlobalHotKeyManager::new() {
        Ok(manager) => HOTKEYS.set(Some(Hotkeys {
            manager,
            current: None,
        })),
        Err(error) => eprintln!("navgator-app: no system-wide hotkey: {error}"),
    }
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state == HotKeyState::Pressed {
            // A closed channel means the app quits.
            let _ = requests.send(Request::Toggle);
        }
    }));
}

/// Register `chord` in place of the current hotkey. When macOS refuses it, the
/// current one stays.
pub fn set_hotkey(chord: Option<KeyChord>) -> Result<(), String> {
    HOTKEYS.with_borrow_mut(|hotkeys| {
        let Some(hotkeys) = hotkeys else {
            return Ok(());
        };
        if hotkeys.current.map(|(current, _)| current) == chord {
            return Ok(());
        }
        let next = match chord {
            None => None,
            Some(chord) => {
                let hotkey = system_hotkey(chord).and_then(|hotkey| {
                    hotkeys
                        .manager
                        .register(hotkey)
                        .map(|()| hotkey)
                        .map_err(|error| error.to_string())
                });
                let hotkey = hotkey.map_err(|error| {
                    let kept = hotkeys
                        .current
                        .map_or_else(String::new, |(old, _)| format!(" {old} still works."));
                    format!("The hotkey {chord} is not available: {error}.{kept}")
                })?;
                Some((chord, hotkey))
            }
        };
        if let Some((_, old)) = std::mem::replace(&mut hotkeys.current, next) {
            hotkeys
                .manager
                .unregister(old)
                .map_err(|error| format!("Cannot release the old hotkey: {error}"))?;
        }
        Ok(())
    })
}

fn system_hotkey(chord: KeyChord) -> Result<HotKey, String> {
    let key = match chord.code {
        KeyCode::Char(' ') => "Space".to_string(),
        KeyCode::Char(letter) if letter.is_ascii_alphabetic() => {
            format!("Key{}", letter.to_ascii_uppercase())
        }
        KeyCode::Char(digit) if digit.is_ascii_digit() => format!("Digit{digit}"),
        KeyCode::Char('`') => "Backquote".to_string(),
        KeyCode::Char('-') => "Minus".to_string(),
        KeyCode::Char('=') => "Equal".to_string(),
        KeyCode::Char('[') => "BracketLeft".to_string(),
        KeyCode::Char(']') => "BracketRight".to_string(),
        KeyCode::Char('\\') => "Backslash".to_string(),
        KeyCode::Char(';') => "Semicolon".to_string(),
        KeyCode::Char('\'') => "Quote".to_string(),
        KeyCode::Char(',') => "Comma".to_string(),
        KeyCode::Char('.') => "Period".to_string(),
        KeyCode::Char('/') => "Slash".to_string(),
        KeyCode::Enter => "Enter".to_string(),
        KeyCode::Tab => "Tab".to_string(),
        KeyCode::Esc => "Escape".to_string(),
        KeyCode::Up => "ArrowUp".to_string(),
        KeyCode::Down => "ArrowDown".to_string(),
        KeyCode::Left => "ArrowLeft".to_string(),
        KeyCode::Right => "ArrowRight".to_string(),
        KeyCode::F(number) => format!("F{number}"),
        _ => return Err("macOS cannot register this key".to_string()),
    };
    let plain = !chord
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    if plain && !matches!(chord.code, KeyCode::F(_)) {
        return Err("it needs ctrl, alt or super, or no other app gets the key".to_string());
    }
    let mut parts = Vec::new();
    for (modifier, name) in [
        (KeyModifiers::CONTROL, "control"),
        (KeyModifiers::ALT, "alt"),
        (KeyModifiers::SHIFT, "shift"),
        (KeyModifiers::SUPER, "super"),
    ] {
        if chord.modifiers.contains(modifier) {
            parts.push(name.to_string());
        }
    }
    parts.push(key);
    parts
        .join("+")
        .parse()
        .map_err(|error| format!("{error:?}"))
}

// ---------------------------------------------------------------- terminal

/// Run a command in a new terminal window instead of without a terminal.
pub fn in_terminal(
    runnable: RunnableAction,
    template: Option<&[String]>,
) -> Result<RunnableAction, String> {
    let RunnableAction::Command {
        command,
        args,
        current_dir,
    } = runnable
    else {
        return Ok(runnable);
    };
    terminal_window(&script(&command, &args, current_dir.as_deref()), template)
}

/// A new terminal window with the user's shell in `folder`: what `navigate`
/// does for a terminal that is already open.
pub fn shell_in(folder: &str, template: Option<&[String]>) -> Result<RunnableAction, String> {
    terminal_window(&shell_script(folder), template)
}

fn terminal_window(contents: &str, template: Option<&[String]>) -> Result<RunnableAction, String> {
    let script = write_script(contents)?;
    let default;
    let template = match template {
        Some(template) => template,
        None => {
            default = default_terminal();
            &default
        }
    };
    let mut parts = template
        .iter()
        .map(|part| part.replace("{script}", &script.to_string_lossy()));
    let command = parts.next().ok_or("app.terminal is empty")?;
    Ok(RunnableAction::Command {
        command,
        args: parts.collect(),
        current_dir: None,
    })
}

fn default_terminal() -> Vec<String> {
    let parts: &[&str] = if Path::new("/Applications/Ghostty.app").exists() {
        &["open", "-na", "Ghostty", "--args", "-e", "{script}"]
    } else {
        &["open", "-a", "Terminal", "{script}"]
    };
    parts.iter().map(ToString::to_string).collect()
}

/// A script that removes itself, then runs the command in a login shell, so
/// tools from the user's PATH work.
fn write_script(contents: &str) -> Result<PathBuf, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = gator::xdg::cache_dir(APP).join("terminal");
    let path = folder.join(format!(
        "{}-{}.command",
        process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));

    fs::create_dir_all(&folder)
        .and_then(|()| fs::write(&path, contents))
        .and_then(|()| fs::set_permissions(&path, fs::Permissions::from_mode(0o700)))
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    Ok(path)
}

fn shell_script(folder: &str) -> String {
    format!(
        "#!/bin/zsh -l\nrm -f -- \"$0\"\ncd -- {} || {{ read -r; exit 1; }}\nexec \"${{SHELL:-/bin/zsh}}\" -l\n",
        shell_quote(folder)
    )
}

fn script(command: &str, args: &[String], dir: Option<&Path>) -> String {
    let line = std::iter::once(command)
        .chain(args.iter().map(String::as_str))
        .map(shell_quote)
        .collect::<Vec<_>>()
        .join(" ");
    let cd = dir.map_or_else(String::new, |dir| {
        format!(
            "cd -- {} || {{ read -r; exit 1; }}\n",
            shell_quote(&dir.to_string_lossy())
        )
    });
    // Keep the window open after an error, so its text can be read.
    format!(
        "#!/bin/zsh -li\nrm -f -- \"$0\"\n{cd}{line}\ncode=$?\nif (( code )); then\n  print \"\\nExited with $code. Press Return to close.\"\n  read -r\nfi\nexit $code\n"
    )
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

// ------------------------------------------------------ one running process

/// A shell can change TMPDIR and the XDG folders, and macOS cleans the
/// temporary folder, so the socket sits at a place that only HOME decides.
fn socket_path() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join("Library/Application Support/navgator/app.sock")
}

impl Request {
    /// Parse command line arguments, which the socket carries one per line.
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut args = args.iter().map(String::as_str);
        let request = match args.next() {
            None | Some("show") => Request::Show,
            Some("toggle") => Request::Toggle,
            Some("actions") => Request::Actions(args.next().map(absolute)),
            Some("create") => Request::Create {
                recipe: args.next().map(str::to_string),
                path: args.next().map(absolute),
            },
            Some("settings") => Request::Settings,
            Some("quit") => Request::Quit,
            Some(other) => return Err(format!("unknown command {other:?}")),
        };
        match args.next() {
            None => Ok(request),
            Some(extra) => Err(format!("unexpected argument {extra:?}")),
        }
    }
}

fn absolute(path: &str) -> String {
    // A path that a recipe will create does not exist yet.
    let resolved = fs::canonicalize(path).or_else(|_| std::path::absolute(path));
    resolved.map_or_else(
        |_| path.to_string(),
        |path| path.to_string_lossy().into_owned(),
    )
}

/// The answer to a request that the app took. Any other answer is an error.
const RECEIVED: &str = "ok";

/// Resolve paths in the shell's folder: the app has another one.
pub fn with_absolute_paths(args: Vec<String>) -> Vec<String> {
    match args.as_slice() {
        [command, path] if command == "actions" => vec![command.clone(), absolute(path)],
        [command, recipe, path] if command == "create" => {
            vec![command.clone(), recipe.clone(), absolute(path)]
        }
        _ => args,
    }
}

/// Hand the request to the running app: `Ok(true)` when it took the request,
/// `Ok(false)` when no app runs.
pub fn send_to_running(args: &[String]) -> Result<bool, String> {
    let text = if args.is_empty() {
        "show".to_string()
    } else {
        args.join("\n")
    };
    match send(&socket_path(), &text) {
        Ok(answer) if answer == RECEIVED => Ok(true),
        Ok(answer) if answer.is_empty() => Err("the app closed the connection".to_string()),
        Ok(answer) => Err(answer),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            Ok(false)
        }
        Err(error) => Err(format!("the running app does not answer: {error}")),
    }
}

/// The right to be the one running app. The system releases it when the
/// process ends, also after a crash.
pub struct Ownership(#[allow(dead_code)] fs::File);

/// `None` when another process is the app.
pub fn become_the_app() -> Result<Option<Ownership>, String> {
    own(&socket_path().with_extension("lock"))
}

fn own(path: &Path) -> Result<Option<Ownership>, String> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)
            .map_err(|error| format!("cannot create {}: {error}", folder.display()))?;
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Ownership(file))),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(error)) => {
            Err(format!("cannot lock {}: {error}", path.display()))
        }
    }
}

fn send(socket: &Path, text: &str) -> std::io::Result<String> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(text.as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer)
}

/// Started from a shell or a script: let macOS start the installed app, so the
/// command returns and the app outlives the terminal. Returns false when this
/// process should be the app, which launchd starts directly.
pub fn relaunch_from_bundle(args: &[String]) -> bool {
    if std::os::unix::process::parent_id() == 1 {
        return false;
    }
    let Some(bundle) = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(bundle_of)
        .map(Path::to_path_buf)
    else {
        return false;
    };
    let mut open = process::Command::new("/usr/bin/open");
    open.arg("-g").arg(bundle);
    if !args.is_empty() {
        open.arg("--args").args(args);
    }
    open.status().is_ok_and(|status| status.success())
}

/// `/x/Navgator.app` for `/x/Navgator.app/Contents/MacOS/navgator-app`.
fn bundle_of(executable: &Path) -> Option<&Path> {
    executable.ancestors().nth(3).filter(|bundle| {
        bundle
            .extension()
            .is_some_and(|extension| extension == "app")
    })
}

/// Tell the user about an error that keeps the app from starting. There is
/// no window yet, and nobody reads the log.
pub fn alert(message: &str) {
    let shown = process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "display notification (item 1 of argv) with title \"Navgator cannot start\"",
            "-e",
            "end run",
            message,
        ])
        .status();
    if let Err(error) = shown {
        eprintln!("navgator-app: cannot show a notification: {error}");
    }
}

/// Accept requests from later processes.
pub fn listen(requests: UnboundedSender<Request>) -> Result<(), String> {
    listen_on(&socket_path(), requests)
}

fn listen_on(path: &Path, requests: UnboundedSender<Request>) -> Result<(), String> {
    // This process owns the app, so an old socket file is a leftover.
    if let Err(error) = fs::remove_file(path) {
        if error.kind() != std::io::ErrorKind::NotFound {
            return Err(format!("cannot remove {}: {error}", path.display()));
        }
    }
    let listener = UnixListener::bind(path)
        .map_err(|error| format!("cannot listen on {}: {error}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("cannot protect {}: {error}", path.display()))?;
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let answer = match receive(&mut stream) {
                Ok(request) => {
                    if requests.send(request).is_err() {
                        return;
                    }
                    RECEIVED.to_string()
                }
                Err(error) => error,
            };
            // A sender that is gone needs no answer.
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    Ok(())
}

fn receive(stream: &mut UnixStream) -> Result<Request, String> {
    const LIMIT: u64 = 16 * 1024;
    // macOS refuses a timeout on a stream that the sender already closed; its
    // text is complete then, so the read cannot wait.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let mut text = String::new();
    stream
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(|error| format!("cannot read the request: {error}"))?;
    if text.len() as u64 > LIMIT {
        return Err("the request is too long".to_string());
    }
    if text.is_empty() {
        return Err("the request is empty".to_string());
    }
    Request::parse(&text.lines().map(str::to_string).collect::<Vec<_>>())
}

// ------------------------------------------------------------- saved sizes

/// Where the lines between the panels sit, as fractions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Splits {
    pub columns: f32,
    pub rows: f32,
    /// The same for a wide page, which has the details beside the files.
    pub wide_columns: f32,
    pub wide_rows: f32,
}

impl Default for Splits {
    fn default() -> Self {
        Self {
            columns: 0.34,
            rows: 0.5,
            wide_columns: 0.26,
            wide_rows: 0.4,
        }
    }
}

impl Splits {
    pub fn load() -> Self {
        gator::xdg::state_file(APP, "app.json")
            .ok()
            .and_then(|path| gator::xdg::read_json_opt::<Self>(&path))
            .map(|splits| Self {
                columns: splits.columns.clamp(0.2, 0.7),
                rows: splits.rows.clamp(0.15, 0.85),
                wide_columns: splits.wide_columns.clamp(0.1, 0.7),
                wide_rows: splits.wide_rows.clamp(0.15, 0.85),
            })
            .unwrap_or_default()
    }

    pub fn save(self) {
        let saved = gator::xdg::state_file(APP, "app.json")
            .and_then(|path| gator::xdg::write_json_atomic(&path, &self));
        if let Err(error) = saved {
            eprintln!("navgator-app: cannot save the panel sizes: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_command_line_becomes_a_request() {
        assert_eq!(Request::parse(&[]), Ok(Request::Show));
        assert_eq!(Request::parse(&args(&["toggle"])), Ok(Request::Toggle));
        assert_eq!(
            Request::parse(&args(&["create", "new-project", "/"])),
            Ok(Request::Create {
                recipe: Some("new-project".to_string()),
                path: Some("/".to_string()),
            })
        );
        assert!(Request::parse(&args(&["nope"])).is_err());
        assert!(Request::parse(&args(&["quit", "now"])).is_err());
    }

    #[test]
    fn every_request_arrives_even_from_a_sender_that_hangs_up() {
        let path = std::env::temp_dir().join(format!("navgator-test-{}.sock", process::id()));
        let (requests, mut incoming) = tokio::sync::mpsc::unbounded_channel();
        listen_on(&path, requests).expect("the socket opens");
        for _ in 0..50 {
            assert_eq!(send(&path, "toggle").expect("an answer"), RECEIVED);
            // Write and hang up without waiting for the answer.
            let mut rude = UnixStream::connect(&path).expect("the app listens");
            rude.write_all(b"show").expect("the text goes out");
            drop(rude);
        }
        // A request that the app cannot take says so.
        assert!(send(&path, "nope")
            .expect("an answer")
            .contains("unknown command"));
        assert!(send(&path, &"x".repeat(20_000)).is_ok_and(|answer| answer != RECEIVED));
        for _ in 0..50 {
            assert_eq!(incoming.blocking_recv(), Some(Request::Toggle));
            assert_eq!(incoming.blocking_recv(), Some(Request::Show));
        }
        assert!(incoming.try_recv().is_err(), "only valid requests arrive");
        fs::remove_file(&path).expect("clean up");
    }

    #[test]
    fn only_one_process_owns_the_app() {
        let path = std::env::temp_dir().join(format!("navgator-test-{}.lock", process::id()));
        let owner = own(&path).expect("the lock opens").expect("it is free");
        assert!(own(&path).expect("the lock opens").is_none());
        drop(owner);
        assert!(own(&path).expect("the lock opens").is_some());
        fs::remove_file(&path).expect("clean up");
    }

    #[test]
    fn chords_become_system_hotkeys() {
        let parse = |text: &str| system_hotkey(KeyChord::parse(text).expect("valid chord"));
        assert_eq!(parse("alt+space"), Ok("alt+Space".parse().expect("valid")));
        assert_eq!(
            parse("cmd+shift+k"),
            Ok("shift+super+KeyK".parse().expect("valid"))
        );
        assert!(parse("f17").is_ok());
        assert!(parse("menu").is_err());
    }

    #[test]
    fn only_an_installed_app_relaunches() {
        let installed = Path::new("/x/Navgator.app/Contents/MacOS/navgator-app");
        assert_eq!(bundle_of(installed), Some(Path::new("/x/Navgator.app")));
        assert_eq!(bundle_of(Path::new("/x/target/release/navgator-app")), None);
    }

    #[test]
    fn terminal_scripts_quote_every_part() {
        let text = script(
            "claude",
            &args(&["it's", "$(rm -rf x)"]),
            Some(Path::new("/tmp/a b")),
        );
        assert!(text.contains("cd -- '/tmp/a b' || "));
        assert!(
            text.contains("\n'claude' 'it'\\''s' '$(rm -rf x)'\ncode=$?\n"),
            "{text}"
        );
    }

    #[test]
    fn paths_leave_the_shell_as_absolute_paths() {
        let sent = with_absolute_paths(args(&["create", "New", "not/there/yet"]));
        assert!(Path::new(&sent[2]).is_absolute(), "{sent:?}");
        assert!(sent[2].ends_with("/not/there/yet"), "{sent:?}");
        assert_eq!(sent[1], "New");
    }

    #[test]
    fn navigate_leaves_a_shell_in_the_folder() {
        let folder = std::env::temp_dir().join(format!("navgator it's {}", process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        let script = folder.join("go.command");
        fs::write(&script, shell_script(&folder.to_string_lossy())).expect("the script");
        // A shell that only says where it is.
        let shell = folder.join("shell");
        fs::write(&shell, "#!/bin/sh\npwd -P\n").expect("the shell");
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o700)).expect("runnable");
        let output = process::Command::new("/bin/zsh")
            .arg("-f")
            .arg(&script)
            .env("SHELL", &shell)
            .output()
            .expect("zsh runs");
        let real = fs::canonicalize(&folder).expect("the folder");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            real.to_string_lossy()
        );
        assert!(!script.exists(), "the script removes itself");
        fs::remove_dir_all(&folder).expect("clean up");
    }

    #[test]
    fn a_hotkey_needs_a_modifier() {
        let parse = |text: &str| system_hotkey(KeyChord::parse(text).expect("valid chord"));
        assert!(parse("j").is_err());
        assert!(parse("shift+j").is_err());
        assert!(parse("f13").is_ok());
        assert!(parse("alt+j").is_ok());
    }

    #[test]
    fn the_panel_fills_its_screen_below_a_notch() {
        let screen = NSRect::new(NSPoint::new(100., 50.), NSSize::new(1000., 600.));
        assert_eq!(usable(screen, screen, 0.), screen);
        // The origin is the lower left corner, so only the top edge moves. The
        // Dock at the bottom does not count: the panel covers it.
        let below_menu = NSRect::new(NSPoint::new(100., 120.), NSSize::new(1000., 505.));
        let frame = usable(screen, below_menu, 0.);
        assert_eq!((frame.origin.y, frame.size.height), (50., 575.));
        let frame = usable(screen, screen, 32.);
        assert_eq!((frame.origin.y, frame.size.height), (50., 568.));
    }
}
