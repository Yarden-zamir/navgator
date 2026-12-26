//! Section: the app itself, its key, its files.

use super::{
    editor::Edit,
    look::switch,
    parts::{act, sign, title, Control, Part, Row},
    News, Page, SettingsEvent,
};
use crate::{
    platform,
    shell::form::{
        fields::{Plan, Shape},
        words::{bytes, join_words},
    },
    ui::Ui,
};
use gpui::{Context, Window};
use navgator_core::{
    command::{Chord, Command},
    world::Place,
};
use serde_json::Map;
use std::sync::Arc;

const NEVER: [&str; 3] = ["off", "none", ""];

/// Leave it to the shell, once the page is done with its own work.
fn run(command: Command, window: &mut Window, cx: &mut Context<Page>) {
    window.defer(cx, move |window, cx| Ui::run(&command.into(), window, cx));
}

impl Page {
    pub(super) fn app(&mut self) -> Vec<Part> {
        if !self.measured {
            self.measure();
        }
        let config = self.host.config();
        let app = &config.app;
        let hotkey = app.hotkey.parse::<Chord>().ok();
        let hotkey = hotkey.filter(|_| !NEVER.contains(&app.hotkey.as_str()));
        let mut row = Row::new("app.hotkey", "Key from everywhere")
            .about("Shows and hides navgator, whatever app you are in")
            .words("hotkey global shortcut")
            .enter(|page, window, cx| page.record_hotkey(window, cx));
        if hotkey.is_none() {
            row = row.value("none");
        }
        let keys = hotkey.into_iter().map(|chord| super::parts::Key {
            chord,
            remove: Some(act(|page, _, cx| {
                page.set("Key from everywhere: none", "app.hotkey", "off".into(), cx);
            })),
        });
        let mut parts = vec![
            title("Window"),
            row.control(Control::Keys(keys.collect())).into(),
            Row::new(
                "app.hide_on_blur",
                "Hide when another window takes the keyboard",
            )
            .words("blur focus")
            .control(switch(
                "Hide when another window takes the keyboard",
                "app.hide_on_blur",
                app.hide_on_blur,
            ))
            .into(),
        ];
        if let Some(on) = platform::starts_at_login() {
            parts.push(
                Row::new("app.login", "Start at login")
                    .about("The key works right after you sign in")
                    .words("launch autostart")
                    .control(Control::Switch {
                        on,
                        turn: act(move |page, _, cx| {
                            let result = platform::set_start_at_login(!on);
                            page.finish(result);
                            page.refresh(cx);
                        }),
                    })
                    .into(),
            );
        }
        let terminal = app.terminal.as_deref();
        parts.push(
            Row::new("app.terminal", "Terminal")
                .about(terminal.map_or_else(|| "Found by itself".to_string(), join_words))
                .words("ghostty iterm program shell")
                .control(Control::Button("Change".into()))
                .enter(|page, window, cx| page.edit_terminal(window, cx))
                .into(),
        );
        let clear_sites = if self.is_sure("app.sites") {
            "Clear it now"
        } else {
            "Clear"
        };
        parts.extend([
            title("Files"),
            Row::new("app.config", "Config file")
                .icon(sign(Command::OpenConfig.icon()))
                .about(self.shown(navgator_core::config::FILE))
                .words("toml dotfiles")
                .control(Control::Button("Open".into()))
                .enter(|_, window, cx| run(Command::OpenConfig, window, cx))
                .into(),
            Row::new("app.cache", "Cache")
                .icon(sign("\u{f0a0}"))
                .about("Lists, previews and pictures. It fills again by itself.")
                .value(self.cache.map(bytes).unwrap_or_default())
                .words("storage size disk")
                .control(Control::Button("Clear".into()))
                .enter(|page, _, cx| page.clear_cache(cx))
                .into(),
            Row::new("app.sites", "Website data")
                .icon(sign("\u{f0ac}"))
                .about(if self.is_sure("app.sites") {
                    "You sign in again on every website. This cannot be undone."
                } else {
                    "Cookies and sign-ins of the websites in the preview"
                })
                .words("cookies privacy webkit login")
                .control(Control::Button(clear_sites.into()))
                .enter(|page, window, cx| page.clear_sites(window, cx))
                .into(),
            Part::Note(format!("navgator {}", env!("CARGO_PKG_VERSION")).into()),
        ]);
        parts
    }

    /// The path of one of our files, as people read it.
    fn shown(&self, name: &str) -> String {
        let world = self.host.world();
        let path = world.path(Place::Config, name);
        path.map(|path| world.show_path(&path)).unwrap_or_default()
    }

    pub(super) fn is_sure(&self, key: &str) -> bool {
        self.sure.as_deref() == Some(key)
    }

    /// Ask how much the cache holds.
    pub(super) fn measure(&mut self) {
        self.measured = true;
        let (world, send) = (Arc::clone(self.host.world()), self.news.clone());
        let job = move || {
            // The page may be closed by now.
            let _ = send.send(News::Cache(world.size(Place::Cache)));
        };
        self.host.world().spawn(true, Box::new(job));
    }

    fn clear_cache(&mut self, cx: &mut Context<Self>) {
        let (host, send) = (Arc::clone(&self.host), self.news.clone());
        let job = move || {
            let _ = send.send(News::Cleared(host.clear_cache()));
        };
        self.host.world().spawn(true, Box::new(job));
        cx.emit(SettingsEvent::Say("The cache fills again".to_string()));
    }

    fn clear_sites(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_sure("app.sites") {
            self.sure = None;
            run(Command::ForgetSites, window, cx);
        } else {
            self.sure = Some("app.sites".into());
        }
        self.refresh(cx);
    }

    fn edit_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = serde_json::to_value(&self.host.config().app).unwrap_or_default();
        let old = config.as_object().cloned().unwrap_or_else(Map::new);
        let plan = Plan::new("terminal", "Program and its arguments", Shape::Words)
            .hint("{script} is the script to run, such as: open -na Ghostty --args -e {script}. Leave it empty for Ghostty or Terminal.");
        self.edit(Edit::Terminal, vec![plan], old, window, cx);
    }
}
