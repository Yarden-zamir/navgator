//! How long the user waits, with 5,000 items. Build it with `--release`.

use crate::{demo, Ui};
use gpui::{point, px, size, Context, ScrollDelta, ScrollEvent};
use navgator_core::{
    host::Host,
    list::{self, Ask, View},
};
use navgator_panel::shell::{Overlay, Page, Section};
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

/// The host with the real files, once its lists are complete or so many seconds
/// went by.
fn real_host(most: u64) -> Arc<Host> {
    let start = Instant::now();
    let host = navgator_plugins::start(Arc::new(navgator_plugins::mac()));
    println!("start: {:.1} ms", start.elapsed().as_secs_f32() * 1e3);
    let loading = || host.catalog().sources.iter().any(|one| one.loading);
    while loading() && start.elapsed().as_secs() < most {
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("lists after {:.2} s", start.elapsed().as_secs_f32());
    host
}

/// Counts how often the list asked for a frame.
fn frames(ui: &mut Ui) -> Rc<Cell<usize>> {
    let frames = Rc::new(Cell::new(0));
    let list = ui.with(|shell, _, _| shell.list.clone());
    let count = Rc::clone(&frames);
    ui.cx.update(|cx| {
        cx.observe(&list, move |_, _| count.set(count.get() + 1)).detach();
    });
    frames
}

/// One key, until its frame is ready for the GPU. The key itself has to bring
/// that frame: a window that changed draws before the call returns.
fn key(ui: &mut Ui, frames: &Cell<usize>, key: &str) -> Duration {
    let before = frames.get();
    let start = Instant::now();
    ui.panel.cx.simulate_keystrokes(ui.panel.window, key);
    let took = start.elapsed();
    assert!(frames.get() > before, "{key} changed nothing on the screen");
    took
}

fn until_drawn(ui: &mut Ui, work: impl FnOnce(&mut Ui)) -> Duration {
    let start = Instant::now();
    work(ui);
    ui.cx.run_until_parked();
    start.elapsed()
}

fn open(ui: &mut Ui, section: Section) {
    ui.with(|shell, window, cx| shell.open_settings(section, window, cx));
}

/// The same with the real host, once its lists are complete or 40 s went by.
pub fn real() {
    // The settings are about what is there, which the cache brings.
    let host = real_host(if only_settings() { 10 } else { 40 });
    if only_settings() {
        let page = size(px(1728.), px(1080.));
        return walk_settings(&mut Ui::on(host, demo::Handle::default(), page));
    }
    for one in &host.catalog().sources {
        println!("{}: {} items, problem: {}", one.source, one.items, one.problem.is_some());
    }
    let mut ui = Ui::on(Arc::clone(&host), demo::Handle::default(), size(px(1728.), px(1080.)));
    ui.picture("start");
    ui.text("nav");
    std::thread::sleep(Duration::from_millis(300));
    ui.settle();
    ui.picture("search");
    ui.keys("cmd-k");
    ui.picture("actions");
    ui.keys("escape");
    let mut opened = Vec::new();
    for section in Section::ALL {
        opened.push(until_drawn(&mut ui, |ui| open(ui, section)));
        // The plugins look around in the background.
        std::thread::sleep(Duration::from_millis(900));
        ui.settle();
        ui.picture(&format!("settings-{}", section.title().to_lowercase()));
    }
    report("a section of the settings", opened);
    walk_settings(&mut ui);
    drop(ui);
    measure(host);
}

/// `NAVGATOR_SPEED=settings` leaves out the list.
fn only_settings() -> bool {
    std::env::var("NAVGATOR_SPEED").is_ok_and(|what| what == "settings")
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
    let mut times = (0..count).map(|at| {
        let (start, before) = (Instant::now(), worked());
        step(at);
        (worked().checked_sub(before).unwrap_or_default(), start.elapsed())
    });
    let (mut work, mut wait): (Vec<_>, Vec<_>) = times.by_ref().unzip();
    println!(
        "{what}: work {:.2}, most {:.2} | wait {:.2}, p95 {:.2} ms",
        within(&mut work, 0.5),
        within(&mut work, 1.),
        within(&mut wait, 0.5),
        within(&mut wait, 0.95),
    );
}

/// Every step in the settings: open, walk, scroll and search them.
fn walk_settings(ui: &mut Ui) {
    fn page<R>(ui: &mut Ui, work: impl FnOnce(&mut Page, &mut Context<Page>) -> R) -> R {
        ui.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Settings(page)) => page.update(cx, work),
            _ => panic!("the settings are open"),
        })
    }
    let press = |ui: &mut Ui, keys: &str| ui.panel.cx.simulate_keystrokes(ui.panel.window, keys);
    ui.keys("escape");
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
        let rows = page(ui, |page, _| page.parts.len());
        let name = format!("{}, {rows} parts", section.title());
        both(&format!("{name}, read"), 20, |_| page(ui, Page::refresh));
        both(&format!("{name}, news of a plugin"), 5, |_| {
            ui.with(|shell, window, cx| match &shell.overlay {
                Some(Overlay::Settings(page)) => {
                    page.update(cx, |page, cx| page.news(true, window, cx));
                }
                _ => panic!("the settings are open"),
            });
        });
        std::thread::sleep(Duration::from_millis(500));
        ui.settle();
        both(&format!("{name}, a step"), 40, |at| press(ui, if at < 30 { "down" } else { "up" }));
        both(&format!("{name}, scroll"), 40, |at| {
            let by = if at < 25 { -60. } else { 60. };
            let event = ScrollEvent {
                position: point(px(1300.), px(500.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(by))),
                ..Default::default()
            };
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
        let rows = page(ui, |page, _| page.parts.len());
        both(&format!("{rows} parts found, a step"), 10, |_| press(ui, "down"));
        both(&format!("{rows} parts found, read"), 5, |_| page(ui, Page::refresh));
    }
    both("a letter less", 4, |_| press(ui, "backspace"));
    ui.keys("escape");
}

