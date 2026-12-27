//! Several items at once.

use crate::Ui;
use gpui::{point, px, Modifiers, MouseButton};
use navgator_core::plugin::Effect;

fn many(ui: &mut Ui) -> Vec<String> {
    ui.with(|shell, _, _| shell.many.iter().map(|item| item.name.clone()).collect())
}

fn press(ui: &mut Ui, row: usize, held: Modifiers) {
    let at = point(px(200.), px(36. + 4. + 24.5 * (row as f32 + 0.5)));
    ui.cx
        .simulate_mouse_move(ui.window, at, None, Modifiers::default());
    ui.cx.simulate_click(ui.window, at, held);
    ui.settle();
}

pub fn open_all(ui: &mut Ui) {
    ui.keys("down shift-down shift-down");
    assert_eq!(many(ui).len(), 3);
    ui.shot("many");
    ui.keys("shift-up");
    assert_eq!(many(ui).len(), 2, "back over the last one");
    ui.keys("shift-down down");
    assert!(many(ui).is_empty(), "a plain arrow selects one again");
    ui.keys("cmd-up shift-down escape");
    assert!(many(ui).is_empty() && ui.visible(), "Esc too");
    ui.keys("shift-down enter");
    let ran = std::mem::take(&mut *ui.plugin.ran.lock().unwrap());
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert!(ran.iter().all(|line| line.starts_with("code ")), "{ran:?}");
    assert!(!ui.visible(), "it is done");
}

pub fn clicks(ui: &mut Ui) {
    let rows = ui.rows();
    press(ui, 1, Modifiers::default());
    press(ui, 4, Modifiers::shift());
    assert_eq!(many(ui).len(), 4);
    press(ui, 2, Modifiers::command());
    assert_eq!(many(ui).len(), 3, "one less");
    press(ui, 6, Modifiers::command());
    assert_eq!(many(ui).len(), 4, "one more");
    ui.keys("cmd-shift-c");
    let copied = ui.effects();
    assert!(
        matches!(&copied[..], [Effect::Copy(text)] if text.lines().count() == 4),
        "{copied:?}"
    );
    press(ui, 3, Modifiers::default());
    assert!(many(ui).is_empty());
    assert_eq!(ui.selected(), rows[3]);
}

pub fn tags(ui: &mut Ui) {
    let host = std::sync::Arc::clone(&ui.host);
    let of = |name: &str| {
        let catalog = host.catalog();
        let mut entries = catalog.entries.iter();
        let entry = entries.find(|entry| entry.item.name == name && entry.item.kind != "worktree");
        entry.expect("it is there").item.clone()
    };
    let (first, second) = (of("tidepool"), of("Downloads"));
    ui.keys("cmd-up shift-down ctrl-t");
    ui.text("both");
    ui.keys("enter");
    for (name, before) in [("tidepool", &first), ("Downloads", &second)] {
        let mut wanted = before.tags.clone();
        wanted.push("both".to_string());
        assert_eq!(of(name).tags, wanted, "{name}");
    }
    // The common one goes, the others stay.
    ui.keys("ctrl-t backspace enter");
    assert_eq!(of("tidepool").tags, first.tags);
    assert_eq!(of("Downloads").tags, second.tags);
    for item in [&first, &second] {
        ui.host
            .mark(&item.id, |mark| mark.tags = None)
            .expect("it saves");
    }
}

pub fn asks(ui: &mut Ui) {
    ui.keys("cmd-shift-right down shift-down cmd-k");
    assert_eq!(many(ui).len(), 2);
    ui.text("remove the");
    ui.keys("enter");
    assert_eq!(ui.above(), "many");
    ui.shot("many-confirm");
    assert!(ui.plugin.ran.lock().unwrap().is_empty());
    ui.keys("escape");
    assert_eq!(ui.above(), "nothing");
    ui.keys("cmd-k");
    ui.text("remove the");
    ui.keys("enter enter");
    let ran = std::mem::take(&mut *ui.plugin.ran.lock().unwrap());
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert!(
        ran.iter().all(|line| line.starts_with("remove ")),
        "{ran:?}"
    );
}

pub fn fails(ui: &mut Ui) {
    ui.keys("shift-down cmd-k");
    ui.text("broken");
    ui.keys("enter");
    assert!(ui.toast().contains("failed for 2 of 2"), "{}", ui.toast());
    assert!(ui.visible());
}

pub fn drag_a_tab(ui: &mut Ui) {
    // The worktree has two previews: About and Log.
    ui.keys("cmd-shift-right down");
    let tabs = |ui: &mut Ui| {
        ui.with(|shell, _, cx| {
            let below = shell.below.read(cx).describe_tabs(cx);
            (shell.preview.read(cx).describe_tabs(cx), below)
        })
    };
    assert_eq!(tabs(ui), ("*About Log".to_string(), String::new()));
    let none = Modifiers::default();
    let window = ui.window;
    let log = ui
        .with(|shell, _, cx| shell.preview.read(cx).tab_place(1))
        .expect("it is drawn");
    ui.cx.simulate_mouse_move(window, log, None, none);
    ui.cx
        .simulate_mouse_down(window, log, MouseButton::Left, none);
    let mut to = log;
    for step in 1..=8 {
        to = point(px(860.), log.y + (px(700.) - log.y) * (step as f32 / 8.));
        ui.cx
            .simulate_mouse_move(window, to, MouseButton::Left, none);
        ui.cx.run_until_parked();
    }
    ui.shot("drag");
    ui.cx.simulate_mouse_up(window, to, MouseButton::Left, none);
    ui.settle();
    assert_eq!(tabs(ui), ("*About".to_string(), "*Log".to_string()));
    assert_eq!(ui.host.config().preview.bottom, ["hands/log"]);
    assert!(ui.toast().contains("moved for"), "{}", ui.toast());
    ui.host.write_config(crate::demo::CONFIG).expect("valid");
}
