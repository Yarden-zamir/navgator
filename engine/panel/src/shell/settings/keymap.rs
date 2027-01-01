//! Section: every command and action with its keys.

use super::{
    parts::{act, adjust, Act, Control, Group, Key, Parts, Row},
    Page, Section,
};
use crate::{
    platform,
    shell::form::{
        recorder::{self, name_of, place, Heard, Taken},
        words::count,
    },
};
use gpui::{Context, Window};
use navgator_core::{
    command::{Bound, Chord, Command, Keymap, Mods, Where},
    config::{
        change::{lost, Now},
        Config, Doing, Shortcut, Source,
    },
    host::Brings,
    item::{Item, ItemId},
    name::ActionName,
    problem::Problem,
    rebind::{self, Owner},
    user,
};
use serde_json::json;
use std::collections::BTreeMap;

/// More actions of one plugin than anybody reads through.
const MANY: usize = 20;

/// Items of a plugin that are asked for an action, while the user waits.
const MOST_TRIED: usize = 300;

/// The row that finds what a key does.
const FIND: &str = "keys.find";

const PLACES: [Where; 6] =
    [Where::Always, Where::List, Where::Preview, Where::Menu, Where::Form, Where::Settings];

/// "12 commands, 14 keys". Without a word for the rows, only the keys.
fn holds(rows: &[Row], word: Option<&str>) -> String {
    let keys = count(rows.iter().map(|row| row.chords().len()).sum(), "key");
    word.map_or_else(|| keys.clone(), |word| format!("{}, {keys}", count(rows.len(), word)))
}

/// What the next key is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Recording {
    /// A new key for this one.
    For(Bound),
    /// The key from everywhere.
    Hotkey,
    /// A key for this in every app, in place of the one that it has so far.
    Shortcut(Option<String>, Shortcut),
    /// Show what a key does.
    Find,
    /// It belongs to something else: take it, or leave it there?
    Taken { taken: Taken, wanted: Bound },
}

/// A key that belongs to a plugin.
pub struct PluginKey {
    /// Its row on the page of the keys.
    pub row: String,
    pub signs: String,
    /// What it does, and where.
    pub does: String,
}

/// Which plugin something is of, also while it is off.
struct Owners<'a> {
    names: Vec<(String, String)>,
    brings: &'a BTreeMap<String, Brings>,
    config: &'a Config,
}

impl Owners<'_> {
    /// The id and the name of the plugin with this action.
    fn of(&self, action: &str) -> Option<&(String, String)> {
        let whole = |id: &str| action.strip_prefix(id).is_some_and(|rest| rest.starts_with(':'));
        let has = |id: &str| {
            let one = self.brings.get(id);
            one.is_some_and(|one| {
                one.actions.contains_key(action) || one.asleep.contains_key(action)
            })
        };
        let mut all = self.names.iter();
        all.find(|(id, _)| whole(id)).or_else(|| self.names.iter().find(|(id, _)| has(id)))
    }

    /// The same for a shortcut: of its action, or of the list that it opens.
    fn behind(&self, does: &Shortcut) -> Option<&(String, String)> {
        match does {
            Shortcut::Run(doing) => self.of(&doing.run),
            Shortcut::Press(_) => None,
            Shortcut::Search(text) => {
                let list = text.split_whitespace().find_map(|word| word.strip_prefix("in:"))?;
                let named = |source: &&Source| source.name().eq_ignore_ascii_case(list);
                let source = self.config.sources.iter().find(named);
                let plugin = source.map_or(list, |source| &source.plugin);
                self.names.iter().find(|(id, _)| id == plugin)
            }
        }
    }
}

pub(super) fn record(recording: Recording) -> Act {
    act(move |page, cx| page.record(recording.clone(), cx))
}

