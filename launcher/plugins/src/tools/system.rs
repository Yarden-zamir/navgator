//! What macOS itself can do: lock, sleep, sound and the like.

use super::{item, list, plain, unknown, COMMAND, COMMAND_SIGN};
use crate::run;
use navgator_core::{
    item::{Icon, Item, Tier},
    plugin::{Action, Batch, Cancel, Info, Kind, Outcome, Plugin, Scan, Sink, Step, Values},
    problem::Problem,
};
use std::ffi::{c_int, c_void};

const ID: &str = "system";

enum How {
    Lock,
    Program(&'static str, &'static [&'static str]),
    /// AppleScript.
    Script(&'static str),
}

struct Command {
    id: &'static str,
    name: &'static str,
    /// Other words for it.
    words: &'static str,
    sign: &'static str,
    /// Asks first.
    asks: Option<&'static str>,
    how: How,
}

const fn command(
    id: &'static str,
    name: &'static str,
    words: &'static str,
    sign: &'static str,
    how: How,
) -> Command {
    Command { id, name, words, sign, asks: None, how }
}

const fn asking(asks: &'static str, command: Command) -> Command {
    Command { asks: Some(asks), ..command }
}

const LOUDER: &str =
    "set volume output volume ((output volume of (get volume settings)) + 10) without output muted";
const QUIETER: &str =
    "set volume output volume ((output volume of (get volume settings)) - 10) without output muted";
const MUTE: &str = "set volume output muted (not (output muted of (get volume settings)))";
const DARK: &str = "tell application \"System Events\" to tell appearance preferences to set dark mode to not dark mode";

const ALL: &[Command] = &[
    command("lock", "Lock the screen", "lock screen away", "\u{f023}", How::Lock),
    command(
        "sleep",
        "Sleep",
        "suspend mac",
        "\u{f186}",
        How::Program("/usr/bin/pmset", &["sleepnow"]),
    ),
    command(
        "displays",
        "Turn the displays off",
        "sleep screen monitor",
        "\u{f108}",
        How::Program("/usr/bin/pmset", &["displaysleepnow"]),
    ),
    command(
        "saver",
        "Start the screen saver",
        "screensaver",
        "\u{f03e}",
        How::Program("/usr/bin/open", &["-a", "ScreenSaverEngine"]),
    ),
    command(
        "dark",
        "Switch light and dark",
        "dark mode appearance theme",
        "\u{f042}",
        How::Script(DARK),
    ),
    command("mute", "Sound on or off", "mute unmute volume", "\u{f026}", How::Script(MUTE)),
    command("louder", "Louder", "volume up sound", "\u{f028}", How::Script(LOUDER)),
    command("quieter", "Quieter", "volume down sound", "\u{f027}", How::Script(QUIETER)),
    command(
        "trash",
        "Open the Trash",
        "bin",
        "\u{f1f8}",
        How::Script("tell application \"Finder\"\nopen trash\nactivate\nend tell"),
    ),
    asking(
        "Delete everything in the Trash for good?",
        command(
            "empty-trash",
            "Empty the Trash",
            "bin delete",
            "\u{f1f8}",
            How::Script("tell application \"Finder\" to empty trash"),
        ),
    ),
    asking(
        "Log out? Open apps can ask to save something.",
        command(
            "log-out",
            "Log out",
            "sign out",
            "\u{f08b}",
            How::Script("tell application \"System Events\" to log out"),
        ),
    ),
    asking(
        "Restart this Mac? Open apps can ask to save something.",
        command(
            "restart",
            "Restart the Mac",
            "reboot",
            "\u{f01e}",
            How::Script("tell application \"System Events\" to restart"),
        ),
    ),
    asking(
        "Shut this Mac down? Open apps can ask to save something.",
        command(
            "shut-down",
            "Shut the Mac down",
            "power off",
            "\u{f011}",
            How::Script("tell application \"System Events\" to shut down"),
        ),
    ),
];

/// The pages of the System Settings that people look for most.
const PAGES: &[(&str, &str, &str)] = &[
    ("Displays", "com.apple.Displays-Settings.extension", "screen monitor resolution"),
    ("Sound", "com.apple.Sound-Settings.extension", "volume output input microphone"),
    ("Bluetooth", "com.apple.BluetoothSettings", "headphones"),
    ("Wi-Fi", "com.apple.wifi-settings-extension", "wifi network"),
    ("Network", "com.apple.Network-Settings.extension", "vpn dns"),
    ("Notifications", "com.apple.Notifications-Settings.extension", "alerts"),
    ("Focus", "com.apple.Focus-Settings.extension", "do not disturb"),
    ("Battery", "com.apple.Battery-Settings.extension", "power energy"),
    ("Keyboard", "com.apple.Keyboard-Settings.extension", "shortcuts input"),
    ("Trackpad", "com.apple.Trackpad-Settings.extension", "gestures"),
    ("Control Center", "com.apple.ControlCenter-Settings.extension", "menu bar"),
    ("Desktop and Dock", "com.apple.Desktop-Settings.extension", "stage manager"),
    (
        "Privacy and Security",
        "com.apple.settings.PrivacySecurity.extension",
        "accessibility permissions",
    ),
    ("General", "com.apple.systempreferences.GeneralSettings", "about storage"),
    ("Login Items", "com.apple.LoginItems-Settings.extension", "startup"),
    ("Software Update", "com.apple.Software-Update-Settings.extension", "macos version"),
];

#[derive(Default)]
pub struct System;

fn page(item: &Item) -> Option<&'static str> {
    let id = item.id.as_str().strip_prefix("system:page:")?;
    PAGES.iter().find(|page| page.1 == id).map(|page| page.1)
}

fn command_of(item: &Item) -> Option<&'static Command> {
    let id = item.id.as_str().strip_prefix("system:")?;
    ALL.iter().find(|command| command.id == id)
}

impl Plugin for System {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "System".to_string(),
            about: "Lock, sleep (pmset), sound and dark mode (osascript), and the pages of the System Settings (x-apple.systempreferences)"
                .to_string(),
            icon: Icon::glyph("\u{f013}"),
            source: plain(),
            kinds: vec![Kind::new(COMMAND, "Command", COMMAND_SIGN)],
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let commands = ALL.iter().map(|command| {
            let id = format!("system:{}", command.id);
            let mut item = item(id, COMMAND, command.name, command.sign);
            item.tier = Tier::Here;
            item.facts.insert("holds".to_string(), command.words.to_string());
            item
        });
        let pages = PAGES.iter().map(|(name, id, words)| {
            let mut item = item(format!("system:page:{id}"), COMMAND, name, "");
            item.icon = Some(Icon::App("com.apple.systempreferences".to_string()));
            item.about = Some("In the System Settings".to_string());
            item.facts.insert("holds".to_string(), format!("settings {words}"));
            item
        });
        list(commands.chain(pages).collect(), &sink);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if page(item).is_some() {
            return vec![Action::new("open", "Open these settings", "\u{f013}").rank(1000)];
        }
        let Some(command) = command_of(item) else { return Vec::new() };
        let action = Action::new("run", command.name, command.sign).rank(1000);
        vec![Action { confirm: command.asks.map(str::to_string), ..action }]
    }

