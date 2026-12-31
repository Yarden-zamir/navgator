//! Section: the app itself, its key, its files.

use super::{
    editor::Edit,
    keymap::{record, Recording},
    offers::run,
    parts::{act, edit, set, Control, Key, Parts, Row},
    Page, SettingsEvent,
};
use crate::{
    platform,
    shell::form::words::{bytes, join_words},
};
use gpui::{Context, SharedString, Window};
use navgator_core::{
    command::{Chord, Command},
    config::FILE,
    world::Place,
};
use serde_json::{json, Value};
use std::{rc::Rc, sync::Arc};

const NEVER: [&str; 3] = ["off", "none", ""];

/// `None` where nobody can choose, as in a browser.
fn layout_row(all: &[(String, String)], now: Option<&str>) -> Option<Row> {
    let mut choices = vec![(SharedString::from("Yours stays"), Value::Null)];
    choices.extend(all.iter().map(|(id, name)| (name.clone().into(), json!(id))));
    let on = match now {
        None if all.is_empty() => return None,
        None => 0,
        Some(now) => all.iter().position(|(id, _)| id == now).map_or_else(
            || {
                // It keeps its place, and says why it does nothing.
                choices.push((format!("{now} (not turned on)").into(), json!(now)));
                choices.len() - 1
            },
            |at| at + 1,
        ),
    };
    Some(
        Row::new("app.input", "Keyboard layout while the panel is open (TISSelectInputSource)")
            .about("Yours comes back when it hides. More are in System Settings, Keyboard, Input Sources")
            .words("language input source keylayout")
            .choice(choices, on),
    )
}

impl Page {
    pub(super) fn app(&mut self, parts: &mut Parts) {
        if self.cache.is_none() {
            self.measure();
        }
        let layouts = self.layouts.get_or_insert_with(platform::layouts).clone();
        let app = &self.host.config().app;
        let hotkey = app.hotkey.parse::<Chord>().ok();
        let hotkey = hotkey.filter(|_| !NEVER.contains(&app.hotkey.as_str()));
        let never = set("Key from everywhere: none".into(), "app.hotkey".into(), "off".into());
        parts.title("Window", "");
        parts.row(
            Row::new("app.hotkey", "Key from everywhere")
                .about("Shows and hides the panel in every app (RegisterEventHotKey; a modifier alone needs Accessibility)")
                .words("hotkey global shortcut")
                .value(if hotkey.is_none() { "none" } else { "" })
                .enter(record(Recording::Hotkey))
                .control(Control::Keys(
                    hotkey
                        .into_iter()
                        .map(|chord| Key { chord, remove: Some(never.clone()) })
                        .collect(),
                )),
        );
        parts.row(
            Row::new("app.hide_on_blur", "Hide when another window takes the keyboard")
                .about("The panel is not the key window any more (app.hide_on_blur)")
                .words("blur focus")
                .toggle(app.hide_on_blur),
        );
        let product = self.host.world().product();
        if let Some(on) = platform::starts_at_login(product) {
            let turn = act(move |page, cx| {
                let result = platform::set_start_at_login(product, !on);
                page.did(result, cx);
            });
            parts.row(
                Row::new("app.login", "Start at login (LaunchAgent)")
                    .about(format!(
                        "The key works right after you sign in (~/Library/LaunchAgents/{}.plist)",
                        product.bundle
                    ))
                    .words("launch autostart")
                    .switch(on, turn),
            );
        }
        if let Some(row) = layout_row(&layouts, app.input.as_deref()) {
            parts.row(row);
        }
        let terminal = app.terminal.as_deref();
        parts.row(
            Row::new("app.terminal", "Terminal")
                .about(terminal.map_or_else(
                    || "Found by itself (Ghostty in /Applications, else Terminal)".to_string(),
                    join_words,
                ))
                .words("ghostty iterm program shell")
                .button("Configure", edit(Edit::Terminal)),
        );
        parts.title("Files", "");
        let world = self.host.world();
        let path = world.path(Place::Config, FILE).map(|path| world.show_path(&path));
        parts.row(
            Row::new("app.config", "Config file (TOML)")
                .sign(Command::OpenConfig.icon())
                .about(path.unwrap_or_default())
                .words("toml dotfiles")
                .button("Open", Rc::new(|_, window, cx| run(Command::OpenConfig, window, cx))),
        );
        let cache = world.path(Place::Cache, "").map(|path| world.show_path(&path));
        let cache = cache.map(|path| format!(" ({})", path.trim_end_matches('/')));
        let cache = cache.unwrap_or_default();
        parts.row(
            Row::new("app.cache", "Cache")
                .sign("\u{f0a0}")
                .about(format!("Lists, previews and pictures{cache}. It fills again by itself."))
                .value(self.cache.clone().unwrap_or_default())
                .words("storage size disk")
                .button("Clear", act(Self::clear_cache)),
        );
        let (about, clear) = match self.sure {
            true => ("You sign in again on every website. This cannot be undone.", "Clear it now"),
            false => ("Cookies and sign-ins of the websites in the preview", "Clear"),
        };
        parts.row(
            Row::new("app.sites", "Website data (WKWebsiteDataStore)")
                .sign("\u{f0ac}")
                .about(about)
                .words("cookies privacy webkit login")
                .button(clear, Rc::new(Self::clear_sites)),
        );
        parts.note(format!("{} {}", product.id, product.version));
    }

    /// Ask how much the cache holds.
    fn measure(&mut self) {
        self.cache.get_or_insert_default();
        let (world, later) = (Arc::clone(self.host.world()), self.later.clone());
        let job = move || {
            let size = bytes(world.size(Place::Cache));
            later.run(move |page, cx| {
                page.cache = Some(size.into());
                page.refresh(cx);
            });
        };
        self.host.world().spawn(true, Box::new(job));
    }

    fn clear_cache(&mut self, cx: &mut Context<Self>) {
        let (host, later) = (Arc::clone(&self.host), self.later.clone());
        let job = move || {
            let result = host.clear_cache();
            later.run(move |page, cx| {
                page.measure();
                page.did(result, cx);
            });
        };
        self.host.world().spawn(true, Box::new(job));
        cx.emit(SettingsEvent::Say("The cache fills again".to_string()));
    }

    fn clear_sites(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sure {
            run(Command::ForgetSites, window, cx);
        }
        self.sure = !self.sure;
        self.refresh(cx);
    }
}