impl Page {
    /// What all actions are called: those of the user, those that have a key,
    /// and those of the items that there are.
    fn known_actions(&self) -> BTreeMap<ActionName, String> {
        let (config, brings) = (self.host.config(), self.brings());
        let bound = config.keys.values().filter_map(|name| match Bound::from(name.as_str()) {
            Bound::Action(name) => {
                let label = name_of(&self.host, &brings, &Bound::Action(name.clone()));
                Some((name, label))
            }
            _ => None,
        });
        let mut all = bound.collect::<BTreeMap<_, _>>();
        let mut add = |plugin: &str, id: &str, label: &str| {
            let name = ActionName::short(plugin, id);
            // Several plugins can have one, and each has a row then.
            let label = match name.as_str() == id {
                true => label.to_string(),
                false => format!("{label} · {plugin}"),
            };
            all.insert(name, label);
        };
        for (plugin, brings) in brings.iter() {
            brings.actions.iter().for_each(|(id, label)| add(plugin, id, label));
        }
        config.actions.iter().for_each(|one| add(user::ID, &one.id, &one.label));
        all
    }

    /// Every key of each plugin, by its id.
    pub(super) fn keys_of_plugins(&self) -> BTreeMap<String, Vec<PluginKey>> {
        let (config, brings) = (self.host.config(), self.brings());
        let owners = Owners { names: self.host.plugin_names(), brings: &brings, config: &config };
        let mut all = BTreeMap::<String, Vec<PluginKey>>::new();
        let mut add = |owner: Option<&(String, String)>, row: String, key: &str, does: String| {
            let signs = key.parse::<Chord>().map_or(key.to_string(), |chord| chord.signs());
            if let Some((id, _)) = owner {
                all.entry(id.clone()).or_default().push(PluginKey { row, signs, does });
            }
        };
        for (key, name) in &config.keys {
            let bound = Bound::from(name.as_str());
            if let Bound::Action(name) = &bound {
                let owner = owners.of(name.as_str());
                let does = name_of(&self.host, &brings, &bound);
                let row = format!("yours:key:action/{name}");
                add(owner, row, key, format!("{does}, in the panel"));
            }
        }
        for (key, does) in &config.shortcuts {
            let says = format!("{}, in every app", self.does(does).1);
            add(owners.behind(does), format!("shortcut:{key}"), key, says);
        }
        all
    }

    /// Show this row, or all that the plugin of the open form could have.
    pub(super) fn show_keys(
        &mut self,
        row: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = self.edited.clone();
        self.open(Section::Keys, window, cx);
        self.came_from = Some(from.key);
        if let Some(row) = row {
            return self.select(row, cx);
        }
        self.text = format!("keys {}", from.label).to_lowercase();
        let text = self.text.clone();
        self.search.update(cx, |input, cx| input.set_value(text, window, cx));
        self.refresh(cx);
    }

