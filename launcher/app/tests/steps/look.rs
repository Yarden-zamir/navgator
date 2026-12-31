use crate::Ui;
use gpui::{point, px, size, Modifiers, MouseButton};
use navgator_core::world::Place;
use navgator_panel::{components::Mood, shell::PaneId, ui::Ui as Look};
use std::time::Duration;

pub fn zoom(ui: &mut Ui) {
    for (keys, shot, zoom) in
        [("cmd-=", "zoom", 1.1), ("cmd-- cmd--", "zoom-out", 0.9), ("cmd-0", "zoom-back", 1.)]
    {
        ui.keys(keys);
        ui.shot(shot);
        assert_eq!(ui.with(|_, window, _| f32::from(window.rem_size())), 14. * zoom, "{keys}");
        let saved = ui.host.world().read(Place::User, "app.json").expect("readable");
        assert!(zoom != 1.1 || saved.is_some_and(|text| text.contains("1.1")));
    }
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
    // The dialog begins with the chosen one, however its id is written.
    ui.host
        .write_config(&format!("[look]\ntheme = \"Console\"\n{}", crate::demo::CONFIG))
        .expect("valid");
    ui.settle();
    let console = surface(ui);
    ui.keys("cmd-t");
    assert_eq!(surface(ui), console);
    assert_eq!(ui.above(), "themes");
    ui.keys("escape");
    ui.text(">theme console");
    let is_on = ui.with(|shell, _, cx| shell.list.read(cx).choice().map(|choice| choice.row.on));
    assert_eq!(is_on, Some(true));
    ui.keys("escape escape");
    // A theme that does not exist says so and still shows something.
    let text = format!("[look]\ntheme = \"nope\"\n{}", crate::demo::CONFIG);
    ui.host.write_config(&text).expect("valid");
    ui.settle();
    assert!(ui.toast().contains("nope"), "{}", ui.toast());
    ui.host.write_config(crate::demo::CONFIG).expect("valid");
    ui.settle();
}

pub fn drag(ui: &mut Ui) {
    let share = |ui: &mut Ui| ui.with(|shell, _, _| shell.saved.list);
    assert_eq!(share(ui), None);
    let edge = 1280. * 0.38;
    let window = ui.window;
    let at = |x: f32| point(px(x), px(400.));
    // The pointer can be anywhere by the end, such as over the footer.
    let end = point(px(640.), px(790.));
    let none = Modifiers::default();
    ui.cx.simulate_mouse_move(window, at(edge), None, none);
    ui.cx.simulate_mouse_down(window, at(edge), MouseButton::Left, none);
    for x in [edge + 20., 600., 640.] {
        ui.cx.simulate_mouse_move(window, at(x), MouseButton::Left, none);
    }
    ui.cx.simulate_mouse_move(window, end, MouseButton::Left, none);
    ui.cx.simulate_mouse_up(window, end, MouseButton::Left, none);
    ui.settle();
    let (kept, _) = navgator_panel::shell::Saved::load(&ui.host);
    assert_eq!(kept.list, share(ui), "it is saved");
    assert!(share(ui).is_some_and(|share| (share - 0.5).abs() < 0.01), "{:?}", share(ui));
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

/// Left alone they watch the selection. A click makes them follow the mouse.
pub fn eyes(ui: &mut Ui) {
    let look = |ui: &mut Ui| {
        ui.with(|shell, _, cx| {
            shell.list.read(cx).eyes.clone().update(cx, |eyes, cx| (eyes.mood(cx), eyes.pose()))
        })
    };
    let to = |ui: &mut Ui, x: f32, y: f32| {
        ui.panel.cx.simulate_mouse_move(
            ui.panel.window,
            point(px(x), px(y)),
            None,
            Modifiers::default(),
        );
        ui.settle();
    };
    to(ui, 900., 700.);
    let first = look(ui).1.pupils[0];
    ui.keys("down down down");
    let next = look(ui).1.pupils[0];
    assert!(next.1 > first.1 && next.0 == 0., "{first:?} then {next:?}");

    let place = ui.with(|shell, _, cx| shell.list.read(cx).eyes.read(cx).place());
    let (x, y) = (f32::from(place.center().x), f32::from(place.center().y));
    to(ui, x, y);
    let (mood, pose) = look(ui);
    assert_eq!(mood, Mood::Curious);
    assert!(pose.pupils[0].0 > 0. && pose.pupils[1].0 < 0., "they squint at it: {pose:?}");
    ui.shot("eyes-squint");
    let selected = ui.selected();
    ui.click(x, y);
    assert_eq!(ui.selected(), selected);
    to(ui, 900., 700.);
    let far = look(ui).1.pupils[0];
    assert!(far.0 > 0.5 && far.1 > 0.5, "{far:?}");
    ui.shot("eyes-follow");
    to(ui, x, 700.);
    assert!(look(ui).1.pupils[0].0.abs() < 0.1);
    ui.wait(Duration::from_secs(9));
    ui.settle();
    assert_eq!(look(ui).0, Mood::Calm);
    to(ui, 900., 100.);
    assert_eq!(look(ui).1.pupils[0], next, "back to the selection");

    for _ in 0..5 {
        let at = point(px(x), px(y));
        ui.panel.cx.simulate_click(ui.panel.window, at, Modifiers::default());
    }
    assert_eq!(look(ui).0, Mood::Dizzy);
    ui.wait(Duration::from_secs(12));
    ui.keys("tab");
    assert_eq!(look(ui).1.pupils[0], (1., 0.), "the preview has the keyboard");
    ui.keys("shift-tab");
    ui.text("zzzz");
    ui.settle();
    assert_eq!(look(ui).0, Mood::Lost);
    ui.shot("eyes-lost");
    ui.wait(Duration::from_secs(121));
    assert_eq!(look(ui).0, Mood::Asleep);
    ui.shot("eyes-asleep");
    ui.hide(true);
    ui.show();
    assert_eq!(look(ui).0, Mood::Calm);
}
