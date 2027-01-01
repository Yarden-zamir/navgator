//! Random keys, clicks and changes from outside. After each one, the rules
//! below hold, whatever came before.
//!
//! Some run with the other checks. `NAVGATOR_MONKEY=<seed>` runs that one alone,
//! with `NAVGATOR_STEPS=<count>` and `NAVGATOR_SEEDS=<count>`. The same seed does
//! the same.

use crate::{dice::Dice, world, Kind, Ui, PAGE};
use gpui::{point, px, Modifiers, MouseButton, Pixels, Point};
use navgator_core::{config::Config, world::Place};
use navgator_panel::shell::PaneId;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn place(dice: &mut Dice) -> Point<Pixels> {
    // Rows and tabs are more interesting than the empty middle.
    let y = match dice.roll(4) {
        0 => dice.roll(36),
        1 => 480 + dice.roll(320),
        _ => 40 + dice.roll(440),
    };
    point(px(dice.roll(1280) as f32), px(y as f32))
}

/// Some are here more than once, because people press them more often.
const KEYS: &str = "\
    up down down down left right right enter escape tab shift-tab shift-down shift-up shift-down \
    cmd-c alt-up alt-down alt-1 alt-2 alt-3 alt-9 backspace delete space home end pageup \
    pagedown cmd-up cmd-down cmd-1 cmd-2 cmd-a cmd-d cmd-f cmd-g cmd-j cmd-k cmd-n cmd-o \
    cmd-p cmd-r cmd-s cmd-t cmd-w cmd-z cmd-shift-z cmd-, cmd-/ cmd-= cmd-- cmd-0 \
    cmd-shift-] cmd-shift-[ cmd-shift-enter cmd-shift-c cmd-shift-n cmd-shift-p cmd-shift-r \
    cmd-shift-left cmd-shift-right ctrl-enter ctrl-n ctrl-o ctrl-t ctrl-tab f1 f2 shift-f10 \
    cmd-e cmd-backspace alt-right alt-right alt-left";
const TEXTS: &str = "t tide lantern zzz '#maps ' '!#maps ' 'is:dirty ' '@acorn ' > '>row' 'a b' \
    'kind:worktree ' \" : é漢🐊 'both ' 'kind:pull ' 'in:hands ' hide remove 1 /tmp/x \
    https://x.example/y";
const CONFIGS: &[&str] = &[
    "",
    "[preview]\nbottom = [\"hands/log\"]\n",
    "[preview]\noff = [\"demo/about\"]\n",
    "[preview]\noff = [\"demo/about\", \"hands/log\"]\n",
    "[[preview.layouts]]\nwhen = \"kind:worktree\"\nbottom = [\"demo/about\"]\n",
    "[list]\ngroup = true\nsort = \"name\"\n",
    "[look]\ntheme = \"console\"\ndensity = \"compact\"\n",
    "[[rules]]\nwhen = \"@acorn\"\nhide = true\n",
];

fn act(ui: &mut Ui, dice: &mut Dice) -> String {
    let window = ui.window;
    let what = match dice.roll(100) {
        0..=54 => dice.pick(&crate::words(KEYS)).to_string(),
        55..=67 => format!("'{}'", dice.pick(&crate::words(TEXTS)).trim_matches('\'')),
        68..=84 => {
            let (at, held) = (place(dice), dice.roll(6));
            let (button, held) = match (dice.roll(4), held) {
                (0, _) => (MouseButton::Right, Modifiers::default()),
                (_, 0) => (MouseButton::Left, Modifiers::shift()),
                (_, 1) => (MouseButton::Left, Modifiers::command()),
                _ => (MouseButton::Left, Modifiers::default()),
            };
            ui.mouse(at, Some(button), held);
            return format!("{button:?} {held:?} at {at:?}");
        }
        85..=88 => {
            let (from, to) = (place(dice), place(dice));
            ui.drag(&[from, to, to], |_| {});
            return format!("drag {from:?} {to:?}");
        }
        89..=91 => format!("config:'{}'", dice.pick(CONFIGS)),
        92..=93 => "renew:".to_string(),
        94..=95 => "finish:all".to_string(),
        96 => "hide:".to_string(),
        97 => dice.pick(&["hold:alt", "hold:cmd", "hold:"]).to_string(),
        _ => "wait:300".to_string(),
    };
    match what.contains([':', '\'']) {
        true => ui.keys(&what),
        // Most people do not wait between two keys.
        false => {
            ui.cx.simulate_keystrokes(window, &what);
            if dice.roll(3) == 0 {
                ui.settle();
            }
        }
    }
    what
}

