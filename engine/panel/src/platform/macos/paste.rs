//! Hands something to the app that had the keyboard before the panel.

// spec: docs/specs/other-apps.md

use super::panel;
use navgator_core::{
    command::{Chord, Mods},
    plugin::Hand,
    problem::Problem,
};
use navgator_mac::{access, board, strike};
use std::{
    thread,
    time::{Duration, Instant},
};

/// The panel hides within this time.
const PATIENCE: Duration = Duration::from_secs(2);
/// The other app needs a moment to notice that it has the keyboard again.
const SETTLE: Duration = Duration::from_millis(60);

/// Put it on the clipboard. With `paste`, press Cmd+V for the user as soon as
/// the panel is gone. Without the permission it stays a copy, and says so.
pub fn hand(what: &Hand, paste: bool) -> Result<String, Problem> {
    board::write(what)?;
    if !paste {
        return Ok("Copied".to_string());
    }
    if !access::is_allowed(false) {
        // The question of macOS can bring events of its own, and this is in the
        // middle of one.
        thread::spawn(|| access::is_allowed(true));
        return Err(Problem::new("Copied, but not pasted").because(
            "macOS lets an app paste into others only after you allow it: \
             System Settings, Privacy & Security, Accessibility. If it is on there already, remove \
             it from the list and add it again. Until then, press \u{2318}V yourself.",
        ));
    }
    thread::spawn(|| {
        let start = Instant::now();
        while panel::is_up() {
            if start.elapsed() > PATIENCE {
                // It stayed for a reason, and the keys would go to the panel.
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(SETTLE);
        let paste = Chord { mods: Mods { cmd: true, ..Mods::default() }, key: "v".to_string() };
        if let Err(problem) = strike::press(&paste) {
            eprintln!("{problem}");
        }
    });
    Ok(String::new())
}
