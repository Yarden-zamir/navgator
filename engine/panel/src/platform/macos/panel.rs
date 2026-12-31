//! The frame of the panel: on which screen it is, and whether it shows.

// spec: docs/specs/panel.md

use super::input;
use gpui::{App, Window};
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSEvent, NSScreen, NSView, NSWindow, NSWindowAnimationBehavior, NSWorkspace,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn native_view(window: &Window) -> Option<Retained<NSView>> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: gpui owns this view for as long as `window` lives, and gpui
    // windows exist only on the main thread.
    unsafe { Retained::retain(handle.ns_view.cast::<NSView>().as_ptr()) }
}

pub(super) fn native_window(window: &Window) -> Option<Retained<NSWindow>> {
    native_view(window)?.window()
}

static OFFSCREEN: AtomicBool = AtomicBool::new(false);
static UP: AtomicBool = AtomicBool::new(false);
static COMING: AtomicBool = AtomicBool::new(false);

/// The panel is on the screen or about to be, from any thread. Offscreen it is
/// what would be.
pub fn is_up() -> bool {
    UP.load(Ordering::SeqCst)
}

/// The panel has not got the keyboard yet. News that it lost it is about the
/// time before.
pub fn is_coming() -> bool {
    COMING.load(Ordering::SeqCst)
}

/// Tests call this first: from then on nothing here moves, shows or hides a
/// window, starts a program or touches the clipboard, so a test can never
/// disturb the person who works on this Mac.
pub fn stay_offscreen() {
    OFFSCREEN.store(true, Ordering::SeqCst);
}

pub fn is_offscreen() -> bool {
    OFFSCREEN.load(Ordering::SeqCst)
}

/// Put the panel on the screen and give it the keyboard, with this layout.
pub fn bring_up(input: Option<&str>, window: &mut Window, cx: &mut App) {
    UP.store(true, Ordering::SeqCst);
    if is_offscreen() {
        return;
    }
    super::slow::opened();
    place(window, cx);
    come(window, cx);
    if let Some(input) = input {
        input::take(input);
    }
}

/// Order the window in as soon as gpui is done with this update: macOS asks it
/// for the first frame meanwhile, so that nothing of the last time shows. The
/// `activate_window` of gpui does the same, but also after a `hide` that came
/// in between.
fn come(window: &Window, cx: &App) {
    let Some(view) = native_view(window) else { return };
    let Some(native) = view.window() else { return };
    // gpui wants the slow one of macOS for a panel.
    native.setAnimationBehavior(NSWindowAnimationBehavior::None);
    COMING.store(true, Ordering::SeqCst);
    cx.spawn(async move |_| {
        if !is_up() {
            return;
        }
        if !native.isVisible() {
            view.setNeedsDisplay(true);
        }
        native.makeKeyAndOrderFront(None);
        COMING.store(false, Ordering::SeqCst);
    })
    .detach();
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
        let frame = usable(screen.frame(), screen.visibleFrame(), screen.safeAreaInsets().top);
        native.setFrame_display(frame, true);
        // gpui is busy with this update and misses the resize.
        window.defer(cx, |window, cx| window.bounds_changed(cx));
    }
}

pub(super) fn contains(frame: NSRect, point: NSPoint) -> bool {
    (frame.origin.x..frame.origin.x + frame.size.width).contains(&point.x)
        && (frame.origin.y..frame.origin.y + frame.size.height).contains(&point.y)
}

/// The screen below the menu bar and the camera notch. macOS moves a taller
/// panel down, so its footer would leave the screen.
pub(super) fn usable(screen: NSRect, visible: NSRect, notch: f64) -> NSRect {
    let top =
        (visible.origin.y + visible.size.height).min(screen.origin.y + screen.size.height - notch);
    NSRect::new(screen.origin, NSSize::new(screen.size.width, top - screen.origin.y))
}

pub fn reduce_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Take the panel off the screen. It is a non-activating panel, so the app
/// that had the keyboard before gets it back.
pub fn hide(window: &Window) {
    if is_offscreen() {
        UP.store(false, Ordering::SeqCst);
        return;
    }
    COMING.store(false, Ordering::SeqCst);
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
    input::give_back();
    UP.store(false, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/panel.md#1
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
