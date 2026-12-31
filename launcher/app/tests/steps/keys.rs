use crate::Ui;
use gpui::Modifiers;
use navgator_core::{command::Command, config::Density};
use navgator_panel::{shell::PaneId, ui::Ui as Look};
use std::time::Duration;

pub fn panes(ui: &mut Ui) {
    for (key, pane) in [
        ("tab", PaneId::Preview),
        ("shift-tab", PaneId::List),
        ("cmd-2", PaneId::Preview),
        ("cmd-f", PaneId::List),
    ] {
        ui.keys(key);
        assert_eq!(ui.pane(), pane, "{key}");
        if key == "tab" {
            ui.shot("preview-focus");
        }
    }
    ui.text("tide");
    assert_eq!(ui.query(), "tide");
}

pub fn escape(ui: &mut Ui) {
    ui.text("tide");
    ui.keys("tab cmd-k escape");
    assert_eq!((ui.above(), ui.pane()), ("nothing", PaneId::Preview));
    ui.keys("escape");
    assert_eq!((ui.pane(), ui.query().as_str()), (PaneId::List, "tide"));
    ui.keys("escape");
    assert!(ui.query().is_empty() && ui.visible());
    ui.keys("escape");
    assert!(!ui.visible());
}

fn held(ui: &mut Ui) -> bool {
    ui.with(|_, _, cx| Look::get(cx).held.is_some())
}

pub fn hold(ui: &mut Ui) {
    let rest = Modifiers::default();
    ui.hold(Modifiers::command());
    assert!(held(ui), "at once");
    ui.shot("held");
    ui.hold(rest);
    assert!(!held(ui), "gone at once");
    ui.hold(Modifiers::command());
    ui.keys("cmd-2");
    ui.wait(Duration::from_millis(400));
    assert!(!held(ui), "a key that was pressed needs no hint");
    ui.hold(rest);
    ui.hold(Modifiers::shift());
    assert!(!held(ui), "shift types");
    // The hotkey itself holds a modifier when the panel comes.
    ui.hold(Modifiers::alt());
    ui.show();
    ui.hold(Modifiers::alt());
    assert!(!held(ui));
    ui.hold(rest);
    ui.hold(Modifiers::alt());
    assert!(held(ui), "after its release it counts");
}

/// Another window takes the keyboard. Work stays in sight.
pub fn blur(ui: &mut Ui) {
    let stays = |ui: &mut Ui| {
        ui.with(|shell, window, cx| shell.blurred(window, cx));
        ui.settle();
        ui.visible()
    };
    for (keys, wanted) in [
        ("cmd-n", true),
        ("ctrl-t", true),
        ("cmd-,", true),
        ("cmd-k up enter", true),
        ("cmd-k", false),
        ("down", false),
    ] {
        ui.fresh();
        ui.keys(keys);
        assert_eq!(stays(ui), wanted, "{keys}");
    }
    ui.fresh();
    ui.start("slow");
    assert!(stays(ui), "a run");
    ui.fresh();
    ui.host.set_config("app.hide_on_blur", &false.into()).expect("valid");
    ui.settle();
    assert!(stays(ui));
}

pub fn from_config(ui: &mut Ui) {
    let sign = |ui: &mut Ui| {
        let key = ui.with(|_, _, cx| Look::get(cx).key(&Command::Themes.into()));
        key.expect("it has one").signs()
    };
    assert_eq!(sign(ui), "⌘T");
    ui.config("\"cmd+t\" = \"off\"\n\"cmd+shift+y\" = \"themes\"\n");
    assert_eq!(sign(ui), "⇧⌘Y");
    ui.keys("cmd-t");
    assert_eq!(ui.above(), "nothing");
    ui.keys("cmd-shift-y");
    assert_eq!(ui.above(), "themes");
}

pub fn commands(ui: &mut Ui) {
    ui.text(">nothing like it");
    ui.keys("enter");
    assert!(ui.ran().is_empty() && ui.visible(), "nothing opens");
    ui.keys("escape");
    ui.text(">row comp");
    assert_eq!(ui.selected(), "Compact");
    ui.shot("commands");
    ui.keys("enter");
    assert_eq!(ui.host.config().look.density, Density::Compact);
    assert_eq!(ui.query(), "", "it is done");
    ui.text(">keys");
    ui.keys("enter");
    ui.shot("keys");
    ui.keys("escape");
    // Commands are about the item that was selected before.
    ui.text(">run tests");
    ui.keys("enter");
    assert_eq!(ui.ran(), ["test moon-phase"]);
}
