//! The window of the popup: over all apps and Spaces, in nobody's way. It takes
//! no key, no click and no focus, and it is there only while a plugin wants it.

// spec: docs/specs/popup.md

use super::panel::{is_offscreen, native_view, native_window};
use crate::popup::{PopupView, HEIGHT};
use gpui::{
    prelude::*, px, size, App, AsyncApp, Bounds, Task, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions,
};
use navgator_core::{
    host::{Change, Host},
    popup::Ask,
};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSScreen, NSView, NSWindowAnimationBehavior, NSWindowCollectionBehavior,
    NSWindowSharingType,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::collections::BTreeSet;
use tokio::sync::mpsc::unbounded_channel;

/// Above the Dock, with room for the small popup that a Dock tool can have
/// there.
const ABOVE: f64 = 54.;
/// And so far from the lower edge, for a Dock that comes and goes.
const LEAST: f64 = 130.;

/// Show what the plugins say, for as long as the app runs.
pub fn listen(host: &Host, cx: &mut App) {
    let (send, mut asks) = unbounded_channel();
    host.on_change(move |change| {
        if let Change::Popup(plugin, ask) = change {
            // A closed channel means that the app quits.
            let _ = send.send((plugin.clone(), ask.clone()));
        }
    });
    cx.spawn(async move |cx| {
        let mut plugins = BTreeSet::new();
        let mut window = None;
        while let Some((plugin, ask)) = asks.recv().await {
            if is_offscreen() {
                continue;
            }
            let popup = match ask {
                Ask::Done => {
                    plugins.remove(&plugin);
                    if plugins.is_empty() {
                        close(window.take(), cx);
                    }
                    continue;
                }
                Ask::Ready => None,
                Ask::Show(popup) => Some(popup),
            };
            plugins.insert(plugin);
            if window.is_none() {
                window = cx.update(open).await;
            }
            let (Some(window), Some(popup)) = (window, popup) else { continue };
            let unshared = popup.unshared;
            let view = window.update(cx, |view, window, cx| {
                view.add(popup, window, cx);
                native_view(window)
            });
            // It only fails when the app quits.
            if let Ok(Some(view)) = view {
                show(&view, unshared);
            }
        }
    })
    .detach();
}

fn close(window: Option<WindowHandle<PopupView>>, cx: &mut AsyncApp) {
    if let Some(window) = window {
        // It only fails when it is gone already.
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
}

/// Ready, and not on the screen yet.
fn open(cx: &mut App) -> Task<Option<WindowHandle<PopupView>>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(HEIGHT)),
            cx,
        ))),
        titlebar: None,
        focus: false,
        show: false,
        is_movable: false,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        if let Some(native) = native_window(window) {
            native.setIgnoresMouseEvents(true);
            native.setHidesOnDeactivate(false);
            native.setHasShadow(false);
            native.setAnimationBehavior(NSWindowAnimationBehavior::None);
            native.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::Stationary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
        }
        cx.new(|_| {
            PopupView::new(|window| {
                if let Some(native) = native_window(window) {
                    native.orderOut(None);
                }
            })
        })
    });
    // It fails only when the app quits.
    cx.spawn(async move |_| opened.await.ok())
}

/// Put it on the screen that has the keyboard, unless it is there. gpui must not
/// be busy with an update: macOS asks it for the first frame at once, so that
/// nothing of the last time shows.
fn show(view: &NSView, unshared: bool) {
    let (Some(native), Some(marker)) = (view.window(), MainThreadMarker::new()) else {
        return;
    };
    let sharing = if unshared { NSWindowSharingType::None } else { NSWindowSharingType::ReadOnly };
    if native.sharingType() != sharing {
        native.setSharingType(sharing);
    }
    if native.isVisible() {
        return;
    }
    if let Some(screen) = NSScreen::mainScreen(marker) {
        native.setFrame_display(place(screen.frame(), screen.visibleFrame()), false);
    }
    let app = NSApplication::sharedApplication(marker);
    if app.isHidden() {
        // The panel can have hidden the whole app.
        app.unhideWithoutActivation();
    }
    view.setNeedsDisplay(true);
    native.orderFrontRegardless();
}

/// As wide as the screen, near its lower edge.
fn place(screen: NSRect, visible: NSRect) -> NSRect {
    let bottom = (visible.origin.y + ABOVE).max(screen.origin.y + LEAST);
    NSRect::new(
        NSPoint::new(visible.origin.x, bottom),
        NSSize::new(visible.size.width, f64::from(HEIGHT)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/popup.md#4
    #[test]
    fn it_is_above_the_dock_and_what_a_dock_tool_shows() {
        let rect = |x, y, wide, high| NSRect::new(NSPoint::new(x, y), NSSize::new(wide, high));
        let screen = rect(100., 50., 1000., 700.);
        // The Dock is 90 high, then at the side, then it comes and goes.
        let below = place(screen, rect(100., 140., 1000., 580.));
        assert_eq!((below.origin.y, below.size.width), (194., 1000.));
        let beside = place(screen, rect(180., 50., 920., 670.));
        assert_eq!((beside.origin.x, beside.origin.y), (180., 180.));
        assert_eq!(place(screen, screen).origin.y, 180.);
    }
}