    pub(super) fn keys(&mut self, parts: &mut Parts) {
        self.look_what_plugins_bring();
        let config = self.host.config();
        let keymap = config.keymap().unwrap_or_default();
        let brings = self.brings();
        let owners = Owners { names: self.host.plugin_names(), brings: &brings, config: &config };
        let mut find = Row::new(FIND, "What does a key do?")
            .sign("\u{f11c}")
            .words("find search press shortcut")
            .button("Press it", record(Recording::Find));
        if let Some(chord) = &self.pressed {
            let all = act(|page, cx| page.forget_pressed(cx));
            find = find.value(chord.signs()).more("Show all keys", all);
        }
        parts.row(Row { always: true, ..find });
        let shortcuts = self.shortcuts(&config, &owners);
        parts.fold(
            Group {
                key: "fold:shortcuts".into(),
                title: "In every app",
                note: "also while the panel is hidden",
                holds: holds(&shortcuts, None),
                open: true,
            },
            shortcuts,
        );
        let commands = |at: Where| {
            let commands = Command::ALL.iter().filter(move |command| command.place() == at);
            commands.filter_map(|command| {
                let bound = Bound::Command(*command);
                let row = self.key_row(&owners, &keymap, command.id(), command.title(), bound)?;
                Some(row.sign(command.icon()))
            })
        };
        let mut known = self.known_actions();
        let action = |(name, label): (&ActionName, &String)| {
            let bound = Bound::Action(name.clone());
            let row = self.key_row(&owners, &keymap, &format!("action/{name}"), label, bound)?;
            let (name, owner) = (name.clone(), owners.of(name.as_str()).map(|(id, _)| id.clone()));
            let everywhere = act(move |page, cx| page.everywhere(&name, owner.as_deref(), cx));
            Some(row.sign("\u{f0e7}").more("Key for every app…", everywhere))
        };
        if !self.searches() && self.pressed.is_none() {
            // They stand below too, so that nothing jumps when it changes.
            let yours = PLACES.into_iter().flat_map(commands).filter(|row| row.reset.is_some());
            let bound = known.iter().filter_map(action);
            let yours = yours.chain(bound.filter(|row| !row.chords().is_empty()));
            let yours = yours.map(|row| Row { key: format!("yours:{}", row.key).into(), ..row });
            let yours = yours.collect::<Vec<_>>();
            parts.fold(
                Group {
                    key: "fold:yours".into(),
                    title: "Yours",
                    note: "what is not built in",
                    holds: holds(&yours, None),
                    open: true,
                },
                yours,
            );
        }
        for at in PLACES {
            let mut rows = commands(at).collect::<Vec<_>>();
            if self.searches() {
                rows.iter_mut().for_each(|row| row.value = place(at).into());
            }
            let group = Group {
                key: format!("fold:{at:?}").to_lowercase().into(),
                title: place(at),
                note: "",
                holds: holds(&rows, Some("command")),
                open: false,
            };
            parts.fold(group, rows);
        }
        // The scripts of every project would bury the rest.
        let all = known.len();
        if !self.searches() && self.pressed.is_none() {
            let brings = self.brings();
            for (plugin, brings) in brings.iter().filter(|(_, one)| one.actions.len() > MANY) {
                for name in brings.actions.keys().map(|id| ActionName::short(plugin, id)) {
                    if keymap.chords(&Bound::Action(name.clone())).is_empty() {
                        known.remove(&name);
                    }
                }
            }
        }
        let left_out = all - known.len();
        let rows = known.iter().filter_map(action).collect::<Vec<_>>();
        let group = Group {
            key: "fold:actions".into(),
            title: "Actions",
            note: "for the selected item",
            holds: holds(&rows, Some("action")),
            open: false,
        };
        if parts.fold(group, rows) && left_out > 0 {
            let text = "more, such as the scripts of projects. Search for one.";
            parts.note(format!("{left_out} {text}"));
        }
        if self.pressed.is_some() && parts.all.len() == 1 {
            parts.note("This key does nothing. Give it to a command or an action.");
        }
    }

