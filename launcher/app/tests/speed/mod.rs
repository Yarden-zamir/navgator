//! How long the user waits, with 5,000 items. Build it with `--release`.

use crate::{
    walks,
    world::{self, Kind},
    Ui,
};
use gpui::{point, px, size, Context, ScrollDelta, ScrollEvent};
use navgator_core::{
    host::Host,
    list::{complete, starts, Ask, Row, View},
};
use navgator_panel::shell::{Page, Section};
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// The milliseconds that this share of them took at most.
fn within(times: &mut [Duration], share: f32) -> f32 {
    times.sort();
    times[((times.len() - 1) as f32 * share) as usize].as_secs_f32() * 1e3
}

pub fn report(what: &str, mut times: Vec<Duration>) {
    let [half, most] = [0.5, 0.95].map(|share| within(&mut times, share));
    println!("{what}: median {half:.2} ms, p95 {most:.2} ms");
}

pub fn run() {
    if std::env::var_os("NAVGATOR_REAL").is_some() {
        return wake();
    }
    if std::env::var_os("NAVGATOR_SPEED").is_some_and(|what| what == "picker") {
        return picker();
    }
    walks::speed();
    measure();
}

unsafe extern "C" {
    fn clock_gettime_nsec_np(clock: u32) -> u64;
}

/// The time that this thread worked. The wait for a busy Mac is not in it.
fn worked() -> Duration {
    const THREAD: u32 = 16;
    // SAFETY: it only reads a clock.
    Duration::from_nanos(unsafe { clock_gettime_nsec_np(THREAD) })
}

/// What the user waits, and what of it is work.
fn both(what: &str, count: usize, mut step: impl FnMut(usize)) {
    let times = (0..count).map(|at| {
        let (start, before) = (Instant::now(), worked());
        step(at);
        (worked().checked_sub(before).unwrap_or_default(), start.elapsed())
    });
    say(what, times.collect());
}

fn say(what: &str, times: Vec<(Duration, Duration)>) {
    let (mut work, mut wait): (Vec<_>, Vec<_>) = times.into_iter().unzip();
    let [half, most] = [0.5, 1.].map(|share| within(&mut work, share));
    let [usual, rare] = [0.5, 0.95].map(|share| within(&mut wait, share));
    println!("{what}: work {half:.2}, most {most:.2} | wait {usual:.2}, p95 {rare:.2} ms");
}

/// Every step in the settings: open, walk, scroll and search them.
fn settings(ui: &mut Ui) {
    let page = |ui: &mut Ui, work: fn(&mut Page, &mut Context<Page>)| {
        let page = ui.page().expect("the settings are open");
        ui.cx.update(|cx| page.update(cx, work));
    };
    let parts = |ui: &mut Ui| ui.settings(|page, _| page.parts.len());
    let press = |ui: &mut Ui, keys: &str| ui.panel.cx.simulate_keystrokes(ui.panel.window, keys);
    let open = |ui: &mut Ui, section: Section| {
        ui.with(|shell, window, cx| shell.open_settings(section, window, cx));
    };
    for section in Section::ALL {
        both(&format!("{}, for the first time", section.title()), 1, |_| open(ui, section));
    }
    // The plugins answer behind the page.
    std::thread::sleep(Duration::from_millis(1500));
    ui.settle();
    both("open and close the settings", 10, |_| press(ui, "escape cmd-,"));
    for section in Section::ALL {
        open(ui, section);
        ui.settle();
        let name = format!("{}, {} parts", section.title(), parts(ui));
        both(&format!("{name}, read"), 20, |_| page(ui, Page::refresh));
        both(&format!("{name}, news of a plugin"), 5, |_| {
            let page = ui.page().expect("the settings are open");
            ui.with(|_, window, cx| page.update(cx, |page, cx| page.news(true, window, cx)));
        });
        std::thread::sleep(Duration::from_millis(500));
        ui.settle();
        both(&format!("{name}, a step"), 40, |at| press(ui, if at < 30 { "down" } else { "up" }));
        both(&format!("{name}, scroll"), 40, |at| {
            let delta = ScrollDelta::Pixels(point(px(0.), px(if at < 25 { -60. } else { 60. })));
            let position = point(px(1300.), px(500.));
            let event = ScrollEvent { position, delta, ..Default::default() };
            ui.panel.cx.simulate_event(ui.panel.window, event);
        });
    }
    open(ui, Section::Keys);
    both("unfold and fold every key", 10, |at| {
        press(ui, if at % 2 == 0 { "cmd-shift-right" } else { "cmd-shift-left" });
    });
    press(ui, "cmd-shift-right");
    both("a step with every key in sight", 40, |_| press(ui, "down"));
    both("a page with every key in sight", 10, |_| press(ui, "pagedown"));
    press(ui, "cmd-shift-left");
    both("to the next section", 45, |_| press(ui, "ctrl-tab"));
    for letter in ["o", "p", "e", "n"] {
        both(&format!("the letter {letter}"), 1, |_| press(ui, letter));
        let found = parts(ui);
        both(&format!("{found} parts found, a step"), 10, |_| press(ui, "down"));
        both(&format!("{found} parts found, read"), 5, |_| page(ui, Page::refresh));
    }
    both("a letter less", 4, |_| press(ui, "backspace"));
    ui.keys("escape");
}

