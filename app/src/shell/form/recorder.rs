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
    host::Host,
    problem::Problem,
    rebind,
};

/// What had the key so far.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    pub chord: Chord,
    /// The name of what gets it.
    pub wanted: String,
    /// What it does now, and where.
    pub by: Vec<(String, &'static str)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Press,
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

/// The name of a command or an action, as the user knows it.
pub fn name_of(host: &Host, bound: &Bound) -> String {
    match bound {
        Bound::Command(command) => command.title().to_string(),
        Bound::Off => "Nothing".to_string(),
        Bound::Action(id) => {
            let config = host.config();
            let own = config.actions.iter().find(|action| action.id == *id);
            let own = own.map(|action| action.label.clone());
            own.or_else(|| {
                let mut all = host.brings().into_values();
                all.find_map(|mut brings| brings.actions.remove(id))
            })
            .unwrap_or_else(|| id.clone())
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

/// The user pressed this for `wanted`, whose name is `name`.
pub fn hear(host: &Host, chord: &Chord, wanted: &Bound, name: &str) -> Heard {
    if chord.key == "escape" && chord.mods == Mods::default() {
        return Heard::Stop;
    }
    if let Some(problem) = refused(chord) {
        return Heard::Refused(problem);
    }
    let keymap = host.config().keymap().unwrap_or_default();
    let by = rebind::taken(&keymap, chord, wanted);
    if by.is_empty() {
        return Heard::Free(chord.clone());
    }
    let by = by
        .iter()
        .map(|(at, bound)| (name_of(host, bound), place(*at)));
    Heard::Taken(Taken {
        chord: chord.clone(),
        wanted: name.to_string(),
        by: by.collect(),
    })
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
    let others = taken.by.iter().map(|(name, place)| {
        div()
            .flex()
            .items_center()
            .gap(rems(0.4))
            .child(keycap(&taken.chord, true, ui))
            .child(format!("does “{name}” now"))
            .child(
                div()
                    .text_color(palette.muted)
                    .text_size(rems(ui.size.small))
                    .child(place.to_lowercase()),
            )
    });
    div()
        .mt(rems(0.3))
        .mb(rems(0.3))
        .p(rems(0.6))
        .flex()
        .flex_col()
        .gap(rems(0.4))
        .bg(palette.surface)
        .outlined(&palette)
        .border_color(palette.accent)
        .children(others.collect::<Vec<_>>())
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(rems(0.4))
                .child(
                    Button::of(yes, Kind::Primary)
                        .icon(None)
                        .label(format!("Use it for “{}”", taken.wanted))
                        .on_click(take),
                )
                .child(
                    Button::of(Command::Back, Kind::Plain)
                        .icon(None)
                        .label("Leave it")
                        .on_click(leave),
                ),
        )
}

/// Stands where the key will be.
pub fn waiting(ui: &Ui) -> Div {
    let palette = ui.palette;
    div()
        .flex_none()
        .px(rems(0.5))
        .py(rems(0.1))
        .rounded(palette.corner())
        .bg(palette.accent)
        .text_color(palette.accent_ink)
        .text_size(rems(ui.size.small + 0.04))
        .child("Press the keys")
}

#[cfg(test)]
mod tests {
    use super::refused;

    #[test]
    fn keys_that_text_and_menus_need_stay_free() {
        for (key, bad) in [
            ("t", true),
            ("shift+t", true),
            ("space", true),
            ("enter", true),
            ("shift+tab", true),
            ("up", true),
            ("backspace", true),
            ("cmd+t", false),
            ("ctrl+enter", false),
            ("alt+up", false),
            ("f5", false),
            ("pageup", false),
        ] {
            let chord = key.parse().expect("a key");
            assert_eq!(refused(&chord).is_some(), bad, "{key}");
        }
    }
}
