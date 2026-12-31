//! Several items at once.

use crate::{end, take, Ui};
use gpui::{point, px, Modifiers, MouseButton};
use navgator_core::{
    plugin::{Effect, Outcome, Sink, Step},
    problem::Problem,
};
use navgator_demo::id;

/// Let every action that waits come to its end.
fn end_all(ui: &mut Ui) {
    loop {
        let waiting = take(&ui.plugin.waiting);
        if waiting.is_empty() {
            return;
        }
        waiting.into_iter().for_each(|sink| end(sink, Outcome::default()));
        ui.settle();
    }
}

pub fn open_all(ui: &mut Ui) {
    ui.keys("down shift-down shift-down");
    assert_eq!(ui.many().len(), 3);
    ui.shot("many");
    ui.keys("shift-up");
    assert_eq!(ui.many().len(), 2, "back over the last one");
    for one in ["down", "shift-down escape"] {
        ui.keys(one);
        assert!(ui.many().is_empty() && ui.visible(), "{one} selects one again");
    }
    ui.keys("cmd-up shift-down enter");
    let ran = ui.ran();
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert!(ran.iter().all(|line| line.starts_with("code ")), "{ran:?}");
    assert!(!ui.visible(), "it is done");
}

pub fn clicks(ui: &mut Ui) {
    let rows = ui.rows();
    ui.press(&rows[1], Modifiers::default());
    for (row, held, count) in
        [(4, Modifiers::shift(), 4), (2, Modifiers::command(), 3), (6, Modifiers::command(), 4)]
    {
        ui.press(&rows[row], held);
        assert_eq!(ui.many().len(), count, "row {row}");
    }
    ui.keys("cmd-shift-c");
    let copied = ui.effects();
    assert!(matches!(&copied[..], [Effect::Copy(text)] if text.lines().count() == 4), "{copied:?}");
    // The one that is left is the selected one.
    ui.press("Downloads", Modifiers::default());
    ui.press("lantern", Modifiers::command());
    assert_eq!(ui.many().len(), 2);
    ui.press("lantern", Modifiers::command());
    assert!(ui.many().is_empty());
    assert_eq!(ui.selected(), "Downloads");
    ui.keys("enter");
    assert_eq!(ui.ran(), ["code Downloads"]);
}

pub fn no_groups(ui: &mut Ui) {
    ui.keys("cmd-g");
    ui.keys("cmd-up right down right cmd-up");
    ui.keys(&["shift-down"; 7].join(" "));
    let groups = ui.with(|shell, _, _| {
        assert!(shell.many.len() > 1);
        shell.many.iter().filter(|item| item.kind == "group").count()
    });
    assert_eq!(groups, 0);
}

pub fn past_the_end(ui: &mut Ui) {
    ui.keys("cmd-down up shift-up");
    assert_eq!(ui.many().len(), 2);
    ui.keys("shift-down shift-down shift-down shift-down");
    assert_ne!(ui.selected(), "+ Add a source");
    ui.keys("enter");
    assert_ne!(ui.above(), "settings");
}

pub fn tags(ui: &mut Ui) {
    let both = [
        id("acorn/tidepool"),
        ui.host
            .catalog()
            .entries
            .iter()
            .find(|entry| entry.item.name == "Downloads")
            .expect("it is there")
            .item
            .id
            .clone(),
    ];
    let before = both.each_ref().map(|id| ui.tags(id));
    ui.keys("cmd-up shift-down ctrl-t");
    ui.text("both");
    ui.keys("enter");
    for (id, before) in both.iter().zip(&before) {
        assert_eq!(ui.tags(id), [&before[..], &["both".to_string()]].concat());
    }
    // The common one goes, the others stay.
    ui.keys("ctrl-t backspace enter");
    assert_eq!(both.each_ref().map(|id| ui.tags(id)), before);
}

pub fn asks(ui: &mut Ui) {
    ui.keys("cmd-shift-right down shift-down");
    let remove = |ui: &mut Ui| {
        ui.keys("cmd-k");
        ui.text("remove the");
        ui.keys("enter");
        assert_eq!(ui.above(), "many");
    };
    remove(ui);
    ui.shot("many-confirm");
    ui.keys("escape");
    assert!(ui.above() == "nothing" && ui.ran().is_empty());
    remove(ui);
    ui.keys("enter");
    let ran = ui.ran();
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert!(ran.iter().all(|line| line.starts_with("remove ")), "{ran:?}");
}

