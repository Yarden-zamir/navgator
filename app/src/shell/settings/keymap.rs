//! Section: every command and action with its keys.

use super::{
    parts::{act, Act, Control, Key, Parts, Row},
    Page,
};
use crate::{
    platform,
    shell::{
        config::Now,
        form::recorder::{self, name_of, place, Heard, Taken},
    },
};
use gpui::Context;
use navgator_core::{
    command::{Bound, Chord, Command, Keymap, Mods, Where},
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

pub(super) fn record(recording: Recording) -> Act {
    act(move |page, cx| page.record(recording.clone(), cx))
}

impl Page {
    /// The names of all actions by their ids: those of the user, those that
    /// have a key, and those of the items that there are.
    fn known_actions(&self) -> BTreeMap<String, String> {
        let config = self.host.config();
        let is_action = |name: &&String| {
            *name != "off" && !Command::ALL.iter().any(|command| command.id() == **name)
        };
        let bound = config.keys.values().filter(is_action);
        let mut all = bound.map(|id| (id.clone(), id.clone())).collect::<BTreeMap<_, _>>();
        all.extend(self.brings.values().flat_map(|brings| brings.actions.clone()));
        all.extend(config.actions.iter().map(|one| (one.id.clone(), one.label.clone())));
        all
    }

    pub(super) fn keys(&mut self, parts: &mut Parts) {
        self.look_what_plugins_bring();
        let keymap = self.host.config().keymap().unwrap_or_default();
        let mut find = Row::new("keys.find", "What does a key do?")
            .sign("\u{f11c}")
            .words("find search press shortcut")
            .button("Press it", record(Recording::Find));
        if let Some(chord) = &self.pressed {
            let all = act(|page, cx| {
                page.pressed = None;
                page.refresh(cx);
            });
            find = find.value(chord.signs()).more("Show all keys", all);
        }
        parts.row(find);
        for at in
            [Where::Always, Where::List, Where::Preview, Where::Menu, Where::Form, Where::Settings]
        {
            let commands = Command::ALL.iter().filter(|command| command.place() == at);
            let rows = commands.filter_map(|command| {
                let bound = Bound::Command(*command);
                let row = self.key_row(&keymap, command.id(), command.title(), bound)?;
                Some(row.sign(command.icon()))
            });
            parts.group(place(at), "", rows);
        }
        // The scripts of every project would bury the rest.
        let mut known = self.known_actions();
        let all = known.len();
        if !self.searches() && self.pressed.is_none() {
            let many = self.brings.values().map(|brings| &brings.actions);
            let many = many.filter(|all| all.len() > MANY).flat_map(|all| all.keys());
            for id in many {
                if keymap.chords(&Bound::Action(id.clone())).is_empty() {
                    known.remove(id);
                }
            }
        }
        let folded = all - known.len();
        let rows = known.into_iter().filter_map(|(id, label)| {
            let row = self.key_row(&keymap, &format!("action/{id}"), &label, Bound::Action(id))?;
            Some(row.sign("\u{f0e7}"))
        });
        parts.group("Actions", "for the selected item", rows);
        if folded > 0 {
            parts.note(format!("{folded} more, such as the scripts of projects. Search for one."));
        }
        if self.pressed.is_some() && parts.0.len() == 1 {
            parts.note("This key does nothing. Give it to a command or an action.");
        }
    }

    /// `None` while the user asks for a key that this one does not have.
    fn key_row(&self, keymap: &Keymap, id: &str, title: &str, bound: Bound) -> Option<Row> {
        let chords = keymap.chords(&bound);
        if self.pressed.as_ref().is_some_and(|pressed| !chords.contains(&pressed)) {
            return None;
        }
        let signs = chords.iter().map(|chord| format!(" {} {chord}", chord.signs()));
        let words = format!("key shortcut {id}{}", signs.collect::<String>());
        let keys = chords.into_iter().cloned().map(|chord| {
            let (from, taken) = (bound.clone(), chord.clone());
            let remove = act(move |page, cx| page.unbind(&taken, &from, cx));
            let remove = rebind::can_unbind(&chord, &bound).then_some(remove);
            Key { chord, remove }
        });
        let keys = keys.collect::<Vec<_>>();
        let last = keys.iter().rev().find_map(|key| key.remove.clone());
        let mut row = Row::new(format!("key:{id}"), title.to_string())
            .words(words)
            .control(Control::Keys(keys))
            .enter(record(Recording::For(bound.clone())));
        row.remove = last;
        if matches!(bound, Bound::Command(_)) && rebind::is_changed(keymap, &bound) {
            let what = format!("Built-in keys: {title}");
            let reset = act(move |page, cx| {
                let reset = |now: &mut Now| {
                    now.keys(|keys| rebind::reset(keys, &bound));
                    Ok(())
                };
                let result = page.edits.change(&what, reset);
                page.did(result, cx);
            });
            row = row.more("Built-in keys", reset);
        }
        Some(row)
    }

    // ----------------------------------------------------------- recording

    /// The next key is for this and must not land in a text.
    pub(super) fn record(&mut self, recording: Recording, cx: &mut Context<Self>) {
        self.editor = None;
        self.problem = None;
        // The key of now would hide the panel in place of being recorded.
        if recording == Recording::Hotkey {
            let result = platform::set_hotkey("off");
            self.did(result, cx);
        }
        self.recording = Some(recording);
        cx.notify();
    }

    /// The next key is recorded.
    pub(super) fn waits(&self) -> bool {
        !matches!(self.recording, None | Some(Recording::Taken { .. }))
    }

    /// Give up, and let the key from everywhere work again.
    pub fn stop_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording.take() == Some(Recording::Hotkey) {
            let result = platform::set_hotkey(&self.host.config().app.hotkey);
            self.did(result, cx);
        }
    }

    pub(super) fn recorded(&mut self, chords: &[Chord], cx: &mut Context<Self>) {
        let chord = &chords[0];
        let gives_up = chord.key == "escape" && chord.mods == Mods::default();
        match self.recording.clone() {
            Some(Recording::For(wanted)) => {
                self.recording = None;
                let name = name_of(&self.host, &wanted);
                match recorder::hear(&self.host, chords, &wanted, &name) {
                    Heard::Stop => {}
                    Heard::Refused(problem) => self.fail(problem, cx),
                    Heard::Free(chord) => self.bind(&chord, &wanted, &[], cx),
                    Heard::Taken(taken) => {
                        self.recording = Some(Recording::Taken { taken, wanted });
                        // The question hangs below the row.
                        self.scroll.scroll_to_item(self.at);
                    }
                }
            }
            _ if gives_up => self.stop_recording(cx),
            Some(Recording::Hotkey) => match recorder::refused(chord) {
                Some(problem) => {
                    self.stop_recording(cx);
                    self.fail(problem, cx);
                }
                None => self.use_hotkey(chord, cx),
            },
            _ => {
                self.recording = None;
                let keymap = self.host.config().keymap().unwrap_or_default();
                // The app takes the first name that it knows too.
                let known = |chord: &&Chord| keymap.all().any(|(_, have, _)| have == *chord);
                self.pressed = chords.iter().find(known).or(chords.first()).cloned();
                self.refresh(cx);
            }
        }
    }

    /// Whether to take the key from what had it.
    pub(super) fn answer(&mut self, yes: bool, cx: &mut Context<Self>) {
        if let (Some(Recording::Taken { taken, wanted }), true) = (self.recording.take(), yes) {
            self.bind(&taken.chord, &wanted, &taken.owners, cx);
        }
    }

    fn use_hotkey(&mut self, chord: &Chord, cx: &mut Context<Self>) {
        // Ask macOS first: a key that it refuses must not get into the config.
        if let Err(problem) = platform::set_hotkey(&chord.to_string()) {
            // The old one worked a moment ago. If it does not, that is worse.
            self.stop_recording(cx);
            if self.problem.is_none() {
                self.fail(problem, cx);
            }
            return;
        }
        self.recording = None;
        let what = format!("Key from everywhere: {}", chord.signs());
        self.set(&what, "app.hotkey", chord.to_string().into(), cx);
    }

    fn fail(&mut self, problem: Problem, cx: &mut Context<Self>) {
        self.did(Err::<(), _>(problem), cx);
    }

    // ------------------------------------------------------------- changes

    /// `seen` is who had the key when the user said so.
    fn bind(&mut self, chord: &Chord, wanted: &Bound, seen: &[Owner], cx: &mut Context<Self>) {
        let what = format!("{} for {}", chord.signs(), name_of(&self.host, wanted));
        let name = |bound: &Bound| name_of(&self.host, bound);
        let result = self.edits.change(&what, |now| now.bind(chord, wanted, seen, name));
        self.did(result, cx);
    }

    fn unbind(&mut self, chord: &Chord, from: &Bound, cx: &mut Context<Self>) {
        let (key, name) = (chord.signs(), name_of(&self.host, from));
        let result = self.edits.change(&format!("No {key} for {name}"), |now| {
            let keymap = now.config.keymap().unwrap_or_default();
            if !keymap.chords(from).contains(&chord) {
                return Err(Problem::new(format!("{key} does not belong to “{name}” any more"))
                    .because("Another program changed the config, so nothing was saved."));
            }
            now.keys(|keys| rebind::unbind(keys, chord, from));
            Ok(())
        });
        self.did(result, cx);
    }
}
