//! The window of the popup: over all apps and Spaces, in nobody's way. It takes
//! no key, no click and no focus, and it is there only while a plugin wants it.

// spec: docs/specs/popup.md

use super::panel::{contains, is_offscreen, native_view, native_window, usable};
use crate::popup::{Area, Band, PopupView};
use gpui::{
    prelude::*, px, size, App, AsyncApp, Bounds, Task, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions,
};
use navgator_core::{
    host::{Change, Host},
    popup::{Ask, Popup, Screen, Style},
};
use objc2::{rc::Retained, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSEvent, NSPopUpMenuWindowLevel, NSScreen, NSView, NSWindow,
    NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowSharingType, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::collections::BTreeSet;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

type Handle = WindowHandle<PopupView>;

enum News {
    Asked(String, Ask),
    /// A window went off the screen.
    Gone,
}

/// Show what the plugins say, for as long as the app runs.
pub fn listen(host: &Host, cx: &mut App) {
    let (send, mut incoming) = unbounded_channel();
    let tell = send.clone();
    host.on_change(move |change| {
        if let Change::Popup(plugin, ask) = change {
            // A closed channel means that the app quits.
            let _ = tell.send(News::Asked(plugin.clone(), ask.clone()));
        }
    });
    cx.spawn(async move |cx| {
        let mut plugins = BTreeSet::new();
        let mut windows = Vec::new();
        while let Some(news) = incoming.recv().await {
            if is_offscreen() {
                continue;
            }
            match news {
                News::Asked(plugin, Ask::Ready) => {
                    plugins.insert(plugin);
                    let count = windows.len().max(1);
                    have(&mut windows, count, &send, cx).await;
                }
                News::Asked(plugin, Ask::Show(popup)) => {
                    plugins.insert(plugin);
                    show(vec![popup], false, &mut windows, &send, cx).await;
                }
                // The user tries it, also for a plugin that is off.
                News::Asked(_, Ask::Sample(popups)) => {
                    show(popups, true, &mut windows, &send, cx).await;
                }
                News::Asked(plugin, Ask::Done) => {
                    plugins.remove(&plugin);
                    if plugins.is_empty() {
                        have(&mut windows, 0, &send, cx).await;
                    }
                }
                News::Gone if plugins.is_empty() => have(&mut windows, 0, &send, cx).await,
                News::Gone => {}
            }
        }
    })
    .detach();
}

/// Have so many windows, no more and no less.
async fn have(
    windows: &mut Vec<Handle>,
    count: usize,
    send: &UnboundedSender<News>,
    cx: &mut AsyncApp,
) {
    for old in windows.drain(count.min(windows.len())..) {
        // It only fails when it is gone already.
        let _ = old.update(cx, |_, window, _| window.remove_window());
    }
    while windows.len() < count {
        let send = send.clone();
        let gone = move || drop(send.send(News::Gone));
        let Some(new) = cx.update(|cx| open(gone, cx)).await else { return };
        windows.push(new);
    }
}

async fn show(
    popups: Vec<Popup>,
    anew: bool,
    windows: &mut Vec<Handle>,
    send: &UnboundedSender<News>,
    cx: &mut AsyncApp,
) {
    let Some(style) = popups.last().map(|last| last.style.clone()) else { return };
    let areas = screens(style.screen);
    have(windows, areas.len(), send, cx).await;
    for (window, (area, dock)) in windows.iter().zip(areas) {
        let popups = popups.clone();
        let room = Area { wide: area.size.width as f32, high: area.size.height as f32, dock };
        let band = Band::new(&style, room);
        let view = window.update(cx, |view, window, cx| {
            view.add(popups, anew, band, window, cx);
            native_view(window)
        });
        // It only fails when the app quits.
        if let Ok(Some(view)) = view {
            bring(&view, frame(area, band), &style);
        }
    }
}

/// Ready, and not on the screen yet. `gone` hears when it left the screen.
pub fn open(gone: impl Fn() + 'static, cx: &mut App) -> Task<Option<Handle>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(100.)),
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
            dress(&native);
        }
        cx.new(|_| {
            PopupView::new(move |window| {
                if let Some(native) = native_window(window) {
                    native.orderOut(None);
                }
                gone();
            })
        })
    });
    // It fails only when the app quits.
    cx.spawn(async move |_| opened.await.ok())
}

