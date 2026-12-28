//! Section: every command and action with its keys.

use super::{
    parts::{act, sign, Control, Key, Part, Row},
    Page,
};
use crate::{
    platform,
    shell::{
        config::Now,
        form::recorder::{self, name_of, place, Heard, Taken},
    },
};
use gpui::{Context, SharedString, Window};
use navgator_core::{
    command::{Bound, Chord, Command, Keymap, Where},
    problem::Problem,
    rebind::{self, Owner},
};
use std::collections::BTreeMap;

/// More actions of one plugin than anybody reads through.
const MANY: usize = 20;

/// What the next key is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Recording {
    /// A new key for this one.
    For(Bound),
    /// The key from everywhere.
    Hotkey,
    /// Show what a key does.
    Find,
    /// It belongs to something else: take it, or leave it there?
    Taken { taken: Taken, wanted: Bound },
}

impl Page {
    /// The names of all actions by their ids: those of the user, those that
    /// have a key, and those of the items that there are.
    fn known_actions(&self) -> BTreeMap<String, String> {
        let config = self.host.config();
        let mut all = BTreeMap::new();
        for name in config.keys.values() {
            let is_command = Command::ALL.iter().any(|one| one.id() == name);
            if !is_command && name != "off" {
                all.insert(name.clone(), name.clone());
            }
        }
        for brings in self.brings.values() {
            all.extend(brings.actions.clone());
        }
        let yours = config.actions.iter();
        all.extend(yours.map(|one| (one.id.clone(), one.label.clone())));
        all
    }

    pub(super) fn keys(&mut self) -> Vec<Part> {
        self.look_what_plugins_bring();
        let keymap = self.host.config().keymap().unwrap_or_default();
        let mut find = Row::new("keys.find", "What does a key do?")
            .icon(sign("\u{f11c}"))
            .words("find search press shortcut")
            .control(Control::Button("Press it".into()))
            .enter(|page, window, cx| page.record(Recording::Find, window, cx));
        if let Some(chord) = &self.pressed {
            find = find
                .value(chord.signs())
                .more("Show all keys", |page, _, cx| {
                    page.pressed = None;
                    page.refresh(cx);
                });
        }
        let mut parts = vec![Part::from(find)];
        for at in [
            Where::Always,
            Where::List,
            Where::Preview,
            Where::Menu,
            Where::Form,
            Where::Settings,
        ] {
            let commands = Command::ALL.iter().filter(|command| command.place() == at);
            let rows = commands.filter_map(|command| {
                let row = self.key_row(&keymap, Bound::Command(*command))?;
                Some(row.icon(sign(command.icon())).into())
            });
            let rows = rows.collect::<Vec<Part>>();
            if !rows.is_empty() {
                parts.push(Part::Title(place(at).into(), SharedString::default()));
                parts.extend(rows);
            }
        }
        // The scripts of every project would bury the rest.
        let mut known = self.known_actions();
        let mut folded = 0;
        if !self.searches() && self.pressed.is_none() {
            let many = self.brings.values().map(|brings| &brings.actions);
            for id in many
                .filter(|all| all.len() > MANY)
                .flat_map(|all| all.keys())
            {
                let free = keymap.chords(&Bound::Action(id.clone())).is_empty();
                if free && known.remove(id).is_some() {
                    folded += 1;
                }
            }
        }
        let actions = known.into_iter().filter_map(|(id, label)| {
            let mut row = self.key_row(&keymap, Bound::Action(id))?;
            row.label = label.into();
            Some(row.icon(sign("\u{f0e7}")).into())
        });
        let actions = actions.collect::<Vec<Part>>();
        if !actions.is_empty() {
            parts.push(Part::Title(
                "Actions".into(),
                "for the selected item".into(),
            ));
            parts.extend(actions);
        }
        if folded > 0 {
            parts.push(Part::Note(
                format!("{folded} more, such as the scripts of projects. Search for one.").into(),
            ));
        }
        if self.pressed.is_some() && parts.len() == 1 {
            parts.push(Part::Note(
                "This key does nothing. Give it to a command or an action.".into(),
            ));
        }
        parts
    }

    /// `None` while the user asks for a key that this one does not have.
    fn key_row(&self, keymap: &Keymap, bound: Bound) -> Option<Row> {
        let chords = keymap.chords(&bound);
        if let Some(pressed) = &self.pressed {
            if !chords.contains(&pressed) {
                return None;
            }
        }
        let id = match &bound {
            Bound::Command(command) => command.id().to_string(),
            Bound::Action(id) => format!("action/{id}"),
            Bound::Off => return None,
        };
        let signs = chords
            .iter()
            .map(|chord| format!("{} {chord}", chord.signs()));
        let words = format!("key shortcut {id} {}", signs.collect::<Vec<_>>().join(" "));
        let keys = chords.into_iter().cloned().map(|chord| {
            let (from, taken) = (bound.clone(), chord.clone());
            let remove = rebind::can_unbind(&chord, &bound)
                .then(|| act(move |page, _, cx| page.unbind(&taken, &from, cx)));
            Key { chord, remove }
        });
        let keys = keys.collect::<Vec<_>>();
        let last = keys.iter().rev().find_map(|key| key.remove.clone());
        let title: SharedString = match &bound {
            Bound::Command(command) => command.title().into(),
            Bound::Action(id) => id.clone().into(),
            Bound::Off => return None,
        };
        let wanted = bound.clone();
        let mut row = Row::new(format!("key:{id}"), title)
            .words(words)
            .control(Control::Keys(keys))
            .enter(move |page, window, cx| {
                page.record(Recording::For(wanted.clone()), window, cx);
            });
        row.remove = last;
        if rebind::is_changed(keymap, &bound) && matches!(bound, Bound::Command(_)) {
            row = row.more("Built-in keys", move |page, _, cx| {
                let what = format!("Built-in keys: {}", name_of(&page.host, &bound));
                let reset = |now: &mut Now| {
                    now.keys(|keys| rebind::reset(keys, &bound));
                    Ok(())
                };
                page.change(&what, reset, cx);
            });
        }
        Some(row)
    }

