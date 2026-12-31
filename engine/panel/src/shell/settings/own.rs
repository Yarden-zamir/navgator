//! Sections: the actions and the previews that the user adds, and which of the
//! previews show.

use super::{
    editor::Edit,
    parts::{act, edit, Act, Control, Group, Key, Parts, Row},
    Page, Section,
};
use crate::shell::{
    config::{entries, lost},
    form::words::{count, join_words},
};
use navgator_core::{
    config::{self, Config},
    problem::Problem,
    user,
};
use serde_json::{json, Value};

/// `lang:rust · code {path}`
fn told(run: &[String], address: Option<&String>, when: &str) -> String {
    let does = address.cloned().unwrap_or_else(|| join_words(run));
    match when {
        "" => does,
        when => format!("{when} · {does}"),
    }
}

/// Set one value that follows from the one of that moment.
fn adjust(
    what: String,
    path: &'static str,
    value: impl Fn(&Config) -> Result<Value, Problem> + 'static,
) -> Act {
    act(move |page, cx| {
        let result = page.edits.adjust(&what, path, &value);
        page.did(result, cx);
    })
}

impl Page {
    pub(super) fn actions(&self, parts: &mut Parts) {
        let config = self.host.config();
        let keymap = config.keymap().unwrap_or_default();
        parts.title("Your actions", "they come before those of the plugins");
        let all = config.actions.iter().zip(entries(&config, "actions"));
        for (at, (action, entry)) in all.enumerate() {
            let chords = keymap.chords_that(|bound| bound.fits(user::ID, &action.id));
            let chords = chords.into_iter().cloned();
            let keys = chords.map(|chord| Key { chord, remove: None });
            parts.row(
                Row::entry("actions", at, &entry, action.label.clone())
                    .sign("\u{f0e7}")
                    .icon(action.icon.as_deref().map(config::icon))
                    .about(told(&action.run, action.open.as_ref(), action.when.text()))
                    .words("action program")
                    .control(Control::Keys(keys.collect())),
            );
        }
        parts.row(
            Row::new("add:action", "Add an action")
                .sign("\u{f067}")
                .about("A program (started without a shell) or an address, with the values of the selected item")
                .words("new action program command")
                .button("Add…", edit(Edit::New("actions", json!({})))),
        );
        let recipes = count(config.create.len(), "recipe");
        parts.row(
            Row::in_the_file("create", "Your own ways to create something", recipes)
                .about("[[create]] of the config has them: a form and the program that it runs"),
        );
        let others = count(config.action_overrides.len(), "action");
        parts.row(
            Row::in_the_file("action_overrides", "Hidden or moved actions of plugins", others)
                .about(
                    "The menu of all actions of an item changes them. [action_overrides] has them",
                ),
        );
        parts.title("Keys for actions", "");
        let about = "Yours and those of the plugins can each have one";
        parts.row(Row::link("actions.keys", Section::Keys, about));
    }

    pub(super) fn previews(&mut self, parts: &mut Parts) {
        self.look_what_plugins_bring();
        let config = self.host.config();
        parts.title("Your previews", "");
        let all = config.previews.iter().zip(entries(&config, "previews"));
        for (at, (preview, entry)) in all.enumerate() {
            parts.row(
                Row::entry("previews", at, &entry, preview.title.clone())
                    .sign("\u{f06e}")
                    .icon(preview.icon.as_deref().map(config::icon))
                    .about(told(&preview.run, preview.site.as_ref(), preview.when.text()))
                    .words("preview tab website"),
            );
        }
        parts.row(
            Row::new("add:preview", "Add a preview")
                .sign("\u{f067}")
                .about("A website for each item (WKWebView), or what a program prints (Markdown, ANSI colors)")
                .words("new preview tab website")
                .button("Add…", edit(Edit::New("previews", json!({})))),
        );
        let mut times =
            vec![("Never", "off"), ("An hour", "1h"), ("A day", "1d"), ("A week", "7d")];
        let now = config.preview.remember.as_str();
        let on = times.iter().position(|(_, time)| *time == now).unwrap_or_else(|| {
            // Another time of the config has a place of its own.
            times.push((now, now));
            times.len() - 1
        });
        let times = times.into_iter().map(|(name, time)| (name.to_string().into(), json!(time)));
        parts.row(
            Row::new("preview.remember", "Come back to the same tab")
                .sign("\u{f1da}")
                .about("For how long an item shows the preview that you chose last")
                .words("remember preview tab time")
                .choice(times.collect(), on),
        );
        for (at, layout) in config.preview.layouts.iter().enumerate() {
            let (what, was) = (format!("Rows for {}", layout.when), layout.clone());
            let rows = layout.rows();
            let (top, bottom, off) = (rows.top.len(), rows.bottom.len(), rows.off.len());
            let remove = adjust(format!("{what}: gone"), "preview.layouts", move |config| {
                let mut left = config.preview.layouts.clone();
                left.retain(|one| *one != was);
                match left.len() == config.preview.layouts.len() {
                    true => Err(lost()),
                    false => Ok(json!(left)),
                }
            });
            parts.row(
                Row::new(format!("layout:{at}"), what)
                    .sign("\u{f0c9}")
                    .about(format!("{top} in order, {bottom} in the lower row, {off} off"))
                    .words("preview rows layout")
                    .remove(remove),
            );
        }
        let note =
            "where an item has them. The + beside the tabs puts them in two rows and in order";
        let (brings, mut tabs) = (self.brings(), Vec::new());
        // Those that the user wrote are above. To take one away, remove it.
        for info in self.host.plugins().filter(|info| info.id != user::ID) {
            let previews = brings.get(&info.id).into_iter().flat_map(|brings| &brings.previews);
            for (key, name) in previews {
                let on = !config.preview.off.contains(key);
                let name = if name.is_empty() { &info.name } else { name };
                let mut about = if *name == info.name { &info.about } else { &info.name }.clone();
                if config.preview.rows().is_below(key) {
                    about += ", in the lower row";
                }
                let what = format!("{name}: {}", if on { "off" } else { "on" });
                let mine = key.clone();
                let turn = adjust(what, "preview.off", move |config| {
                    let mut off = config.preview.off.clone();
                    off.retain(|have| *have != mine);
                    off.extend(on.then(|| mine.clone()));
                    Ok(json!(off))
                });
                let row = Row::new(format!("tab:{key}"), name.clone())
                    .sign("\u{f06e}")
                    .icon(info.icon.clone())
                    .about(about)
                    .words("preview tab hide show")
                    .switch(on, turn);
                tabs.push(Row { off: !on, ..row });
            }
        }
        if tabs.is_empty() && self.asked.waits_for_plugins() {
            parts.title("Show these", note);
            parts.note("Asking the plugins");
        }
        let group = Group {
            key: "fold:previews",
            title: "Show these",
            note,
            holds: count(tabs.len(), "preview"),
            open: true,
        };
        parts.fold(group, tabs);
    }
}
