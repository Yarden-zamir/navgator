//! Records a key for a command or an action. A key that belongs to something
//! else moves only after the user saw both sides.

use crate::{
    components::{keycap, Button, Kind},
    theme::Shapes,
    ui::Ui,
};
use gpui::{div, prelude::*, rems, App, ClickEvent, Div, Window};
use navgator_core::{
    command::{Bound, Chord, Command, Mods, Where},
    config::Config,
    host::{Brings, Host},
    name::ActionName,
    problem::Problem,
    rebind::{self, Owner},
    user,
};
use std::collections::BTreeMap;

/// What had the key so far.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    pub chord: Chord,
    /// The name of what gets it.
    pub wanted: String,
    /// What it does now, and where.
    pub by: Vec<(String, String)>,
    pub owners: Vec<Owner>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Press,
    /// Esc gives up, unless it comes once more where it can be a key.
    Escape,
    Taken(Taken),
}

pub enum Heard {
    /// The user gave up.
    Stop,
    Refused(Problem),
    Free(Chord),
    Taken(Taken),
}

pub fn place(place: Where) -> &'static str {
    match place {
        Where::Always => "Everywhere",
        Where::List => "In the list",
        Where::Preview => "In the preview",
        Where::Menu => "In a menu",
        Where::Form => "In a form",
        Where::Settings => "In the settings",
    }
}

/// Where a key counts in a form and in the settings, the inner place first.
pub const IN_FORMS: &[Where] = &[Where::Form, Where::Always];
/// The command of a key. The first place that knows it wins.
pub fn command_at(places: &[Where], chords: &[Chord], cx: &App) -> Option<Command> {
    let keymap = &Ui::get(cx).keymap;
    places.iter().find_map(|place| {
        chords.iter().find_map(|chord| match keymap.find(*place, chord) {
            Some(Bound::Command(command)) if command.place() == *place => Some(*command),
            _ => None,
        })
    })
}

/// The same in a form, where some keys of the settings and the list work too.
pub fn command_in_form(chords: &[Chord], cx: &App) -> Option<Command> {
    command_at(IN_FORMS, chords, cx).or_else(|| {
        let more = command_at(&[Where::Settings, Where::Menu, Where::List], chords, cx)?;
        matches!(
            more,
            Command::Less
                | Command::More
                | Command::Press
                | Command::First
                | Command::Last
                | Command::PageUp
                | Command::PageDown
        )
        .then_some(more)
    })
}

pub const IN_SETTINGS: &[Where] = &[Where::Settings, Where::Menu, Where::Always];

/// Where the owner has the key, and what becomes of it when `mine` gets it.
fn becomes(owner: &Owner, mine: Where) -> String {
    let at = place(owner.at).to_lowercase();
    // The settings look at their own keys before those of a menu, and every
    // place looks at its own ones before those of everywhere.
    let wins = mine == Where::Always || (owner.at, mine) == (Where::Settings, Where::Menu);
    match (owner.stays, wins) {
        (false, _) => at,
        (true, true) => format!("{at}, and keeps it there"),
        (true, false) => format!("{at}, but no longer {}", place(mine).to_lowercase()),
    }
}

/// The plugin that has this action, also while it is off, and what it calls it.
pub fn brought<'a>(
    brings: &'a BTreeMap<String, Brings>,
    name: &ActionName,
) -> Option<(&'a String, &'a String)> {
    let all = brings.iter().flat_map(|(plugin, one)| {
        one.actions.iter().chain(&one.asleep).map(move |(id, label)| (plugin, id, label))
    });
    let mut all = all.filter(|(plugin, id, _)| name.fits(plugin, id));
    all.next().map(|(plugin, _, label)| (plugin, label))
}

/// The name of a command or an action, as the user knows it. `brings` is what
/// the plugins said last: to ask them again takes longer than a key press.
pub fn name_of(host: &Host, brings: &BTreeMap<String, Brings>, bound: &Bound) -> String {
    match bound {
        Bound::Command(command) => command.title().to_string(),
        Bound::Off => "Nothing".to_string(),
        Bound::Action(name) => {
            let config = host.config();
            let own = config.actions.iter().find(|action| name.fits(user::ID, &action.id));
            let label = own.map(|action| action.label.clone());
            let label = label.or_else(|| Some(brought(brings, name)?.1.clone()));
            label.unwrap_or_else(|| name.to_string())
        }
    }
}

/// Keys that every text and every menu needs. Nothing else may have them.
pub fn refused(chord: &Chord) -> Option<Problem> {
    let Mods { cmd, ctrl, alt, .. } = chord.mods;
    if cmd || ctrl || alt {
        return None;
    }
    let what = match chord.key.as_str() {
        "enter" => "chooses in every menu",
        "tab" => "goes to the next field",
        "up" | "down" | "left" | "right" => "moves the selection",
        "backspace" | "delete" => "deletes text",
        "space" => "types text",
        key if key.chars().count() == 1 => "types text",
        _ => return None,
    };
    let problem = Problem::new(format!("{} alone {what}", chord.signs()));
    Some(problem.because("Hold ⌘, ⌥ or ⌃ with it."))
}