    /// `None` while the user asks for a key that this one does not have.
    fn key_row(
        &self,
        owners: &Owners,
        keymap: &Keymap,
        id: &str,
        title: &str,
        bound: Bound,
    ) -> Option<Row> {
        let plugin = match &bound {
            Bound::Action(name) => owners.of(name.as_str()),
            _ => None,
        };
        let plugin = plugin.map_or("", |(_, name)| name);
        let chords = keymap.chords(&bound);
        if self.pressed.as_ref().is_some_and(|pressed| !chords.contains(&pressed)) {
            return None;
        }
        let signs = chords.iter().map(|chord| format!(" {} {chord}", chord.signs()));
        let words = format!("key shortcut {id} {plugin}{}", signs.collect::<String>());
        let mut about = Vec::new();
        if let Bound::Command(command) = bound {
            let gone = Keymap::built_in(command).into_iter().filter(|one| !chords.contains(&one));
            about.extend(gone.map(|chord| match keymap.find(command.place(), &chord) {
                None | Some(Bound::Off) => format!("{} is off", chord.signs()),
                Some(other) => {
                    let name = name_of(&self.host, &self.brings(), other);
                    format!("{} does “{name}” now", chord.signs())
                }
            }));
        }
        let everywhere = chords.iter().filter(|chord| {
            let keys = owners.config.shortcuts.keys();
            let mut keys = keys.filter_map(|key| key.parse::<Chord>().ok());
            keys.any(|key| key == ***chord)
        });
        about.extend(everywhere.map(|chord| {
            format!("{} works in every app, so it does not come here", chord.signs())
        }));
        let keys = chords.into_iter().cloned().map(|chord| {
            let (from, taken) = (bound.clone(), chord.clone());
            let remove = act(move |page, cx| page.unbind(&taken, &from, cx));
            let remove = rebind::can_unbind(&chord, &bound).then_some(remove);
            Key { chord, remove }
        });
        let keys = keys.collect::<Vec<_>>();
        let last = keys.iter().rev().find_map(|key| key.remove.clone());
        let mut row = Row::new(format!("key:{id}"), title.to_string())
            .about(about.join(". "))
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
                let result = page.host.change(&what, reset);
                page.did(result, cx);
            });
            row.reset = Some(reset);
        }
        Some(row)
    }

    /// What `[shortcuts]` has.
    fn shortcuts(&self, config: &Config, owners: &Owners) -> Vec<Row> {
        let rows = config.shortcuts.iter().filter_map(|(key, does)| {
            let chord = key.parse::<Chord>().ok()?;
            if self.pressed.as_ref().is_some_and(|pressed| *pressed != chord) {
                return None;
            }
            let (sign, label) = self.does(does);
            let plugin = owners.behind(does).map_or("", |(_, name)| name);
            let words = format!("key shortcut global {} {key} {plugin}", chord.signs());
            let (what, was) = (format!("No {} in every app", chord.signs()), key.clone());
            let remove = adjust(what, "shortcuts", move |config| {
                let mut all = config.shortcuts.clone();
                all.remove(&was).ok_or_else(lost)?;
                Ok(json!(all))
            });
            let keys = vec![Key { chord, remove: Some(remove.clone()) }];
            let row = Row::new(format!("shortcut:{key}"), label).sign(sign).words(words);
            let again = record(Recording::Shortcut(Some(key.clone()), does.clone()));
            Some(row.control(Control::Keys(keys)).enter(again).remove(remove))
        });
        rows.collect()
    }

    /// What a shortcut does, with its sign.
    fn does(&self, does: &Shortcut) -> (&'static str, String) {
        match does {
            Shortcut::Search(text) if text.is_empty() => {
                ("\u{f2d0}", "Show or hide the panel".to_string())
            }
            Shortcut::Search(text) => ("\u{f002}", format!("Search {text}")),
            Shortcut::Press(keys) => {
                let chord = keys.press.parse::<Chord>();
                let signs = chord.map_or_else(|_| keys.press.clone(), |chord| chord.signs());
                ("\u{f11c}", format!("Press {signs}"))
            }
            Shortcut::Run(doing) => {
                let brings = self.brings();
                let (plugin, id) = doing.run.split_once(':').unwrap_or(("", &doing.run));
                let one = brings.get(plugin);
                let name = one.and_then(|one| one.actions.get(id).or(one.asleep.get(id)));
                let name = name.unwrap_or(&doing.run);
                let catalog = self.host.catalog();
                let on = doing.on.as_ref().map(|on| {
                    let item = catalog.get(&ItemId::new(on.as_str()));
                    item.map_or_else(|| on.clone(), |entry| entry.item.name.clone())
                });
                let on = on.map(|on| format!(": {on}")).unwrap_or_default();
                ("\u{f0e7}", format!("{name}{on}"))
            }
        }
    }

    /// Show all keys again.
    pub(super) fn forget_pressed(&mut self, cx: &mut Context<Self>) {
        self.pressed = None;
        self.refresh(cx);
        self.select(FIND, cx);
    }

    // ----------------------------------------------------------- recording

    /// The next key is for this and must not land in a text.
    pub(super) fn record(&mut self, recording: Recording, cx: &mut Context<Self>) {
        self.leave_editor(cx);
        self.problem = None;
        // The key of now would hide the panel in place of being recorded.
        if recording == Recording::Hotkey {
            let result = platform::set_hotkey("off");
            self.did(result, cx);
        }
        self.recording = Some(recording);
        cx.notify();
    }

    /// Record a key for an action in every app. There it has no selection, so the
    /// shortcut keeps its item: the selected one, or the only one that has it.
    fn everywhere(&mut self, name: &ActionName, plugin: Option<&str>, cx: &mut Context<Self>) {
        let has = |item: &Item| name.find(&self.host.actions(item)).is_some();
        let (config, catalog) = (self.host.config(), self.host.catalog());
        let mine = |item: &&Item| {
            let mut all = config.sources.iter().filter(|one| Some(&*one.plugin) == plugin);
            all.any(|source| item.sources.iter().any(|have| have == source.name()))
        };
        let on = self.item.as_deref().filter(|item| has(item)).cloned().or_else(|| {
            let all = catalog.entries.iter().map(|entry| &entry.item).filter(mine);
            let mut all = all.take(MOST_TRIED).filter(|item| has(item));
            all.next().filter(|_| all.next().is_none()).cloned()
        });
        if on.is_none() && name.find(&self.host.creators(None)).is_none() {
            let problem = Problem::new("In every app, this needs an item to work on");
            let why = "Select one in the list that has this action, and come back.";
            return self.fail(problem.because(why), cx);
        }
        let on = on.map(|item| item.id.to_string());
        let does = Shortcut::Run(Doing { run: name.to_string(), on });
        self.record(Recording::Shortcut(None, does), cx);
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
                let brings = self.brings();
                let name = name_of(&self.host, &brings, &wanted);
                match recorder::hear(&self.host, &brings, chords, &wanted, &name) {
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
            Some(Recording::Shortcut(was, does)) => {
                self.recording = None;
                match recorder::refused_everywhere(&self.host.config(), chord) {
                    Some(problem) => self.fail(problem, cx),
                    None => self.set_shortcut(was.as_ref(), &does, chord, cx),
                }
            }
            _ => {
                self.recording = None;
                let keymap = self.host.config().keymap().unwrap_or_default();
                // The app takes the first name that it knows too.
                let known = |chord: &&Chord| keymap.all().any(|(_, have, _)| have == *chord);
                self.pressed = chords.iter().find(known).or(chords.first()).cloned();
                self.refresh(cx);
                // The next key is most likely for what was found.
                let found = self.find(FIND).and_then(|at| self.next(at + 1, 1));
                self.at = found.unwrap_or(self.at);
                self.scroll.scroll_to_item(0);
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

    /// Give this key to a shortcut, in place of the one that it `was`.
    fn set_shortcut(
        &mut self,
        was: Option<&String>,
        does: &Shortcut,
        chord: &Chord,
        cx: &mut Context<Self>,
    ) {
        let what = format!("{} in every app", chord.signs());
        let result = self.host.adjust(&what, "shortcuts", |config| {
            let mut all = config.shortcuts.clone();
            let moved = was.is_none_or(|was| all.remove(was).as_ref() == Some(does));
            if !moved || all.contains_key(&chord.to_string()) {
                return Err(lost());
            }
            all.insert(chord.to_string(), does.clone());
            Ok(json!(all))
        });
        if self.did(result, cx).is_some() {
            self.select(&format!("shortcut:{chord}"), cx);
        }
    }

    fn fail(&mut self, problem: Problem, cx: &mut Context<Self>) {
        self.did(Err::<(), _>(problem), cx);
    }

    // ------------------------------------------------------------- changes

    /// `seen` is who had the key when the user said so.
    fn bind(&mut self, chord: &Chord, wanted: &Bound, seen: &[Owner], cx: &mut Context<Self>) {
        let brings = self.brings();
        let what = format!("{} for {}", chord.signs(), name_of(&self.host, &brings, wanted));
        let name = |bound: &Bound| name_of(&self.host, &brings, bound);
        let result = self.host.change(&what, |now| now.bind(chord, wanted, seen, name));
        self.did(result, cx);
    }

    fn unbind(&mut self, chord: &Chord, from: &Bound, cx: &mut Context<Self>) {
        let (key, name) = (chord.signs(), name_of(&self.host, &self.brings(), from));
        let result = self.host.change(&format!("No {key} for {name}"), |now| {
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
