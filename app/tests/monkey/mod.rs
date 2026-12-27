//! Thousands of random keys, clicks and changes from outside. After each one,
//! the app must be in a state that makes sense, and somebody who presses Esc
//! must get out of it.
//!
//! `NAVGATOR_MONKEY=<seed>` runs it, with `NAVGATOR_STEPS=<count>`. The same
//! seed does the same.

use crate::{demo, Ui};
use gpui::{point, px, size, Modifiers, MouseButton, Pixels, Point};
use navgator_app::shell::{Overlay, PaneId};
use navgator_core::plugin::{Outcome, Step};
use std::panic::{catch_unwind, AssertUnwindSafe};

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        // SplitMix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % sides as u64) as usize
    }

    fn pick<'a, T: ?Sized>(&mut self, all: &[&'a T]) -> &'a T {
        all[self.roll(all.len())]
    }
}

const KEYS: &[&str] = &[
    "up",
    "down",
    "down",
    "left",
    "right",
    "right",
    "enter",
    "escape",
    "tab",
    "shift-tab",
    "shift-down",
    "shift-up",
    "shift-down",
    "alt-right",
    "alt-left",
    "alt-up",
    "alt-down",
    "alt-1",
    "alt-2",
    "alt-3",
    "alt-9",
    "backspace",
    "delete",
    "space",
    "home",
    "end",
    "pageup",
    "pagedown",
    "cmd-up",
    "cmd-down",
    "cmd-1",
    "cmd-2",
    "cmd-a",
    "cmd-d",
    "cmd-f",
    "cmd-g",
    "cmd-j",
    "cmd-k",
    "cmd-n",
    "cmd-o",
    "cmd-p",
    "cmd-r",
    "cmd-s",
    "cmd-t",
    "cmd-w",
    "cmd-z",
    "cmd-shift-z",
    "cmd-,",
    "cmd-/",
    "cmd-=",
    "cmd--",
    "cmd-0",
    "cmd-shift-]",
    "cmd-shift-[",
    "cmd-shift-enter",
    "cmd-shift-c",
    "cmd-shift-n",
    "cmd-shift-p",
    "cmd-shift-r",
    "cmd-shift-left",
    "cmd-shift-right",
    "ctrl-enter",
    "ctrl-n",
    "ctrl-o",
    "ctrl-t",
    "ctrl-tab",
    "f1",
    "f2",
    "shift-f10",
    "cmd-e",
    "cmd-backspace",
];
const TEXTS: &[&str] = &[
    "t",
    "tide",
    "lantern",
    "zzz",
    "#maps ",
    "!#maps ",
    "is:dirty ",
    "@acorn ",
    ">",
    ">row",
    "a b",
    "kind:worktree ",
    "\"",
    ":",
    "é漢🐊",
    "both ",
    "hide",
    "remove",
    "1",
    "/tmp/x",
    "https://x.example/y",
];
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

fn place(dice: &mut Dice) -> Point<Pixels> {
    // Rows and tabs are more interesting than the empty middle.
    let y = match dice.roll(4) {
        0 => dice.roll(36),
        1 => 480 + dice.roll(320),
        _ => 40 + dice.roll(440),
    };
    point(px(dice.roll(1280) as f32), px(y as f32))
}

fn act(ui: &mut Ui, dice: &mut Dice) -> String {
    let none = Modifiers::default();
    let window = ui.window;
    let what = match dice.roll(100) {
        0..=54 => {
            let key = dice.pick(KEYS);
            ui.cx.simulate_keystrokes(window, key);
            format!("key {key}")
        }
        55..=67 => {
            let text = dice.pick(TEXTS);
            ui.cx.simulate_input(window, text);
            format!("text {text:?}")
        }
        68..=79 => {
            let (at, held) = (place(dice), dice.roll(6));
            let held = match held {
                0 => Modifiers::shift(),
                1 => Modifiers::command(),
                _ => none,
            };
            ui.cx.simulate_mouse_move(window, at, None, none);
            ui.cx.simulate_click(window, at, held);
            format!("click {at:?} {held:?}")
        }
        80..=84 => {
            let at = place(dice);
            ui.cx
                .simulate_mouse_down(window, at, MouseButton::Right, none);
            ui.cx
                .simulate_mouse_up(window, at, MouseButton::Right, none);
            format!("right click {at:?}")
        }
        85..=88 => {
            let (from, to) = (place(dice), place(dice));
            ui.cx.simulate_mouse_move(window, from, None, none);
            ui.cx
                .simulate_mouse_down(window, from, MouseButton::Left, none);
            ui.cx
                .simulate_mouse_move(window, to, MouseButton::Left, none);
            ui.cx.run_until_parked();
            ui.cx
                .simulate_mouse_move(window, to, MouseButton::Left, none);
            ui.cx.simulate_mouse_up(window, to, MouseButton::Left, none);
            format!("drag {from:?} {to:?}")
        }
        89..=91 => {
            let config = format!("{}{}", demo::CONFIG, dice.pick(CONFIGS));
            ui.host.write_config(&config).expect("valid");
            format!("config {config:?}")
        }
        92..=93 => {
            ui.host.renew();
            "look again".to_string()
        }
        94..=95 => {
            for sink in std::mem::take(&mut *ui.plugin.waiting.lock().unwrap()) {
                sink.put(Step::Finished(Outcome::default()));
                sink.done(Ok(()));
            }
            for sink in std::mem::take(&mut *ui.plugin.looking.lock().unwrap()) {
                sink.done(Ok(()));
            }
            "runs end".to_string()
        }
        96 => {
            ui.with(|shell, window, cx| shell.dismiss(false, window, cx));
            "hide".to_string()
        }
        97 => {
            let held = [Modifiers::alt(), Modifiers::command(), none][dice.roll(3)];
            ui.hold(held);
            format!("hold {held:?}")
        }
        _ => {
            ui.settle();
            "wait".to_string()
        }
    };
    ui.cx.run_until_parked();
    if dice.roll(3) == 0 {
        ui.settle();
    }
    what
}