/// The panel comes, until its frame is ready for the GPU.
fn show(ui: &mut Ui) -> Duration {
    let start = Instant::now();
    ui.with(|shell, window, cx| {
        shell.show(window, cx);
        window.refresh();
    });
    start.elapsed()
}

/// The first letters after the panel opens, as a person types them, while the
/// real sources look again. `NAVGATOR_HOME` has a copy of real lists.
fn wake() {
    assert!(std::env::var_os("NAVGATOR_HOME").is_some(), "set NAVGATOR_HOME to a temp folder");
    let (start, host) =
        (Instant::now(), navgator_plugins::start(Arc::new(navgator_plugins::mac())));
    while host.catalog().sources.iter().any(|one| one.loading) && start.elapsed().as_secs() < 25 {
        std::thread::sleep(Duration::from_millis(5));
    }
    let page = size(px(1728.), px(1080.));
    let mut ui = Ui::on(host, world::Handle::default(), Kind::Demo, "", page);
    let word = ["n", "a", "v", "g", "a", "t"];
    let (mut shown, mut letters) = (Vec::new(), [const { Vec::new() }; 6]);
    let mut between = Vec::new();
    for _ in 0..12 {
        ui.keys("hide:reset");
        std::thread::sleep(Duration::from_millis(1_200));
        // What it still has to do then is in the time of the first letter.
        shown.push(show(&mut ui));
        for (letter, times) in word.iter().zip(&mut letters) {
            let begin = Instant::now();
            ui.panel.cx.simulate_keystrokes(ui.panel.window, letter);
            times.push(begin.elapsed());
            // What else the main thread does until the next letter: each turn of
            // it holds up a letter that comes meanwhile.
            let next = Instant::now() + Duration::from_millis(90);
            while Instant::now() < next {
                let begin = Instant::now();
                ui.cx.advance_clock(Duration::from_millis(5));
                ui.cx.run_until_parked();
                if begin.elapsed() > Duration::from_millis(1) {
                    between.push(begin.elapsed());
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
    parts(&ui.host);
    println!("{} other turns of the main thread over 1 ms", between.len());
    for (what, all) in [("show", &shown), ("letter", &letters.concat()), ("between", &between)] {
        let worst = all.iter().max().map_or(0., |one| one.as_secs_f32() * 1e3);
        println!("{what}: worst {worst:.1} ms");
    }
    report("show the panel", shown);
    report("one of the first letters", letters.concat());
    if !between.is_empty() {
        report("a turn between two letters", between);
    }
    for ((at, letter), times) in (1..).zip(word).zip(letters) {
        report(&format!("letter {at} ({letter})"), times);
    }
}

/// What one letter is made of, each part alone.
fn parts(host: &Arc<Host>) {
    let (catalog, now) = (host.catalog(), host.world().now());
    let time = |what: &str, work: &dyn Fn()| {
        let one = |_| {
            let start = Instant::now();
            work();
            start.elapsed()
        };
        report(&format!("  {what}"), (0..15).map(one).collect());
    };
    for text in ["", "n", "na", "nav", "navgat"] {
        let ask = Ask { text: text.to_string(), now, ..Ask::default() };
        time(&format!("rank {text:?}"), &|| drop(View::of(&catalog, &ask)));
        time(&format!("complete {text:?}"), &|| drop(complete(&catalog, text, text.len())));
        let view = View::of(&catalog, &ask);
        let first = view.rows.iter().find_map(|row| match row {
            Row::Item(row) => Some(&catalog.entries[row.entry].item),
            _ => None,
        });
        let Some(item) = first else { continue };
        time(&format!("actions of {}", item.kind), &|| drop(host.actions(item)));
        time("tabs", &|| drop(host.tabs(item)));
        time("learn", &|| host.learn(item));
    }
    time("a copy of the catalog", &|| drop(std::hint::black_box((*catalog).clone())));
}

fn measure() {
    let config = "[[sources]]\nplugin = \"many\"\n";
    let mut ui = Ui::open(Kind::Many(5_000), config, size(px(1728.), px(1080.)));
    let sections = Section::ALL.into_iter().cycle().take(45);
    let opened = sections.map(|section| {
        let start = Instant::now();
        ui.with(|shell, window, cx| shell.open_settings(section, window, cx));
        ui.cx.run_until_parked();
        start.elapsed()
    });
    let opened = opened.collect();
    ui.keys("escape");
    settings(&mut ui);
    // One key, until its frame is ready for the GPU. The key itself has to bring
    // that frame: a window that changed draws before the call returns.
    let (frames, list) = (Rc::new(Cell::new(0)), ui.with(|shell, _, _| shell.list.clone()));
    let count = Rc::clone(&frames);
    ui.cx.update(|cx| cx.observe(&list, move |_, _| count.set(count.get() + 1)).detach());
    let key = |ui: &mut Ui, key: &str| {
        let (before, start) = (frames.get(), Instant::now());
        ui.panel.cx.simulate_keystrokes(ui.panel.window, key);
        let took = start.elapsed();
        assert!(frames.get() > before, "{key} changed nothing on the screen");
        took
    };
    let (mut typed, mut moved, mut shown) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..20 {
        typed.extend(["t", "i", "d", "e", "space", "l", "a"].map(|letter| key(&mut ui, letter)));
        ui.keys("cmd-a backspace");
        moved.extend([(); 10].map(|()| key(&mut ui, "down")));
        ui.keys("hide:reset");
        let start = Instant::now();
        show(&mut ui);
        ui.cx.run_until_parked();
        shown.push(start.elapsed());
        ui.settle();
    }
    // What comes after the wait for a held modifier.
    let held = (0..80).map(|at| {
        let mods = navgator_core::command::Mods { cmd: true, ..Default::default() };
        let (held, start) = ((at % 2 == 0).then_some(mods), Instant::now());
        ui.with(|_, _, cx| navgator_panel::ui::Ui::change(cx, |ui| ui.held = held));
        ui.cx.run_until_parked();
        start.elapsed()
    });
    report("show or hide the keys", held.collect());
    // The same letters without the app: what the ranking takes of them.
    let (catalog, now) = (ui.host.catalog(), ui.host.world().now());
    let texts = ["t", "ti", "tid", "tide", "tide ", "tide l", "tide la"].into_iter().cycle();
    let ranked = texts.take(140).map(|text| {
        let ask = Ask { text: text.to_string(), now, ..Ask::default() };
        let start = Instant::now();
        std::hint::black_box(View::of(&catalog, &ask));
        start.elapsed()
    });
    report("ranking of a letter", ranked.collect());
    report("a letter in the search", typed);
    report("a step in the list", moved);
    report("show the panel", shown);
    report("a section of the settings", opened);
}

/// What the user does, one after the other, and the text that it leads to.
const PICKS: [(&str, &str, &str); 5] = [
    ("go to State", "down", ""),
    ("pick State", "enter", "is:"),
    ("a letter", "l", "is:l"),
    ("go to its value", "down", "is:l"),
    ("pick the value", "enter", "is:local "),
];

/// The search of a rule, picked word by word. `NAVGATOR_SPEED=picker` measures
/// only this.
fn picker() {
    for count in [5_000, 20_000] {
        let mut ui = Ui::open(Kind::Many(count), "", size(px(1728.), px(1080.)));
        let catalog = ui.host.catalog();
        let of = |what: &str| format!("{count} items, {what}");
        both(&of("what there is to pick"), 20, |_| drop(starts(&catalog)));
        for text in ["is:", "#", "lang:r", "changed:"] {
            both(&of(text), 20, |_| drop(complete(&catalog, text, text.len())));
        }
        let press =
            |ui: &mut Ui, keys: &str| ui.panel.cx.simulate_keystrokes(ui.panel.window, keys);
        ui.keys("section:rules go:add:rule");
        // The form stays as it is, so the next round begins like the first.
        both(&of("the first list"), 20, |at| {
            press(&mut ui, if at % 2 == 0 { "enter" } else { "cmd-alt-z escape" });
        });
        press(&mut ui, "enter");
        for (at, (what, keys, leads)) in PICKS.into_iter().enumerate() {
            let times = (0..15).map(|_| {
                // Another text first, so that the list begins anew.
                press(&mut ui, "x cmd-a backspace");
                PICKS[..at].iter().for_each(|(_, keys, _)| press(&mut ui, keys));
                ui.settle();
                let (start, before) = (Instant::now(), worked());
                press(&mut ui, keys);
                (worked().saturating_sub(before), start.elapsed())
            });
            say(&of(what), times.collect());
            assert!(ui.tell("typed").contains(&format!("{leads:?}")), "{what}");
        }
    }
}
