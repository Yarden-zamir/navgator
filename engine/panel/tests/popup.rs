//! The real window of the popup, which never gets on the screen: what macOS
//! draws around it, and how it stands to other windows.

use gpui::VisualTestAppContext;
use navgator_core::config::Config;
use navgator_panel::platform::{self, popup::open};
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameDarkAqua, NSApplication, NSApplicationActivationPolicy,
    NSPopUpMenuWindowLevel, NSView, NSWindow, NSWindowStyleMask,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// How many bytes macOS itself paints in this window: its frame, and nothing of
/// what gpui draws.
fn ink(window: &NSWindow) -> usize {
    let content = window.contentView().expect("a content view");
    // SAFETY: the frame lives as long as the window.
    let frame = unsafe { content.superview() }.expect("a frame");
    frame.layoutSubtreeIfNeeded();
    let bounds = frame.bounds();
    let picture = frame.bitmapImageRepForCachingDisplayInRect(bounds).expect("a picture");
    let count = (picture.bytesPerRow() * picture.pixelsHigh()) as usize;
    // SAFETY: the picture has these bytes, and nobody else uses it.
    let bytes = unsafe { std::slice::from_raw_parts_mut(picture.bitmapData(), count) };
    bytes.fill(0);
    frame.cacheDisplayInRect_toBitmapImageRep(bounds, &picture);
    bytes.iter().filter(|byte| **byte > 0).count()
}

// spec: docs/specs/popup.md#15
fn macos_draws_no_line_around_it(window: &NSWindow) {
    assert!(!window.styleMask().contains(NSWindowStyleMask::Titled));
    assert_eq!(ink(window), 0, "nothing but the popup");
    // The window that gpui makes by itself has a line, so this would see one.
    let usual = NSWindowStyleMask::Titled
        | NSWindowStyleMask::FullSizeContentView
        | NSWindowStyleMask::NonactivatingPanel;
    let own = window.styleMask();
    window.setStyleMask(usual);
    let line = ink(window);
    window.setStyleMask(own);
    assert!(line > 0, "macOS draws the line of a title bar");
}

// spec: docs/specs/popup.md#15
fn it_is_above_the_panel(window: &NSWindow) {
    assert!(window.level() > NSPopUpMenuWindowLevel, "gpui gives this one to the panel");
    assert!(window.ignoresMouseEvents() && !window.hasShadow() && !window.isVisible());
}

fn main() {
    platform::stay_offscreen();
    let main = MainThreadMarker::new().expect("the main thread");
    let app = NSApplication::sharedApplication(main);
    app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    // SAFETY: a constant of the system.
    let dark = unsafe { NSAppearance::appearanceNamed(NSAppearanceNameDarkAqua) };
    app.setAppearance(dark.as_deref());
    let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
    cx.update(|cx| navgator_panel::init(&Config::default(), cx));
    let opening = cx.update(|cx| open(|| {}, cx));
    cx.run_until_parked();
    let handle = futures::executor::block_on(opening).expect("a window");
    let window = cx.update_window(handle.into(), |_, window, _| {
        let handle = HasWindowHandle::window_handle(window).expect("a window");
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else { panic!("a Mac") };
        // SAFETY: gpui keeps the view as long as the window.
        let view = unsafe { Retained::retain(handle.ns_view.cast::<NSView>().as_ptr()) };
        view.and_then(|view| view.window()).expect("a window of macOS")
    });
    let window = window.expect("it is open");
    it_is_above_the_panel(&window);
    macos_draws_no_line_around_it(&window);
    println!("2 checks of the window of the popup passed");
    // The offscreen platform keeps threads that never end.
    std::process::exit(0);
}