/// What is wrong now, in words.
fn wrong(ui: &mut Ui) -> Option<String> {
    let parsed = navgator_core::config::Config::parse(
        &ui.host
            .world()
            .read(navgator_core::world::Place::Config, "config.toml")
            .ok()??,
    );
    if let Err(problem) = parsed {
        return Some(format!("the config is broken: {problem:?}"));
    }
    ui.with(|shell, window, cx| {
        let list = shell.list.read(cx);
        if !list.lines.is_empty() && list.at >= list.lines.len() {
            return Some(format!("row {} of {}", list.at, list.lines.len()));
        }
        if shell.many.len() == 1 {
            return Some("several items are one".to_string());
        }
        let below = shell.below.read(cx);
        if shell.pane == PaneId::Below && !below.has_tabs() {
            return Some("the keyboard is in a row that is gone".to_string());
        }
        if shell.visible && below.pinned().is_none() {
            let (top, low) = (shell.preview.read(cx).item.clone(), below.item.clone());
            if top.as_ref().map(|one| &one.id) != low.as_ref().map(|one| &one.id) {
                return Some(format!("two rows, two items: {top:?} {low:?}"));
            }
            let id = list.item().map(|item| item.id.clone());
            // A search for commands keeps the item from before.
            let commands = list.search.read(cx).command().is_some();
            if !commands && top.map(|one| one.id.clone()) != id {
                return Some(format!("the preview is not of the selected item {id:?}"));
            }
        }
        if shell.visible && window.focused(cx).is_none() {
            return Some("nobody has the keyboard".to_string());
        }
        None
    })
}

/// Esc leads out of everything.
fn stuck(ui: &mut Ui) -> Option<String> {
    ui.with(|shell, window, cx| shell.show(window, cx));
    ui.hold(Modifiers::default());
    for _ in 0..14 {
        ui.keys("escape");
        if !ui.visible() {
            ui.with(|shell, window, cx| shell.show(window, cx));
            ui.settle();
            return None;
        }
    }
    let above = ui.above();
    Some(ui.with(|shell, _, cx| {
        let run = matches!(shell.overlay, Some(Overlay::Progress(_)));
        let text = shell.list.read(cx).search.read(cx).text();
        format!(
            "Esc does not lead out: {above}, run {run}, {:?}, {text:?}",
            shell.pane
        )
    }))
}

pub fn run() {
    let number = |name: &str, usual: u64| {
        let text = std::env::var(name).ok();
        text.and_then(|text| text.parse().ok()).unwrap_or(usual)
    };
    let (first, steps) = (number("NAVGATOR_MONKEY", 1), number("NAVGATOR_STEPS", 400));
    let mut failed = 0;
    for seed in first..first + number("NAVGATOR_SEEDS", 1) {
        let mut dice = Dice(seed);
        let mut ui = Ui::open(demo::CONFIG, size(px(1280.), px(800.)));
        let mut done = Vec::new();
        for step in 0..steps {
            let result = catch_unwind(AssertUnwindSafe(|| {
                let what = act(&mut ui, &mut dice);
                let mut problem = wrong(&mut ui);
                if problem.is_some() {
                    // News can be on their way.
                    ui.settle();
                    problem = wrong(&mut ui);
                }
                if problem.is_none() && step % 25 == 24 {
                    problem = stuck(&mut ui);
                }
                navgator_app::platform::performed();
                (what, problem)
            }));
            let problem = match result {
                Ok((what, problem)) => {
                    done.push(what);
                    problem
                }
                Err(_) => Some("it panics".to_string()),
            };
            if let Some(problem) = problem {
                failed += 1;
                let last = done
                    .iter()
                    .rev()
                    .take(14)
                    .rev()
                    .cloned()
                    .collect::<Vec<_>>();
                println!(
                    "SEED {seed} STEP {step}: {problem}\n    {}",
                    last.join("\n    ")
                );
                break;
            }
        }
        // Closing it would take a second, and the process ends anyway.
        std::mem::forget(ui);
    }
    println!("{failed} seeds failed");
    std::process::exit(i32::from(failed > 0));
}