/// Why a key cannot work in every app.
pub fn refused_everywhere(config: &Config, chord: &Chord) -> Option<Problem> {
    if let Some(why) = chord.deaf() {
        return Some(Problem::new("This key cannot work in every app").because(why));
    }
    // The config can write a key in several ways.
    let mut keys = config.shortcuts.keys().chain([&config.app.hotkey]);
    let taken = keys.any(|key| key.parse().as_ref() == Ok(chord));
    taken.then(|| Problem::new(format!("{} is taken already", chord.signs())))
}

/// The user pressed this for `wanted`, whose name is `name`. A keystroke has
/// several names, best first.
pub fn hear(
    host: &Host,
    brings: &BTreeMap<String, Brings>,
    chords: &[Chord],
    wanted: &Bound,
    name: &str,
) -> Heard {
    let first = &chords[0];
    if first.key == "escape" && first.mods == Mods::default() {
        return Heard::Stop;
    }
    if let Some(problem) = refused(first) {
        return Heard::Refused(problem);
    }
    let picked = rebind::pick(&host.config().keys, chords, wanted);
    let (chord, owners) = picked.unwrap_or_else(|| (first.clone(), Vec::new()));
    if owners.is_empty() {
        return Heard::Free(chord);
    }
    let mine = wanted.place();
    let by = owners.iter().map(|owner| (name_of(host, brings, &owner.bound), becomes(owner, mine)));
    Heard::Taken(Taken { by: by.collect(), chord, wanted: name.to_string(), owners })
}

/// What a command answers to the question. `None` when it is no answer.
pub fn answer(command: Option<Command>) -> Option<bool> {
    match command? {
        Command::MenuPick | Command::Confirm => Some(true),
        Command::Back => Some(false),
        _ => None,
    }
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Both sides of the conflict. `yes` is the command whose key says so here.
pub fn question(taken: &Taken, yes: Command, take: Click, leave: Click, ui: &Ui) -> Div {
    let palette = ui.palette;
    let places = match yes.place() {
        Where::Form => IN_FORMS,
        _ => IN_SETTINGS,
    };
    let others = taken.by.iter().map(|(name, place)| {
        div()
            .across(0.4)
            .child(keycap(&taken.chord, true, ui))
            .child(format!("does “{name}” now"))
            .child(div().quiet(ui).child(place.clone()))
    });
    let button = |command: Command, kind: Kind, label: String| {
        Button::of(command, kind).within(places).icon(None).label(label)
    };
    let take = button(yes, Kind::Primary, format!("Use it for “{}”", taken.wanted)).on_click(take);
    let leave = button(Command::Back, Kind::Plain, "Leave it".into()).on_click(leave);
    div()
        .my(rems(0.3))
        .p(rems(0.6))
        .down(0.4)
        .bg(palette.surface)
        .outlined(&palette)
        .border_color(palette.accent)
        .children(others)
        .child(div().wrap(0.4).child(take).child(leave))
}

/// Stands where the key will be, with the way out: the same for every recorder.
/// With `twice`, Esc can be the key itself, and after the first one `again` says
/// so.
pub fn waiting(
    twice: bool,
    again: bool,
    stop: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ui: &Ui,
) -> Div {
    let palette = ui.palette;
    let asks = div()
        .flex_none()
        .pad(0.5, 0.1)
        .rounded(palette.corner())
        .bg(palette.accent)
        .text_color(palette.accent_ink)
        .text_size(rems(ui.size.small + 0.04))
        .child(if again { "Once more to record it" } else { "Press the keys" });
    let label = match (twice, again) {
        (_, true) => "stops in a moment",
        (true, _) => "stops, twice records it",
        _ => "stops",
    };
    let stop = Button::of(Command::Back, Kind::Hint).within(IN_FORMS).label(label).on_click(stop);
    div().across(0.5).child(asks).child(stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/keys.md#8
    // spec: docs/specs/shortcuts.md#5
    #[test]
    fn a_key_that_something_needs_stays_free() {
        let text = "[app]\nhotkey = \"option+space\"\n[shortcuts]\n\"shift+cmd+k\" = \"reef\"\n";
        let config = Config::parse(text, &navgator_core::product::Product::BARE).expect("a config");
        let bad = |keys: &str, is_bad: &dyn Fn(&Chord) -> bool| {
            let bad = keys.split(' ').filter(|key| is_bad(&key.parse().expect("a key")));
            bad.collect::<Vec<_>>().join(" ")
        };
        let here = "t shift+t space enter shift+tab up backspace";
        let free = "cmd+t ctrl+enter alt+up f5 pageup";
        assert_eq!(bad(&format!("{here} {free}"), &|key| refused(key).is_some()), here);
        let here = "alt+space cmd+shift+k cmd+pageup cmd+home ctrl+backspace force";
        let all = format!("{here} cmd+k f5 mouse-4");
        assert_eq!(bad(&all, &|key| refused_everywhere(&config, key).is_some()), here);
    }
}
