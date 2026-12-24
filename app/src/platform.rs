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
use objc2_app_kit::{NSEvent, NSScreen, NSView, NSWindow};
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
    sync::atomic::{AtomicU64, Ordering},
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

/// Fill the screen that has the pointer.
pub fn place(window: &mut Window, _cx: &mut App) {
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
        let notch = screen.safeAreaInsets().top;
        native.setFrame_display(below_notch(screen.frame(), notch), true);
    }
}

fn contains(frame: NSRect, point: NSPoint) -> bool {
    (frame.origin.x..frame.origin.x + frame.size.width).contains(&point.x)
        && (frame.origin.y..frame.origin.y + frame.size.height).contains(&point.y)
}

/// The screen without the strip beside a camera notch, which cuts content.
fn below_notch(screen: NSRect, notch: f64) -> NSRect {
    NSRect::new(
        screen.origin,
        NSSize::new(screen.size.width, screen.size.height - notch),
    )
}

/// Take the panel off the screen. It is a non-activating panel, so the app
/// that had the keyboard before gets it back.
pub fn hide(window: &Window) {
    if let Some(native) = native_window(window) {
        native.orderOut(None);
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

/// Register `chord` in place of the current hotkey.
pub fn set_hotkey(chord: Option<KeyChord>) {
    HOTKEYS.with_borrow_mut(|hotkeys| {
        let Some(hotkeys) = hotkeys else { return };
        if hotkeys.current.map(|(current, _)| current) == chord {
            return;
        }
        if let Some((_, old)) = hotkeys.current.take() {
            if let Err(error) = hotkeys.manager.unregister(old) {
                eprintln!("navgator-app: cannot release the old hotkey: {error}");
            }
        }
        let Some(chord) = chord else { return };
        let registered = system_hotkey(chord).and_then(|hotkey| {
            hotkeys
                .manager
                .register(hotkey)
                .map(|()| hotkey)
                .map_err(|error| error.to_string())
        });
        match registered {
            Ok(hotkey) => hotkeys.current = Some((chord, hotkey)),
            Err(error) => eprintln!("navgator-app: cannot use the hotkey {chord}: {error}"),
        }
    });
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
    let script = write_script(&command, &args, current_dir.as_deref())?;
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
fn write_script(command: &str, args: &[String], dir: Option<&Path>) -> Result<PathBuf, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = gator::xdg::cache_dir(APP).join("terminal");
    let path = folder.join(format!(
        "{}-{}.command",
        process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let contents = script(command, args, dir);
    fs::create_dir_all(&folder)
        .and_then(|()| fs::write(&path, contents))
        .and_then(|()| fs::set_permissions(&path, fs::Permissions::from_mode(0o700)))
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    Ok(path)
}

fn script(command: &str, args: &[String], dir: Option<&Path>) -> String {
    let line = std::iter::once(command)
        .chain(args.iter().map(String::as_str))
        .map(shell_quote)
        .collect::<Vec<_>>()
        .join(" ");
    let cd = dir.map_or_else(String::new, |dir| {
        format!("cd -- {} || exit\n", shell_quote(&dir.to_string_lossy()))
    });
    format!("#!/bin/zsh -li\nrm -f -- \"$0\"\n{cd}exec {line}\n")
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

// ------------------------------------------------------ one running process

fn socket_path() -> PathBuf {
    std::env::temp_dir().join("navgator-app.sock")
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
    fs::canonicalize(path).map_or_else(
        |_| path.to_string(),
        |path| path.to_string_lossy().into_owned(),
    )
}

/// The answer to every request, so a sender knows that the app has it.
const RECEIVED: &str = "ok";

/// Hand the request to the running app. Returns false when none answers.
pub fn send_to_running(args: &[String]) -> bool {
    // Resolve paths here: the running app has another working directory.
    let args = match args {
        [command, path] if command == "actions" => vec![command.clone(), absolute(path)],
        [command, recipe, path] if command == "create" => {
            vec![command.clone(), recipe.clone(), absolute(path)]
        }
        [] => vec!["show".to_string()],
        _ => args.to_vec(),
    };
    send(&socket_path(), &args.join("\n")).is_ok_and(|answer| answer == RECEIVED)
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

pub fn is_running() -> bool {
    send(&socket_path(), "").is_ok_and(|answer| answer == RECEIVED)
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
    // Nobody answered on it, so an old socket file is a leftover.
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
        for stream in listener.incoming().flatten() {
            let text = match receive(stream) {
                Ok(text) => text,
                Err(error) => {
                    eprintln!("navgator-app: cannot read a request: {error}");
                    continue;
                }
            };
            // `is_running` sends nothing.
            if text.is_empty() {
                continue;
            }
            let args = text.lines().map(str::to_string).collect::<Vec<_>>();
            match Request::parse(&args) {
                Ok(request) => {
                    if requests.send(request).is_err() {
                        return;
                    }
                }
                Err(error) => eprintln!("navgator-app: {error}"),
            }
        }
    });
    Ok(())
}

fn receive(mut stream: UnixStream) -> std::io::Result<String> {
    // macOS refuses a timeout on a stream that the sender already closed; its
    // text is complete then, so the read cannot wait.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let mut text = String::new();
    (&mut stream).take(16 * 1024).read_to_string(&mut text)?;
    // A sender that is gone needs no answer.
    let _ = stream.write_all(RECEIVED.as_bytes());
    Ok(text)
}

// ------------------------------------------------------------- saved sizes

/// Where the lines between the panels sit, as fractions.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Splits {
    pub columns: f32,
    pub rows: f32,
}

impl Default for Splits {
    fn default() -> Self {
        Self {
            columns: 0.34,
            rows: 0.5,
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
        assert_eq!(send(&path, "").expect("an answer"), RECEIVED);
        for _ in 0..50 {
            assert_eq!(incoming.blocking_recv(), Some(Request::Toggle));
            assert_eq!(incoming.blocking_recv(), Some(Request::Show));
        }
        assert!(incoming.try_recv().is_err(), "a probe is no request");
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
        assert!(text.contains("cd -- '/tmp/a b' || exit\n"));
        assert!(text.ends_with("exec 'claude' 'it'\\''s' '$(rm -rf x)'\n"));
    }

    #[test]
    fn the_panel_fills_its_screen_below_a_notch() {
        let screen = NSRect::new(NSPoint::new(100., 50.), NSSize::new(1000., 600.));
        assert_eq!(below_notch(screen, 0.), screen);
        let frame = below_notch(screen, 32.);
        // The origin is the lower left corner, so only the top edge moves.
        assert_eq!((frame.origin.y, frame.size.height), (50., 568.));
    }
}