    fn run(&self, item: Option<&Item>, _: &str, _: &Values, sink: Sink<Step>) {
        let result = match (item.and_then(page), item.and_then(command_of)) {
            (Some(page), _) => program(
                "/usr/bin/open",
                &[&format!("x-apple.systempreferences:{page}")],
                &sink.cancel,
            ),
            (_, Some(command)) => match command.how {
                How::Lock => lock(),
                How::Program(name, args) => program(name, args, &sink.cancel),
                How::Script(text) => program("/usr/bin/osascript", &["-e", text], &sink.cancel),
            },
            _ => Err(unknown()),
        };
        sink.finish(result.map(|()| Outcome::default()));
    }
}

fn program(name: &str, args: &[&str], cancel: &Cancel) -> Result<(), Problem> {
    let args = args.iter().map(ToString::to_string).collect::<Vec<_>>();
    run::output(name, &args, None, cancel).map(drop)
}

/// macOS has no public way for an app to lock the screen at once.
fn lock() -> Result<(), Problem> {
    const LIBRARY: &std::ffi::CStr =
        c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login";
    let no = || Problem::new("macOS did not lock the screen");
    // SAFETY: the library stays loaded, and the function takes nothing and gives
    // a number. Without it, nothing is called.
    let result = unsafe {
        let library = libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_LAZY);
        if library.is_null() {
            return Err(no());
        }
        let found = libc::dlsym(library, c"SACLockScreenImmediate".as_ptr());
        if found.is_null() {
            return Err(no());
        }
        std::mem::transmute::<*mut c_void, extern "C" fn() -> c_int>(found)()
    };
    if result == 0 {
        Ok(())
    } else {
        Err(no())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::memory::hear;

    // spec: docs/specs/actions.md#3
    #[test]
    fn what_cannot_be_undone_asks_first() {
        let heard = hear(&Cancel::default(), |sink| System.scan(&Scan::default(), sink));
        let Some(Batch::Put(items)) = heard.items.first() else { panic!("items come first") };
        assert_eq!(items.len(), ALL.len() + PAGES.len());
        for item in items {
            let action = System.actions(item).remove(0);
            let hard = ["empty", "restart", "shut", "log-out"];
            let hard = hard.iter().any(|word| item.id.as_str().contains(word));
            assert_eq!(action.confirm.is_some(), hard, "{}", item.name);
        }
    }
}