/// What is wrong now, in words.
fn wrong(ui: &mut Ui) -> Option<String> {
    let text = ui.host.world().read(Place::Config, navgator_core::config::FILE).ok()??;
    if let Err(problem) = Config::parse(&text, &navgator_product::PRODUCT) {
        return Some(format!("the config is broken: {problem:?}"));
    }
    ui.with(|shell, window, cx| {
        let list = shell.list.read(cx);
        let (above, below) = (shell.preview.read(cx), shell.below.read(cx));
        let id = |item: &Option<std::sync::Arc<navgator_core::item::Item>>| {
            item.as_ref().map(|item| item.id.clone())
        };
        let (top, low, on) =
            (id(&above.item), id(&below.item), list.item().map(|one| one.id.clone()));
        // A search for commands keeps the item from before.
        let commands = list.search.read(cx).command().is_some();
        let follows = shell.visible && below.pinned().is_none();
        let rules = [
            (list.lines.is_empty() || list.at < list.lines.len(), "a row of the list is selected"),
            (shell.many.len() != 1, "several items are not one"),
            (
                shell.pane != PaneId::Below || below.has_tabs(),
                "the keyboard is in a row that is there",
            ),
            (!follows || top == low, "both rows of previews are about one item"),
            (!follows || commands || top == on, "the preview is of the selected item"),
            (!shell.visible || window.focused(cx).is_some(), "somebody has the keyboard"),
        ];
        let broken = rules.into_iter().find(|(holds, _)| !holds);
        broken.map(|(_, rule)| format!("not so: {rule}: {top:?} {low:?} {on:?}"))
    })
}

/// Esc leads out of everything. A panel that nobody sees looks for nothing, and
/// what it shows then starts no look at the sources.
fn leaves(ui: &mut Ui) -> Option<String> {
    ui.keys("show: hold:");
    let mut count = 0;
    while ui.tell("shown") == "yes" {
        count += 1;
        if count > 14 {
            return Some(format!("Esc does not lead out of {}", ui.tell("above")));
        }
        ui.keys("escape");
    }
    for word in ["searched", "viewed"] {
        ui.tell(word);
    }
    ui.keys("search:whal wait:1000");
    let scans = ui.tell("scans");
    let looked = ["searched", "viewed"].map(|word| ui.tell(word)).concat();
    ui.keys("show:");
    let quiet = looked.is_empty() && ui.tell("scans") == scans;
    ui.keys("search:");
    (!quiet).then(|| format!("it looked for {looked:?} while nobody did"))
}

/// What one of them leads to.
fn run(seed: u64, steps: usize) -> Result<(), String> {
    let mut dice = Dice::new(seed, 0);
    let mut ui = Ui::open(Kind::Demo, world::CONFIG, PAGE);
    let mut done = Vec::new();
    for step in 1..=steps {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let (asked, on) = (ui.tell("above"), ui.tell("on"));
            done.push(act(&mut ui, &mut dice));
            let removed = ui.tell("ran").split(", ").any(|ran| ran.starts_with("remove"));
            if removed && !matches!(&*asked, "confirm" | "many") {
                return Some("something was removed without a question".to_string());
            }
            if done.last().is_some_and(|what| what == "renew:") && ui.tell("on") != on {
                return Some(format!("news moved the selection away from {on}"));
            }
            let mut problem = wrong(&mut ui);
            if problem.is_some() {
                // News can be on their way.
                ui.settle();
                problem = wrong(&mut ui);
            }
            navgator_panel::platform::performed();
            problem.or_else(|| (step % 25 == 0).then(|| leaves(&mut ui)).flatten())
        }));
        if let Some(problem) = result.unwrap_or_else(|_| Some("it panics".to_string())) {
            let last = &done[done.len().saturating_sub(14)..];
            return Err(format!("SEED {seed} STEP {step}: {problem}\n    {}", last.join("\n    ")));
        }
    }
    // Closing it would take a second, and the process ends anyway.
    std::mem::forget(ui);
    Ok(())
}

pub fn check(_: &mut Ui) {
    let number = |name: &str, usual: u64| {
        let text = std::env::var(name).ok();
        text.and_then(|text| text.parse().ok()).unwrap_or(usual)
    };
    let first = number("NAVGATOR_MONKEY", 1);
    let steps = number("NAVGATOR_STEPS", 250) as usize;
    let seeds = first..first + number("NAVGATOR_SEEDS", 2);
    let failed = seeds.filter_map(|seed| run(seed, steps).err()).collect::<Vec<_>>();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