/// The first letters after the panel opens, as a person types them, while the
/// real sources look again. `NAVGATOR_HOME` has a copy of real lists.
pub fn wake() {
    let host = real_host(25);
    println!("{} items", host.catalog().entries.len());
    let mut ui = Ui::on(Arc::clone(&host), demo::Handle::default(), size(px(1728.), px(1080.)));
    let (mut shown, mut letters, mut between) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..12 {
        ui.with(|shell, window, cx| shell.dismiss(true, window, cx));
        ui.settle();
        std::thread::sleep(Duration::from_millis(1_200));
        let begin = Instant::now();
        ui.with(|shell, window, cx| {
            shell.show(window, cx);
            window.refresh();
        });
        shown.push(begin.elapsed());
        for letter in ["n", "a", "v", "g", "a", "t"] {
            let begin = Instant::now();
            ui.panel.cx.simulate_keystrokes(ui.panel.window, letter);
            letters.push(begin.elapsed());
            // What else the main thread does until the next letter: each turn of
            // it holds up a letter that comes meanwhile.
            let next = Instant::now() + Duration::from_millis(90);
            while Instant::now() < next {
                let begin = Instant::now();
                ui.cx.advance_clock(Duration::from_millis(5));
                ui.cx.run_until_parked();
                let took = begin.elapsed();
                if took > Duration::from_millis(1) {
                    between.push(took);
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
    for (at, letter) in ["n", "a", "v", "g", "a", "t"].iter().enumerate() {
        let one = letters.iter().skip(at).step_by(6).copied().collect();
        report(&format!("letter {} ({letter})", at + 1), one);
    }
    parts(&host);
    println!("{} other turns of the main thread over 1 ms", between.len());
    for (what, all) in [("show", &shown), ("letter", &letters), ("between", &between)] {
        let worst = all.iter().max().map_or(0., |one| one.as_secs_f32() * 1e3);
        println!("{what}: worst {worst:.1} ms");
    }
    report("show the panel", shown);
    report("one of the first letters", letters);
    report("a turn between two letters", between);
}

/// What one letter is made of, each part alone.
fn parts(host: &Arc<Host>) {
    let catalog = host.catalog();
    let now = host.world().now();
    let time = |work: &dyn Fn()| {
        let one = || {
            let start = Instant::now();
            work();
            start.elapsed()
        };
        (0..15).map(|_| one()).collect::<Vec<_>>()
    };
    for text in ["", "n", "na", "nav", "navgat"] {
        let ask = Ask { text: text.to_string(), now, ..Ask::default() };
        report(&format!("  rank {text:?}"), time(&|| drop(View::of(&catalog, &ask))));
        let complete = || drop(navgator_core::list::complete(&catalog, text, text.len()));
        report(&format!("  complete {text:?}"), time(&complete));
        let view = View::of(&catalog, &ask);
        let item = view.rows.iter().find_map(|row| match row {
            navgator_core::list::Row::Item(row) => Some(&catalog.entries[row.entry].item),
            _ => None,
        });
        if let Some(item) = item {
            report(&format!("  actions of {}", item.kind), time(&|| drop(host.actions(item))));
            report("  tabs", time(&|| drop(host.tabs(item))));
            report("  learn", time(&|| host.learn(item)));
        }
    }
    let copy = || drop(std::hint::black_box((*catalog).clone()));
    report("  a copy of the catalog", time(&copy));
}

pub fn measure(host: Arc<Host>) {
    let mut ui = Ui::on(host, demo::Handle::default(), size(px(1728.), px(1080.)));
    if only_settings() {
        return walk_settings(&mut ui);
    }
    let frames = frames(&mut ui);
    let [mut typed, mut moved, mut shown, mut settings] = [const { Vec::new() }; 4];
    for section in Section::ALL.into_iter().cycle().take(45) {
        settings.push(until_drawn(&mut ui, |ui| open(ui, section)));
    }
    walk_settings(&mut ui);
    for _ in 0..20 {
        for letter in ["t", "i", "d", "e", "space", "l", "a"] {
            typed.push(key(&mut ui, &frames, letter));
        }
        ui.keys("cmd-a backspace");
        for _ in 0..10 {
            moved.push(key(&mut ui, &frames, "down"));
        }
        ui.with(|shell, window, cx| shell.dismiss(true, window, cx));
        ui.settle();
        shown.push(until_drawn(&mut ui, |ui| {
            ui.with(|shell, window, cx| {
                shell.show(window, cx);
                window.refresh();
            });
        }));
        ui.settle();
    }
    // What comes after the wait for a held modifier.
    let mut held = Vec::new();
    for _ in 0..40 {
        for mods in [Some(navgator_core::command::Mods { cmd: true, ..Default::default() }), None] {
            held.push(until_drawn(&mut ui, |ui| {
                ui.with(|_, _, cx| navgator_panel::ui::Ui::change(cx, |ui| ui.held = mods));
            }));
        }
    }
    report("show or hide the keys", held);
    // The same letters without the app: what the ranking takes of them.
    let (catalog, now) = (ui.host.catalog(), ui.host.world().now());
    let mut ranked = Vec::new();
    for _ in 0..20 {
        for text in ["t", "ti", "tid", "tide", "tide ", "tide l", "tide la"] {
            let ask = Ask { text: text.to_string(), now, ..Ask::default() };
            let start = Instant::now();
            std::hint::black_box(View::of(&catalog, &ask));
            ranked.push(start.elapsed());
        }
    }
    report("ranking of a letter", ranked);
    report("a letter in the search", typed);
    report("a step in the list", moved);
    report("show the panel", shown);
    report("a section of the settings", settings);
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
pub fn picker() {
    for count in [5_000, 20_000] {
        let host = demo::many(count);
        let catalog = host.catalog();
        let of = |what: &str| format!("{count} items, {what}");
        both(&of("what there is to pick"), 20, |_| drop(list::starts(&catalog)));
        for text in ["is:", "#", "lang:r", "changed:"] {
            both(&of(text), 20, |_| drop(list::complete(&catalog, text, text.len())));
        }
        let page = size(px(1728.), px(1080.));
        let mut ui = Ui::on(host, demo::Handle::default(), page);
        let press = |ui: &mut Ui, keys: &str| {
            ui.panel.cx.simulate_keystrokes(ui.panel.window, keys);
        };
        open(&mut ui, Section::Rules);
        ui.settle();
        ui.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Settings(page)) => page.update(cx, |page, _| {
                let is = |key: &str| key == "add:rule";
                let rows = page.parts.iter();
                page.at = rows
                    .clone()
                    .position(|part| part.row().is_some_and(|row| is(&row.key)))
                    .expect("a rule can be added");
            }),
            _ => panic!("the settings are open"),
        });
        // The form stays as it is, so the next round begins like the first.
        both(&of("the first list"), 20, |at| {
            press(&mut ui, if at % 2 == 0 { "enter" } else { "cmd-alt-z escape" });
        });
        press(&mut ui, "enter");
        for (what, keys, leads) in PICKS {
            let mut times = Vec::new();
            for _ in 0..15 {
                // Another text first, so that the list begins anew.
                press(&mut ui, "x cmd-a backspace");
                for (before, keys, _) in PICKS {
                    if before == what {
                        break;
                    }
                    press(&mut ui, keys);
                }
                ui.settle();
                let (start, before) = (Instant::now(), worked());
                press(&mut ui, keys);
                times.push((worked().saturating_sub(before), start.elapsed()));
            }
            let text = ui.with(|shell, _, cx| match &shell.overlay {
                Some(Overlay::Settings(page)) => {
                    let editor = page.read(cx).editor.clone().expect("the form is open");
                    editor.read(cx).fields.all[0].text(cx)
                }
                _ => panic!("the settings are open"),
            });
            assert_eq!(text, leads, "{what}");
            let mut times = times.into_iter();
            let (mut work, mut wait): (Vec<_>, Vec<_>) = times.by_ref().unzip();
            println!(
                "{}: work {:.2}, most {:.2} | wait {:.2} ms",
                of(what),
                within(&mut work, 0.5),
                within(&mut work, 1.),
                within(&mut wait, 0.5),
            );
        }
    }
}
