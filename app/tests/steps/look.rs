use crate::Ui;
use gpui::{point, px, size, Modifiers, MouseButton};
use navgator_app::{shell::PaneId, ui::Ui as Look};
use navgator_core::{config::FILE, world::Place};

pub fn zoom(ui: &mut Ui) {
    let rem = |ui: &mut Ui| ui.with(|_, window, _| f32::from(window.rem_size()));
    ui.keys("cmd-=");
    ui.cx.run_until_parked();
    ui.shot("zoom");
    assert_eq!(rem(ui), 14. * 1.1);
    let saved = ui
        .host
        .world()
        .read(Place::User, "app.json")
        .expect("readable");
    assert!(saved.is_some_and(|text| text.contains("1.1")));
    ui.keys("cmd-- cmd--");
    ui.shot("zoom-out");
    assert_eq!(rem(ui), 14. * 0.9);
    ui.keys("cmd-0");
    ui.shot("zoom-back");
    assert_eq!(rem(ui), 14.);
}

pub fn themes(ui: &mut Ui) {
    let surface = |ui: &mut Ui| ui.with(|_, _, cx| Look::get(cx).palette.surface);
    let before = surface(ui);
    ui.keys("cmd-t right");
    assert_ne!(surface(ui), before, "the page shows it");
    ui.shot("themes");
    ui.keys("escape");
    assert_eq!(surface(ui), before, "and forgets it");
    ui.keys("cmd-t right enter");
    assert_eq!(ui.host.config().look.theme, "neo-brutalism");
    assert_ne!(surface(ui), before);
    // A theme that does not exist says so and still shows something.
    let text = format!("[look]\ntheme = \"nope\"\n{}", crate::demo::CONFIG);
    ui.host.write_config(&text).expect("valid");
    ui.settle();
    assert!(ui.toast().contains("nope"), "{}", ui.toast());
    ui.host.write_config(crate::demo::CONFIG).expect("valid");
    ui.settle();
}

pub fn settings(ui: &mut Ui) {
    ui.keys("cmd-,");
    assert_eq!(ui.above(), "settings");
    ui.shot("settings");
    ui.keys("escape");
    ui.text(">keyboard hide when");
    ui.keys("enter");
    assert!(!ui.host.config().app.hide_on_blur);
    let text = ui
        .host
        .world()
        .read(Place::Config, FILE)
        .expect("readable")
        .expect("a config");
    assert!(text.starts_with("# The config of the UI checks"), "{text}");
    ui.host.write_config(crate::demo::CONFIG).expect("valid");
    ui.settle();
}

pub fn drag(ui: &mut Ui) {
    let share = |ui: &mut Ui| ui.with(|shell, _, _| shell.saved.list);
    assert_eq!(share(ui), None);
    let edge = 1280. * 0.38;
    let window = ui.window;
    let at = |x: f32| point(px(x), px(400.));
    let none = Modifiers::default();
    ui.cx.simulate_mouse_move(window, at(edge), None, none);
    ui.cx
        .simulate_mouse_down(window, at(edge), MouseButton::Left, none);
    for x in [edge + 20., 600., 640.] {
        ui.cx
            .simulate_mouse_move(window, at(x), MouseButton::Left, none);
    }
    ui.cx
        .simulate_mouse_up(window, at(640.), MouseButton::Left, none);
    ui.settle();
    assert!(
        share(ui).is_some_and(|share| (share - 0.5).abs() < 0.01),
        "{:?}",
        share(ui)
    );
    ui.with(|shell, _, cx| {
        shell.saved.list = None;
        cx.notify();
    });
}

pub fn one_pane(ui: &mut Ui) {
    ui.keys("cmd-shift-enter");
    assert!(ui.with(|shell, _, _| shell.wide && shell.pane == PaneId::Preview));
    ui.shot("wide");
    ui.keys("escape");
    assert!(ui.with(|shell, _, _| !shell.wide && shell.pane == PaneId::List));

    let mut small = Ui::open(crate::demo::CONFIG, size(px(480.), px(700.)));
    small.shot("narrow");
    small.keys("tab");
    small.shot("narrow-preview");
    small.keys("escape");
    small.text("tide");
    assert_eq!(small.selected(), "tidepool");
}
