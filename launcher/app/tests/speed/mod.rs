//! How long the user waits, with 5,000 items. Build it with `--release`.

use crate::{demo, Ui};
use gpui::{px, size};
use navgator_core::list::{Ask, View};
use navgator_panel::shell::Section;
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
    while loading() && start.elapsed().as_secs() < 40 {
        std::thread::sleep(Duration::from_millis(5));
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
    drop(ui);
    measure(host);
}

/// The first letters after the panel opens, as a person types them, while the
/// real sources look again. `NAVGATOR_HOME` has a copy of real lists.
pub fn wake() {
    let host = navgator_plugins::start(std::sync::Arc::new(navgator_plugins::mac()));
    let start = Instant::now();
    while host.catalog().sources.iter().any(|one| one.loading) && start.elapsed().as_secs() < 25 {
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("{} items", host.catalog().entries.len());
    let mut ui =
        Ui::on(std::sync::Arc::clone(&host), demo::Handle::default(), size(px(1728.), px(1080.)));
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
            ui.cx.simulate_keystrokes(ui.window, letter);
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
    let worst = |what: &str, all: &[Duration]| {
        println!(
            "{what}: worst {:.1} ms",
            all.iter().max().map_or(0., |one| one.as_secs_f32() * 1e3)
        );
    };
    worst("show", &shown);
    worst("letter", &letters);
    worst("between", &between);
    report("show the panel", shown);
    report("one of the first letters", letters);
    report("a turn between two letters", between);
}

/// What one letter is made of, each part alone.
fn parts(host: &std::sync::Arc<navgator_core::host::Host>) {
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

pub fn measure(host: std::sync::Arc<navgator_core::host::Host>) {
    let mut ui = Ui::on(host, demo::Handle::default(), size(px(1728.), px(1080.)));
    let frames = frames(&mut ui);
    let [mut typed, mut moved, mut shown, mut settings] = [const { Vec::new() }; 4];
    for section in Section::ALL.into_iter().cycle().take(45) {
        settings.push(until_drawn(&mut ui, |ui| open(ui, section)));
    }
    ui.keys("escape");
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