pub fn fails(ui: &mut Ui) {
    ui.keys("shift-down cmd-k");
    ui.text("broken");
    ui.keys("enter");
    assert!(ui.toast().contains("failed for 2 of 2"), "{}", ui.toast());
    assert!(ui.visible());
    ui.ran();
    ui.read_toast();
    ui.keys("enter");
    assert_eq!(ui.ran().len(), 2, "both once more");
}

/// What failed before the user stopped the rest stays a failure, and a second
/// try for the one that is left is still one for a batch.
pub fn fails_in_part(ui: &mut Ui) {
    let start = |ui: &mut Ui| {
        ui.fresh();
        ui.keys("down shift-down");
        ui.start("slow");
        let runs = take(&ui.plugin.waiting);
        <[_; 2]>::try_from(runs).ok().expect("two run")
    };
    let fail = |sink: Sink<Step>| sink.done(Err(Problem::new("No network")));
    let [first, second] = start(ui);
    fail(first);
    ui.settle();
    ui.with(|shell, window, cx| shell.stop_shown(window, cx));
    end(second, Outcome::default());
    ui.settle();
    assert_eq!(ui.toast(), "Fetch failed for 1 of 2");

    let [first, second] = start(ui);
    fail(first);
    end(second, Outcome::default());
    ui.settle();
    ui.read_toast();
    ui.keys("enter");
    let mut again = take(&ui.plugin.waiting);
    assert_eq!(again.len(), 1);
    fail(again.remove(0));
    ui.settle();
    assert_eq!(ui.toast(), "Fetch failed for 1 of 1");
}

pub fn stop(ui: &mut Ui) {
    ui.keys("down");
    ui.keys(&["shift-down"; 7].join(" "));
    assert_eq!(ui.many().len(), 8);
    ui.start("slow");
    assert_eq!(ui.above(), "many", "so many need a yes");
    ui.keys("enter");
    assert_eq!(ui.above(), "progress");
    ui.shot("batch");
    assert_eq!(ui.ran().len(), 4, "some wait for their turn");
    ui.with(|shell, window, cx| shell.stop_shown(window, cx));
    end_all(ui);
    assert!(ui.ran().is_empty(), "nothing more begins");
    assert!(ui.toast().contains("then stopped"), "{}", ui.toast());
    assert!(ui.visible());
}

pub fn leaves_work_alone(ui: &mut Ui) {
    ui.keys("down shift-down");
    ui.start("slow");
    ui.keys("escape ctrl-t");
    ui.text("half");
    end_all(ui);
    assert!(ui.visible() && ui.editing(), "the user types");
    // Without anything else going on, it ends as one action does.
    ui.fresh();
    ui.keys("down shift-down");
    ui.start("slow");
    end_all(ui);
    assert!(!ui.visible());
}

pub fn drag_a_tab(ui: &mut Ui) {
    // The worktree has two previews: About and Log.
    ui.keys("cmd-shift-right down");
    let tabs = |ui: &mut Ui| {
        ui.with(|shell, _, cx| {
            [&shell.preview, &shell.below].map(|pane| pane.read(cx).describe_tabs(cx))
        })
    };
    assert_eq!(tabs(ui), ["*About Log", ""]);
    let none = Modifiers::default();
    let window = ui.window;
    let log = ui.with(|shell, _, cx| shell.preview.read(cx).tab_place(1)).expect("it is drawn");
    ui.cx.simulate_mouse_move(window, log, None, none);
    ui.cx.simulate_mouse_down(window, log, MouseButton::Left, none);
    let to = point(px(860.), px(700.));
    for step in 1..=8 {
        let at = point(to.x, log.y + (to.y - log.y) * (step as f32 / 8.));
        ui.cx.simulate_mouse_move(window, at, MouseButton::Left, none);
        ui.cx.run_until_parked();
    }
    ui.shot("drag");
    ui.cx.simulate_mouse_up(window, to, MouseButton::Left, none);
    ui.settle();
    assert_eq!(tabs(ui), ["*About", "*Log"]);
    assert_eq!(ui.host.config().preview.bottom, ["hands/log"]);
    assert!(ui.toast().contains("moved for"), "{}", ui.toast());
}
