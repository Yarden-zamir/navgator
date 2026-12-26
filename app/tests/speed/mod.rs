//! How long the user waits, with 5,000 items. Build it with `--release`.

use crate::{demo, Ui};
use gpui::{px, size};
use std::time::{Duration, Instant};

fn report(what: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |share: f32| times[((times.len() - 1) as f32 * share) as usize].as_secs_f32() * 1e3;
    println!("{what}: median {:.2} ms, p95 {:.2} ms", at(0.5), at(0.95));
}

/// One key, until its frame is ready for the GPU.
fn key(ui: &mut Ui, key: &str) -> Duration {
    let start = Instant::now();
    ui.cx.simulate_keystrokes(ui.window, key);
    ui.with(|_, window, _| window.refresh());
    ui.cx.run_until_parked();
    start.elapsed()
}

pub fn measure() {
    let host = demo::many(5_000);
    let mut ui = Ui::on(host, demo::Handle::default(), size(px(1728.), px(1080.)));
    let mut typed = Vec::new();
    let mut moved = Vec::new();
    let mut shown = Vec::new();
    for _ in 0..20 {
        for letter in ["t", "i", "d", "e", "space", "l", "a"] {
            typed.push(key(&mut ui, letter));
        }
        ui.keys("cmd-a backspace");
        for _ in 0..10 {
            moved.push(key(&mut ui, "down"));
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
    report("a letter in the search", typed);
    report("a step in the list", moved);
    report("show the panel", shown);
}
