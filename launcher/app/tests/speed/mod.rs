//! How long the user waits, with 5,000 items. Build it with `--release`.

use crate::{demo, Ui};
use gpui::{point, px, size, Context, ScrollDelta, ScrollEvent};
use navgator_core::list::{Ask, View};
use navgator_panel::shell::{Overlay, Page, Section};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |share: f32| times[((times.len() - 1) as f32 * share) as usize].as_secs_f32() * 1e3;
    println!("{what}: median {:.2} ms, p95 {:.2} ms", at(0.5), at(0.95));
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
    ui.cx.simulate_keystrokes(ui.window, key);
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
    let start = Instant::now();
    let host = navgator_plugins::start(std::sync::Arc::new(navgator_plugins::mac()));
    println!("start: {:.1} ms", start.elapsed().as_secs_f32() * 1e3);
    let loading = || host.catalog().sources.iter().any(|one| one.loading);
    // The settings are about what is there, which the cache brings.
    let most = if only_settings() { 10 } else { 40 };
    while loading() && start.elapsed().as_secs() < most {
        std::thread::sleep(Duration::from_millis(5));
    }
    if only_settings() {
        let page = size(px(1728.), px(1080.));
        return walk_settings(&mut Ui::on(host, demo::Handle::default(), page));
    }
    for one in &host.catalog().sources {
        println!("{}: {} items, problem: {}", one.source, one.items, one.problem.is_some());
    }
    println!("lists after {:.2} s", start.elapsed().as_secs_f32());
    let mut ui =
        Ui::on(std::sync::Arc::clone(&host), demo::Handle::default(), size(px(1728.), px(1080.)));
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
    work.sort();
    wait.sort();
    let ms = |all: &[Duration], share: f32| {
        all[((all.len() - 1) as f32 * share) as usize].as_secs_f32() * 1e3
    };
    println!(
        "{what}: work {:.2}, most {:.2} | wait {:.2}, p95 {:.2} ms",
        ms(&work, 0.5),
        ms(&work, 1.),
        ms(&wait, 0.5),
        ms(&wait, 0.95),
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
    let press = |ui: &mut Ui, keys: &str| ui.cx.simulate_keystrokes(ui.window, keys);
    ui.keys("escape");
    for section in Section::ALL {
        both(&format!("{}, for the first time", section.title()), 1, |_| open(ui, section));
    }
    ui.settle();
    both("open and close the settings", 10, |_| press(ui, "escape cmd-,"));
    for section in Section::ALL {
        open(ui, section);
        ui.settle();
        let rows = page(ui, |page, _| page.parts.len());
        let name = format!("{}, {rows} parts", section.title());
        both(&format!("{name}, read"), 20, |_| page(ui, Page::refresh));
        both(&format!("{name}, news of a plugin"), 5, |_| {
            page(ui, |page, cx| page.news(page.themes.clone(), true, cx));
        });
        both(&format!("{name}, a step"), 40, |at| press(ui, if at < 30 { "down" } else { "up" }));
        both(&format!("{name}, scroll"), 40, |at| {
            let by = if at < 25 { -60. } else { 60. };
            let event = ScrollEvent {
                position: point(px(1300.), px(500.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(by))),
                ..Default::default()
            };
            ui.cx.simulate_event(ui.window, event);
        });
    }
    both("to the next section", 45, |_| press(ui, "tab"));
    for letter in ["o", "p", "e", "n"] {
        both(&format!("the letter {letter}"), 1, |_| press(ui, letter));
        let rows = page(ui, |page, _| page.parts.len());
        both(&format!("{rows} parts found, a step"), 10, |_| press(ui, "down"));
        both(&format!("{rows} parts found, read"), 5, |_| page(ui, Page::refresh));
    }
    both("a letter less", 4, |_| press(ui, "backspace"));
    ui.keys("escape");
}

pub fn measure(host: std::sync::Arc<navgator_core::host::Host>) {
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
