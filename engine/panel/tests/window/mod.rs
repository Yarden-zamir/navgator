//! The real panel in a window that never shows. The checks of the engine and
//! those of the launcher drive it, each with words of its own on top.

// No target needs all of it.
#![allow(dead_code)]

use gpui::{AnyWindowHandle, App, Context, Entity, Pixels, Size, VisualTestAppContext};
use navgator_core::{command::Command, host::Host};
use navgator_panel::shell::Shell;
use std::{sync::Arc, time::Duration};

pub struct Window {
    pub cx: VisualTestAppContext,
    pub window: AnyWindowHandle,
    pub shell: Entity<Shell>,
    pub host: Arc<Host>,
}

impl Window {
    /// `prepare` comes after the panel is set up and before its window opens.
    pub fn open(host: Arc<Host>, page: Size<Pixels>, prepare: impl FnOnce(&mut App)) -> Self {
        let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
        let (settings, on) = (host.config(), Arc::clone(&host));
        cx.update(|cx| {
            navgator_panel::init(&settings, cx);
            prepare(cx);
        });
        let window = cx
            .open_offscreen_window(page, |window, cx| navgator_panel::open(on, window, cx))
            .expect("the offscreen window opens");
        let shell = window.read_with(&cx, |root, _| navgator_panel::shell(root));
        let shell = shell.expect("the window is open");
        let mut window = Self { cx, window: window.into(), shell, host };
        window.show();
        window
    }

    pub fn with<R>(
        &mut self,
        work: impl FnOnce(&mut Shell, &mut gpui::Window, &mut Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                shell.update(cx, |shell, cx| work(shell, window, cx))
            })
            .expect("the window is open")
    }

    /// Let timers and answers arrive. The clock is simulated, so this takes no
    /// time; it is longer than every wait of the app but that of a message.
    pub fn settle(&mut self) {
        for _ in 0..6 {
            self.cx.advance_clock(Duration::from_millis(100));
            self.cx.run_until_parked();
        }
    }

    pub fn show(&mut self) {
        self.with(|shell, window, cx| shell.show(window, cx));
        self.settle();
    }

    pub fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(self.window, keys);
        self.settle();
    }

    pub fn text(&mut self, text: &str) {
        self.cx.simulate_input(self.window, text);
        self.settle();
    }

    pub fn command(&mut self, command: Command) {
        self.with(|shell, window, cx| shell.command(command, window, cx));
        self.settle();
    }

    pub fn image(&mut self) -> image::RgbaImage {
        self.with(|_, window, _| window.refresh());
        self.cx.run_until_parked();
        self.cx.capture_screenshot(self.window).expect("the app draws")
    }
}
