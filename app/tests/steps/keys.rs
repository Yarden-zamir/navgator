use crate::Ui;
use gpui::Modifiers;
use navgator_app::{shell::PaneId, ui::Ui as Look};
use navgator_core::command::{Command, Mods};
use std::time::Duration;

pub fn panes(ui: &mut Ui) {
    let pane = |ui: &mut Ui| ui.with(|shell, _, _| shell.pane);
    ui.keys("tab");
    assert_eq!(pane(ui), PaneId::Preview);
    ui.shot("preview-focus");
    ui.keys("shift-tab");
    assert_eq!(pane(ui), PaneId::List);
    ui.keys("cmd-2");
    assert_eq!(pane(ui), PaneId::Preview);
    ui.keys("cmd-f");
    ui.text("tide");
    assert_eq!(ui.query(), "tide");
}

pub fn escape(ui: &mut Ui) {
    ui.text("tide");
    ui.keys("tab cmd-k escape");
    assert_eq!(ui.above(), "nothing");
    ui.keys("escape");
    assert_eq!(ui.with(|shell, _, _| shell.pane), PaneId::List);
    assert_eq!(ui.query(), "tide");
    ui.keys("escape");
    assert_eq!(ui.query(), "");
    assert!(ui.visible());
    ui.keys("escape");
    assert!(!ui.visible());
}

pub fn held(ui: &mut Ui) {
    ui.hold(Modifiers::command());
    ui.wait(Duration::from_millis(200));
    assert_eq!(held_now(ui), None, "a quick key flashes nothing");
    ui.wait(Duration::from_millis(60));
    assert!(held_now(ui).is_some_and(|mods| mods.cmd));
    ui.shot("held");
    ui.hold(Modifiers::default());
    assert_eq!(held_now(ui), None, "gone at once");
    ui.hold(Modifiers::command());
    ui.wait(Duration::from_millis(100));
    ui.keys("cmd-2");
    ui.wait(Duration::from_millis(400));
    assert_eq!(held_now(ui), None, "a key that was pressed needs no hint");
    ui.hold(Modifiers::default());
    ui.hold(Modifiers::shift());
    ui.wait(Duration::from_millis(400));
    assert_eq!(held_now(ui), None, "shift types");
    ui.hold(Modifiers::default());
}

fn held_now(ui: &mut Ui) -> Option<Mods> {
    ui.with(|_, _, cx| Look::get(cx).held)
}

pub fn held_at_show(ui: &mut Ui) {
    ui.hold(Modifiers::alt());
    ui.with(|shell, window, cx| shell.show(window, cx));
    ui.wait(Duration::from_millis(400));
    ui.hold(Modifiers::alt());
    ui.wait(Duration::from_millis(400));
    assert_eq!(held_now(ui), None);
    ui.hold(Modifiers::default());
    ui.hold(Modifiers::alt());
    ui.wait(Duration::from_millis(400));
    assert!(
        held_now(ui).is_some_and(|mods| mods.alt),
        "after its release it counts"
    );
    ui.hold(Modifiers::default());
}

pub fn from_config(ui: &mut Ui) {
    let sign = |ui: &mut Ui| {
        ui.with(|_, _, cx| {
            let key = Look::get(cx).key(&Command::Themes.into());
            key.map(|key| key.signs())
        })
    };
    assert_eq!(sign(ui).as_deref(), Some("⌘T"));
    let old = crate::demo::CONFIG;
    let new = format!("{old}\"cmd+t\" = \"off\"\n\"cmd+shift+y\" = \"themes\"\n");
    ui.host.write_config(&new).expect("valid");
    ui.settle();
    assert_eq!(sign(ui).as_deref(), Some("⇧⌘Y"));
    ui.keys("cmd-t");
    assert_eq!(ui.above(), "nothing");
    ui.keys("cmd-shift-y");
    assert_eq!(ui.above(), "themes");
    ui.host.write_config(old).expect("valid");
}

pub fn commands(ui: &mut Ui) {
    ui.text(">dens comp");
    assert!(ui.rows().is_empty(), "the menu says row height");
    ui.keys("escape");
    ui.text(">row comp");
    assert_eq!(ui.selected(), "Compact");
    ui.shot("commands");
    ui.keys("enter");
    assert_eq!(
        ui.host.config().look.density,
        navgator_core::config::Density::Compact
    );
    assert_eq!(ui.query(), "", "it is done");
    ui.text(">keys");
    ui.keys("enter");
    assert_eq!(ui.above(), "keys");
    ui.shot("keys");
    ui.keys("escape");
    // Commands are about the item that was selected before.
    ui.text(">run tests");
    ui.keys("enter");
    let ran = ui.plugin.ran.lock().unwrap().pop();
    assert_eq!(ran.as_deref(), Some("test moon-phase"));
    ui.host.write_config(crate::demo::CONFIG).expect("valid");
}