    // ----------------------------------------------------------- recording

    pub(super) fn record(
        &mut self,
        recording: Recording,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_editor(cx);
        self.problem = None;
        self.recording = Some(recording);
        // The key must not land in a text.
        self.focus(window, cx);
        cx.notify();
    }

    pub(super) fn record_hotkey(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_editor(cx);
        self.problem = None;
        self.recording = Some(Recording::Hotkey);
        // The key of now would hide the panel in place of being recorded.
        if let Err(problem) = platform::set_hotkey("off") {
            self.finish(Err(problem));
        }
        self.focus(window, cx);
        cx.notify();
    }

    /// Give up, and let the key from everywhere work again.
    pub fn stop_recording(&mut self) {
        if self.recording.take() == Some(Recording::Hotkey) {
            if let Err(problem) = platform::set_hotkey(&self.host.config().app.hotkey) {
                self.finish(Err(problem));
            }
        }
    }

    pub(super) fn recorded(
        &mut self,
        chords: &[Chord],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.recording.take() {
            Some(Recording::For(wanted)) => {
                let name = name_of(&self.host, &wanted);
                match recorder::hear(&self.host, chords, &wanted, &name) {
                    Heard::Stop => {}
                    Heard::Refused(problem) => {
                        self.finish(Err(problem));
                    }
                    Heard::Free(chord) => self.bind(&chord, &wanted, &[], cx),
                    Heard::Taken(taken) => {
                        self.recording = Some(Recording::Taken { taken, wanted });
                        // The question hangs below the row.
                        self.scroll.scroll_to_item(self.at);
                    }
                }
            }
            Some(Recording::Hotkey) => self.use_hotkey(&chords[0], cx),
            Some(Recording::Find) => {
                let keymap = self.host.config().keymap().unwrap_or_default();
                // The app takes the first name that it knows too.
                let known = |chord: &&Chord| keymap.all().any(|(_, have, _)| have == *chord);
                self.pressed = chords.iter().find(known).or(chords.first()).cloned();
                self.refresh(cx);
            }
            other => self.recording = other,
        }
        self.focus(window, cx);
        cx.notify();
    }

    /// Yes, take the key from what had it.
    pub(super) fn take_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Recording::Taken { taken, wanted }) = self.recording.take() {
            self.bind(&taken.chord, &wanted, &taken.owners, cx);
        }
        self.focus(window, cx);
    }

    fn use_hotkey(&mut self, chord: &Chord, cx: &mut Context<Self>) {
        let old = self.host.config().app.hotkey.clone();
        // Ask macOS first: a key that it refuses must not get into the config.
        match platform::set_hotkey(&chord.to_string()) {
            Ok(()) => {
                let what = format!("Key from everywhere: {}", chord.signs());
                self.set(&what, "app.hotkey", chord.to_string().into(), cx);
            }
            Err(problem) => {
                // The old one worked a moment ago.
                let back = platform::set_hotkey(&old).err();
                self.finish(Err(back.unwrap_or(problem)));
                self.refresh(cx);
            }
        }
    }

    // ------------------------------------------------------------- changes

    /// `seen` is who had the key when the user said so.
    fn bind(&mut self, chord: &Chord, wanted: &Bound, seen: &[Owner], cx: &mut Context<Self>) {
        let what = format!("{} for {}", chord.signs(), name_of(&self.host, wanted));
        let host = self.host.clone();
        let bind = |now: &mut Now| now.bind(chord, wanted, seen, |bound| name_of(&host, bound));
        self.change(&what, bind, cx);
    }

    fn unbind(&mut self, chord: &Chord, from: &Bound, cx: &mut Context<Self>) {
        let (key, name) = (chord.signs(), name_of(&self.host, from));
        let unbind = |now: &mut Now| {
            let keymap = now.config.keymap().unwrap_or_default();
            if !keymap.chords(from).contains(&chord) {
                let title = format!("{key} does not belong to “{name}” any more");
                let why = "Another program changed the config, so nothing was saved.";
                return Err(Problem::new(title).because(why));
            }
            now.keys(|keys| rebind::unbind(keys, chord, from));
            Ok(())
        };
        self.change(&format!("No {key} for {name}"), unbind, cx);
    }
}
