//! Notes when a letter waited long enough to be felt: how long, and how long
//! after the panel opened. Never what it was. The user says "sometimes it lags",
//! and this says when.

// spec: docs/specs/freshness.md

use super::process::{cache_folder, product};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEventType};
use objc2_foundation::NSProcessInfo;
use std::{cell::Cell, fs, io::Write, os::unix::fs::OpenOptionsExt};

/// In seconds. Two frames of a usual screen.
const FELT: f64 = 0.033;
/// The file starts anew after so many bytes.
const MOST: u64 = 64 << 10;

thread_local! {
    static OPENED: Cell<f64> = const { Cell::new(0.) };
    /// When the last letter was pressed, so that each counts once.
    static LAST: Cell<f64> = const { Cell::new(0.) };
}

fn now() -> f64 {
    NSProcessInfo::processInfo().systemUptime()
}

pub(super) fn opened() {
    OPENED.set(now());
}

/// The list shows what this letter found. Its event knows when it was pressed.
pub fn typed() {
    // Only the app of the user has a file for it.
    let (Some(product), Some(main)) = (product(), MainThreadMarker::new()) else { return };
    let Some(event) = NSApplication::sharedApplication(main).currentEvent() else { return };
    // A click can change the search too, and what comes without any event finds
    // the last key again.
    let pressed = event.timestamp();
    if event.r#type() != NSEventType::KeyDown || LAST.replace(pressed) == pressed {
        return;
    }
    let waited = now() - pressed;
    if !(FELT..5.).contains(&waited) {
        return;
    }
    let after = pressed - OPENED.get();
    let seconds = std::time::UNIX_EPOCH.elapsed().map_or(0, |time| time.as_secs());
    let line = format!(
        "{seconds} {} waited {:.0} ms, {after:.1} s after it opened\n",
        product.version,
        waited * 1e3
    );
    let path = cache_folder().join("slow");
    std::thread::spawn(move || {
        let full = fs::metadata(&path).is_ok_and(|file| file.len() > MOST);
        let mut options = fs::OpenOptions::new();
        let options = options.create(true).mode(0o600).write(true).append(!full).truncate(full);
        if let Ok(mut file) = options.open(path) {
            // A missing note is no loss.
            let _ = file.write_all(line.as_bytes());
        }
    });
}
