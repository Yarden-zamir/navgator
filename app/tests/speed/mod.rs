//! How long the user waits, with 5,000 items. Build it with `--release`.

use crate::{demo, Ui};
use gpui::{px, size};
use navgator_app::shell::Section;
use navgator_core::list::{Ask, View};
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
        cx.observe(&list, move |_, _| count.set(count.get() + 1))
            .detach();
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

/// The same with the real host, once its lists are complete or 40 s went by.
pub fn real() {
    let start = Instant::now();
    let host = navgator_local::start();
    println!("start: {:.1} ms", start.elapsed().as_secs_f32() * 1e3);
    let loading = || host.catalog().sources.iter().any(|one| one.loading);
    while loading() && start.elapsed().as_secs() < 40 {
        std::thread::sleep(Duration::from_millis(5));
    }
    for one in &host.catalog().sources {
        println!(
            "{}: {} items, problem: {}",
            one.source,
            one.items,
            one.problem.is_some()
        );
    }
    println!("lists after {:.2} s", start.elapsed().as_secs_f32());
    let mut ui = Ui::on(
        std::sync::Arc::clone(&host),
        demo::Handle::default(),
        size(px(1728.), px(1080.)),
    );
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
        let start = Instant::now();
        ui.with(|shell, window, cx| shell.open_settings(section, window, cx));
        ui.cx.run_until_parked();
        opened.push(start.elapsed());
        // The plugins look around in the background.
        std::thread::sleep(Duration::from_millis(900));
        ui.settle();
        ui.picture(&format!("settings-{}", section.title().to_lowercase()));
    }
    report("a section of the settings", opened);
    drop(ui);
    measure(host);
}

pub fn measure(host: std::sync::Arc<navgator_core::host::Host>) {
    let mut ui = Ui::on(host, demo::Handle::default(), size(px(1728.), px(1080.)));
    let frames = frames(&mut ui);
    let mut typed = Vec::new();
    let mut moved = Vec::new();
    let mut shown = Vec::new();
    let mut settings = Vec::new();
    for section in Section::ALL.into_iter().cycle().take(45) {
        let start = Instant::now();
        ui.with(|shell, window, cx| shell.open_settings(section, window, cx));
        ui.cx.run_until_parked();
        settings.push(start.elapsed());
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
        let start = Instant::now();
        ui.with(|shell, window, cx| {
            shell.show(window, cx);
            window.refresh();
        });
        ui.cx.run_until_parked();
        shown.push(start.elapsed());
        ui.settle();
    }
    // What comes after the wait for a held modifier.
    let mut held = Vec::new();
    for _ in 0..40 {
        for mods in [
            Some(navgator_core::command::Mods {
                cmd: true,
                ..Default::default()
            }),
            None,
        ] {
            let start = Instant::now();
            ui.with(|_, _, cx| navgator_app::ui::Ui::change(cx, |ui| ui.held = mods));
            ui.cx.run_until_parked();
            held.push(start.elapsed());
        }
    }
    report("show or hide the keys", held);
    // The same letters without the app: what the ranking takes of them.
    let (catalog, now) = (ui.host.catalog(), ui.host.world().now());
    let mut ranked = Vec::new();
    for _ in 0..20 {
        for text in ["t", "ti", "tid", "tide", "tide ", "tide l", "tide la"] {
            let ask = Ask {
                text: text.to_string(),
                now,
                ..Ask::default()
            };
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