fn dress(window: &NSWindow) {
    // Without a title bar, gpui still makes a window that has one and hides it.
    // macOS draws a line along the upper edge of such a window, as wide as the
    // window is. On something dark, such as the panel, one sees it.
    window.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
    // Over the panel, which has the level of a menu and comes to its front.
    window.setLevel(NSPopUpMenuWindowLevel + 1);
    window.setIgnoresMouseEvents(true);
    window.setHidesOnDeactivate(false);
    window.setHasShadow(false);
    window.setAnimationBehavior(NSWindowAnimationBehavior::None);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
}

/// What is free on each of these screens, and what the Dock takes there.
fn screens(wanted: Screen) -> Vec<(NSRect, f32)> {
    let Some(marker) = MainThreadMarker::new() else { return Vec::new() };
    let all = NSScreen::screens(marker).to_vec();
    let first = all.first().cloned();
    let screens = match wanted {
        Screen::All => all,
        Screen::Main => first.into_iter().collect(),
        Screen::Pointer => {
            let pointer = NSEvent::mouseLocation();
            let under = all.into_iter().find(|screen| contains(screen.frame(), pointer));
            under.or(first).into_iter().collect()
        }
        Screen::Keyboard => NSScreen::mainScreen(marker).or(first).into_iter().collect(),
    };
    screens.iter().map(free).collect()
}

fn free(screen: &Retained<NSScreen>) -> (NSRect, f32) {
    let (whole, visible) = (screen.frame(), screen.visibleFrame());
    let top = usable(whole, visible, screen.safeAreaInsets().top);
    let dock = visible.origin.y - whole.origin.y;
    let high = top.origin.y + top.size.height - visible.origin.y;
    (NSRect::new(visible.origin, NSSize::new(visible.size.width, high)), dock as f32)
}

/// macOS counts from the lower edge.
fn frame(area: NSRect, band: Band) -> NSRect {
    let bottom = area.origin.y + area.size.height - f64::from(band.top + band.high);
    NSRect::new(
        NSPoint::new(area.origin.x, bottom.round()),
        NSSize::new(area.size.width, f64::from(band.high).ceil()),
    )
}

/// Put it on the screen, unless it is there. gpui must not be busy with an
/// update: macOS asks it for the first frame at once, so that nothing of the
/// last time shows.
fn bring(view: &NSView, frame: NSRect, style: &Style) {
    let (Some(native), Some(marker)) = (view.window(), MainThreadMarker::new()) else {
        return;
    };
    let sharing =
        if style.unshared { NSWindowSharingType::None } else { NSWindowSharingType::ReadOnly };
    if native.sharingType() != sharing {
        native.setSharingType(sharing);
    }
    if native.frame() != frame {
        native.setFrame_display(frame, false);
        view.setNeedsDisplay(true);
    }
    if native.isVisible() {
        return;
    }
    let app = NSApplication::sharedApplication(marker);
    if app.isHidden() {
        // The panel can have hidden the whole app.
        app.unhideWithoutActivation();
    }
    view.setNeedsDisplay(true);
    native.orderFrontRegardless();
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/popup.md#4
    #[test]
    fn the_window_is_where_the_band_is() {
        let area = NSRect::new(NSPoint::new(100., 140.), NSSize::new(1000., 580.));
        let room = Area { wide: 1000., high: 580., dock: 90. };
        let window = frame(area, Band::new(&Style::default(), room));
        // 84 above the Dock, less the room for the shadow.
        assert_eq!((window.origin.x, window.origin.y), (100., 194.));
        assert_eq!((window.size.width, window.size.height), (1000., 99.));
    }
}
