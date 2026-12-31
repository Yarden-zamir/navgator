//! What a mouse, a trackpad and the keys above the numbers can do, for any key
//! or gesture: the context menu, back and forward, Mission Control, the music.

// spec: docs/specs/other-apps.md

use crate::{
    access,
    strike::{self, Button, Media},
    tools::{item, list, plain, unknown, COMMAND, COMMAND_SIGN},
};
use navgator_core::{
    item::{Icon, Item, Tier},
    plugin::{Action, Batch, Effect, Info, Kind, Outcome, Plugin, Scan, Sink, Step, Values},
};

const ID: &str = "pointer";
const MISSION: &str = "/System/Applications/Mission Control.app/Contents/MacOS/Mission Control";

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    Click(Button),
    /// The entry of the app for it, or this button of a mouse.
    Go(&'static [&'static str], Button),
    Press(&'static str),
    Mission(&'static [&'static str]),
    Media(Media),
}

/// The id, the name, other words for it, its sign, and what it does.
type Command = (&'static str, &'static str, &'static str, &'static str, How);

const ALL: &[Command] = &[
    (
        "menu",
        "Context menu at the pointer",
        "right click secondary",
        "\u{f0c9}",
        How::Click(Button::Right),
    ),
    ("middle", "Middle click at the pointer", "new tab", "\u{f245}", How::Click(Button::Middle)),
    // A browser and an editor say "Back", and so does Finder.
    (
        "back",
        "Back in the app",
        "previous page history",
        "\u{f060}",
        How::Go(&["Back", "Go Back"], Button::Back),
    ),
    (
        "forward",
        "Forward in the app",
        "next page history",
        "\u{f061}",
        How::Go(&["Forward", "Go Forward"], Button::Forward),
    ),
    (
        "look-up",
        "Look up the word at the pointer",
        "dictionary define",
        "\u{f02d}",
        How::Press("ctrl+cmd+d"),
    ),
    ("mission", "Mission Control", "all windows spaces", "\u{f009}", How::Mission(&[])),
    ("app-windows", "All windows of the app", "expose", "\u{f2d2}", How::Mission(&["2"])),
    ("desktop", "Show the desktop", "hide windows", "\u{f108}", How::Mission(&["1"])),
    ("play", "Play or pause", "music media", "\u{f04b}", How::Media(Media::Play)),
    ("next", "Next track", "music media skip", "\u{f051}", How::Media(Media::Next)),
    ("previous", "Previous track", "music media", "\u{f048}", How::Media(Media::Previous)),
];

#[derive(Default)]
pub struct Pointer;

fn command_of(item: &Item) -> Option<&'static Command> {
    let id = item.id.as_str().strip_prefix("pointer:")?;
    ALL.iter().find(|command| command.0 == id)
}

impl Plugin for Pointer {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Pointer and system keys".to_string(),
            about:
                "Context menu, back and forward, Mission Control and music, for any key or gesture (CGEventPost; all but Mission Control needs Accessibility)"
                    .to_string(),
            icon: Icon::glyph("\u{f245}"),
            source: plain(),
            kinds: vec![Kind::new(COMMAND, "Command", COMMAND_SIGN)],
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let commands = ALL.iter().map(|(id, name, words, sign, _)| {
            let mut item = item(format!("pointer:{id}"), COMMAND, name, sign);
            item.tier = Tier::Mine;
            item.facts.insert("holds".to_string(), (*words).to_string());
            item
        });
        list(commands.collect(), &sink);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let action = |command: &Command| Action::new("run", command.1, command.3).rank(1000);
        command_of(item).map(action).into_iter().collect()
    }

    fn run(&self, item: Option<&Item>, _: &str, _: &Values, sink: Sink<Step>) {
        let work = || {
            let (.., how) = item.and_then(command_of).ok_or_else(unknown)?;
            if let How::Mission(args) = how {
                return Ok(Outcome::default().then(Effect::Launch {
                    program: MISSION.to_string(),
                    args: args.iter().map(|arg| (*arg).to_string()).collect(),
                    folder: None,
                }));
            }
            access::need()?;
            match how {
                How::Click(button) => strike::click(*button),
                How::Go(names, button) => {
                    let done = access::front().and_then(|(pid, _)| access::choose(pid, names));
                    if done.is_none() {
                        strike::click(*button);
                    }
                }
                How::Press(keys) => {
                    let chord = keys.parse().map_err(|_| unknown())?;
                    strike::press(&chord)?;
                }
                How::Media(key) => strike::media(*key),
                How::Mission(_) => {}
            }
            Ok(Outcome::default())
        };
        sink.finish(work());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_command_has_one_action_and_a_key_that_exists() {
        for (id, _, _, _, how) in ALL {
            let item = item(format!("pointer:{id}"), COMMAND, id, "");
            assert_eq!(Pointer.actions(&item).len(), 1, "{id}");
            if let How::Press(keys) = how {
                assert!(keys.parse::<navgator_core::command::Chord>().is_ok(), "{keys}");
            }
        }
        assert!(Pointer.actions(&item("system:lock".to_string(), COMMAND, "Lock", "")).is_empty());
    }
}
