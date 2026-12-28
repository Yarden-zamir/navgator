use crate::Ui;
use gpui::{point, px, size, Modifiers, MouseButton, ScrollDelta, ScrollEvent};
use navgator_core::plugin::Effect;

/// Where the rows end in a window of 1280 points.
const EDGE: f32 = 478.;

pub fn first_look(ui: &mut Ui) {
    let rows = ui.rows();
    assert!(rows.iter().any(|row| row == "tidepool"), "{rows:?}");
    assert!(!rows.iter().any(|row| row.starts_with(' ')), "{rows:?}");
    assert!(!rows.iter().any(|row| row == "acorn"), "{rows:?}");
    assert_eq!(ui.selected(), "tidepool");
    ui.shot("start");
}

pub fn fold_and_go_on(ui: &mut Ui) {
    ui.text("t");
    let next = ui
        .rows()
        .into_iter()
        .filter(|row| !row.starts_with(' ') && !row.starts_with('+'));
    let repos = next.collect::<Vec<_>>();
    assert!(repos.len() > 2, "{repos:?}");
    assert_eq!(ui.selected(), repos[0]);
    let before = ui.rows().len();
    ui.shot("search");
    ui.keys("left");
    assert_eq!(ui.selected(), repos[0], "it stays on the repo");
    assert!(ui.rows().len() < before, "it folded");
    ui.keys("down");
    assert_eq!(ui.selected(), repos[1], "the next item of the same level");
    assert_eq!(ui.query(), "t", "the arrows did not touch the text");
}

pub fn tree(ui: &mut Ui) {
    ui.keys("right down");
    let child = ui.selected();
    assert!(child.starts_with("  "), "{child}");
    ui.keys("down");
    ui.shot("tree");
    ui.keys("left");
    assert_eq!(ui.selected(), "tidepool", "to the parent");
    ui.keys("left");
    assert!(!ui.rows().iter().any(|row| row.starts_with(' ')), "folded");
    ui.keys("left up up");
    assert_eq!(ui.selected(), "tidepool", "the list has an end");
}

pub fn siblings(ui: &mut Ui) {
    let second = ui.rows()[1].clone();
    ui.keys("right alt-down");
    assert_eq!(ui.selected(), second);
    ui.keys("alt-up");
    assert_eq!(ui.selected(), "tidepool");
    // From the last child, go on outside instead of getting stuck.
    ui.keys("down alt-down alt-down alt-down");
    assert_eq!(ui.selected(), second);
}

pub fn fold_all(ui: &mut Ui) {
    ui.keys("cmd-shift-right");
    assert!(ui.rows().iter().filter(|row| row.starts_with(' ')).count() > 4);
    ui.keys("down down");
    assert!(ui.selected().starts_with(' '));
    ui.keys("cmd-shift-left");
    assert_eq!(ui.selected(), "tidepool", "what holds the selected one");
    assert!(!ui.rows().iter().any(|row| row.starts_with(' ')));
}

pub fn groups(ui: &mut Ui) {
    ui.keys("cmd-g cmd-up");
    let rows = ui.rows();
    let at = rows
        .iter()
        .position(|row| row == "acorn")
        .expect("the owner");
    assert!(ui.host.config().list.group);
    ui.with(|shell, _, cx| shell.list.update(cx, |list, cx| list.select(at, cx)));
    ui.keys("enter");
    assert!(
        ui.rows().iter().any(|row| row == "  tidepool"),
        "enter unfolds a group"
    );
    assert!(ui.visible() && ui.plugin.ran.lock().unwrap().is_empty());
    ui.shot("groups");
    ui.keys("cmd-g");
    assert!(!ui.rows().iter().any(|row| row == "acorn"));
}

pub fn stands_for(ui: &mut Ui) {
    let target =
        |ui: &mut Ui| ui.with(|shell, _, _| shell.target.as_ref().map(|item| item.name.clone()));
    assert_eq!(
        target(ui).as_deref(),
        Some("moon-phase"),
        "what the row names"
    );
    ui.keys("right");
    assert_eq!(
        target(ui).as_deref(),
        Some("tidepool"),
        "unfolded, it is itself"
    );
    ui.fresh();
    ui.text("lantern");
    assert!(ui.rows().len() > 1, "the search unfolds it");
    assert_eq!(
        target(ui).as_deref(),
        Some("dark-paper"),
        "Enter opens the same"
    );
}

pub fn news(ui: &mut Ui) {
    ui.keys("down down");
    let before = ui.selected();
    ui.keys("cmd-r");
    assert_eq!(ui.selected(), before);
    // On the last row too, which is no item.
    ui.keys("cmd-down down cmd-r");
    assert_eq!(ui.selected(), "+ Add a source");
}

pub fn chips(ui: &mut Ui) {
    let chips =
        |ui: &mut Ui| ui.with(|shell, _, cx| shell.list.read(cx).search.read(cx).chips.clone());
    ui.text("#mac !is:remote kett");
    assert_eq!(chips(ui), ["#mac", "!is:remote"]);
    assert_eq!(ui.selected(), "kettle");
    ui.shot("chips");
    for _ in 0..4 {
        ui.keys("backspace");
    }
    assert_eq!(chips(ui).len(), 2, "the text goes first");
    ui.keys("backspace");
    assert_eq!(chips(ui), ["#mac"], "then a whole chip");
    ui.keys("cmd-backspace");
    assert_eq!(ui.query(), "");
}

pub fn completions(ui: &mut Ui) {
    ui.text("#m");
    assert!(
        ui.rows().len() > 5,
        "an unfinished filter does not empty the list"
    );
    ui.keys("backspace");
    let options = ui.with(|shell, _, cx| {
        let options = &shell.list.read(cx).search.read(cx).options;
        options
            .iter()
            .map(|one| one.text.clone())
            .collect::<Vec<_>>()
    });
    assert!(options.len() > 2, "{options:?}");
    let row = ui.selected();
    ui.keys("down");
    assert_eq!(ui.selected(), row, "the arrows belong to the options");
    ui.shot("completions");
    ui.keys("enter");
    assert_eq!(ui.query().trim(), options[1]);
    assert!(ui.visible() && ui.effects().is_empty(), "nothing opened");
    ui.fresh();
    ui.text("is:");
    ui.keys("escape");
    assert_eq!(ui.query(), "is:", "escape closes only the options");
    ui.keys("escape");
    assert_eq!(ui.query(), "");
}

pub fn nothing(ui: &mut Ui) {
    ui.text("#web zzqqxx");
    assert!(ui.rows().is_empty(), "{:?}", ui.rows());
    ui.shot("nothing");
    ui.keys("enter");
    assert!(ui.visible() && ui.effects().is_empty());
}

pub fn live_search(ui: &mut Ui) {
    ui.plugin.searches.lock().unwrap().clear();
    ui.text("whale");
    ui.wait(std::time::Duration::from_millis(400));
    ui.settle();
    assert_eq!(
        *ui.plugin.searches.lock().unwrap(),
        ["whale"],
        "once, at the end"
    );
    assert_eq!(ui.selected(), "whale-song");
    ui.keys("escape");
    ui.settle();
    assert!(!ui.rows().iter().any(|row| row == "whale-song"));
}

pub fn add_row(ui: &mut Ui) {
    ui.keys("cmd-down");
    assert_ne!(ui.selected(), "+ Add a source", "the last item comes first");
    ui.keys("down");
    assert_eq!(ui.selected(), "+ Add a source");
    ui.keys("enter");
    assert_eq!(ui.above(), "settings");
    ui.shot("add-source");
    ui.keys("escape");
    ui.text("tide");
    assert!(!ui.rows().iter().any(|row| row == "+ Add a source"));
}

/// Only the row under the pointer has buttons, whatever moves: the pointer,
/// the list or the selection.
pub fn hover_buttons(_: &mut Ui) {
    // So low that the list has to scroll.
    let ui = &mut Ui::open(crate::demo::CONFIG, size(px(1280.), px(420.)));
    let hovered = |ui: &mut Ui| ui.with(|shell, _, cx| shell.list.read(cx).hovered);
    let to = |ui: &mut Ui, x: f32, row: f32| {
        let at = point(px(x), px(36. + 4. + 24.5 * (row + 0.5)));
        ui.cx
            .simulate_mouse_move(ui.window, at, None, Modifiers::default());
        ui.settle();
    };
    // The end of a row, where the time or the buttons are.
    let ends = |ui: &mut Ui| {
        let image = ui.image();
        let scale = image.width() / 1280;
        let end = |row: u32| {
            let top = (40. + 24.5 * row as f32) as u32 + 4;
            let area = [EDGE as u32 - 48, top, 48, 16].map(|side| side * scale);
            let area = image::imageops::crop_imm(&image, area[0], area[1], area[2], area[3]);
            area.to_image().into_raw()
        };
        [end(2), end(3), end(4)]
    };
    ui.keys("cmd-shift-right");
    let rest = ends(ui);
    to(ui, 200., 3.);
    assert_eq!(hovered(ui), Some(3));
    let on = ends(ui);
    assert_eq!((&on[0], &on[2]), (&rest[0], &rest[2]));
    assert_ne!(on[1], rest[1], "the buttons show");
    to(ui, 200., 4.);
    assert_eq!(hovered(ui), Some(4));
    let next = ends(ui);
    assert_eq!((&next[0], &next[1]), (&rest[0], &rest[1]));
    assert_ne!(next[2], rest[2]);
    // The list moves below the pointer, there and back.
    let wheel = |ui: &mut Ui, by: f32| {
        let event = ScrollEvent {
            position: point(px(200.), px(40. + 24.5 * 4.5)),
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            ..ScrollEvent::default()
        };
        ui.cx.simulate_event(ui.window, event);
        ui.settle();
    };
    wheel(ui, -24.5 * 2.);
    assert_eq!(hovered(ui), Some(6));
    wheel(ui, 24.5 * 9.);
    assert_eq!(hovered(ui), Some(4));
    assert_eq!(ends(ui), next);
    // A key hides them, and the selection has none of its own.
    ui.keys("down down");
    assert_eq!(hovered(ui), None);
    assert_eq!(ends(ui)[2], rest[2]);
    // They work for their row, not for the selected one.
    to(ui, 200., 4.);
    let name = ui.rows()[4].clone();
    assert_ne!(ui.selected(), name);
    ui.click(EDGE - 14., 40. + 24.5 * 4.5);
    assert_eq!((ui.above(), ui.selected()), ("actions", name));
    ui.keys("escape");
    to(ui, 900., 4.);
    assert_eq!(hovered(ui), None);
}

pub fn clicks(ui: &mut Ui) {
    // The third row, below the header.
    let (x, y) = (200., 36. + 4. + 24.5 * 2.5);
    ui.click(x, y);
    let third = ui.rows()[2].clone();
    assert_eq!(ui.selected(), third);
    ui.text("x");
    assert_eq!(ui.query(), "x", "the keyboard stays in the search");
    ui.keys("backspace");
    let at = gpui::point(gpui::px(x), gpui::px(y));
    let window = ui.window;
    ui.cx
        .simulate_mouse_down(window, at, MouseButton::Right, Modifiers::default());
    ui.settle();
    assert_eq!(ui.above(), "menu");
    ui.keys("escape");
    ui.shot("hover");
}

/// Take the row at the pointer of a menu by its label.
fn choose(ui: &mut Ui, label: &str) {
    assert_eq!(ui.above(), "menu");
    ui.text(label);
    ui.keys("enter");
}

pub fn menus(ui: &mut Ui) {
    let press = |ui: &mut Ui, x: f32, y: f32| {
        let at = point(px(x), px(y));
        let window = ui.window;
        ui.cx
            .simulate_mouse_down(window, at, MouseButton::Right, Modifiers::default());
        ui.settle();
    };
    press(ui, 200., 36. + 4. + 24.5 * 1.5);
    let second = ui.rows()[1].clone();
    assert_eq!(ui.selected(), second, "the menu is for the row under it");
    ui.shot("context");
    ui.click(1000., 700.);
    assert_eq!(ui.above(), "nothing", "a click beside it closes it");
    ui.keys("shift-f10");
    choose(ui, "copy path");
    assert!(ui.toast().starts_with("Copied"), "{}", ui.toast());
    // A text field has the menu of the system, and never two.
    press(ui, 300., 18.);
    assert_eq!(ui.above(), "nothing");
    // Where no item is, it is about the list.
    press(ui, 200., 700.);
    choose(ui, "unfold everything");
    assert!(ui.rows().iter().any(|row| row.starts_with(' ')));
    ui.keys("cmd-shift-left");
    // A filter turns around and goes.
    ui.text("is:dirty ");
    let some = ui.rows();
    press(ui, 90., 18.);
    choose(ui, "leave out");
    assert_eq!(ui.query().trim(), "!is:dirty");
    assert_ne!(ui.rows(), some);
    press(ui, 90., 18.);
    choose(ui, "remove");
    assert_eq!(ui.query(), "");
}

/// The menu for the last rows of a low window has room for its last line.
pub fn low_menu(_: &mut Ui) {
    let low = size(px(480.), px(350.));
    let mut ui = Ui::open(crate::demo::CONFIG, low);
    for (x, y) in [(8., 300.), (463., 300.), (200., 54.)] {
        let window = ui.window;
        let at = point(px(x), px(y));
        ui.cx
            .simulate_mouse_down(window, at, MouseButton::Right, Modifiers::default());
        ui.settle();
        assert_eq!(ui.above(), "menu");
        // Up from the first one is the last one.
        ui.keys("up");
        ui.shot("context-low");
        let (list, last) = ui.with(|shell, _, _| {
            let scroll = &shell.overlay_scroll;
            let last = scroll.children_count() - 1;
            let last = scroll.bounds_for_item(last).expect("a row");
            (scroll.bounds(), last + scroll.offset())
        });
        assert!(list.bottom() <= low.height, "{list:?}");
        assert!(last.bottom() <= list.bottom(), "{last:?} in {list:?}");
        ui.keys("escape");
    }
}

pub fn from_the_preview(ui: &mut Ui) {
    use navgator_app::shell::PaneId;
    let pane = |ui: &mut Ui| ui.with(|shell, _, _| shell.pane);
    // Letters go on with the search.
    ui.text("kett");
    ui.keys("right");
    assert_eq!(pane(ui), PaneId::Preview);
    ui.text("l");
    assert_eq!((pane(ui), ui.query().as_str()), (PaneId::List, "kettl"));
    ui.text("e");
    assert_eq!(
        (ui.query().as_str(), ui.selected().as_str()),
        ("kettle", "kettle")
    );
    // Copy takes the path, unless some of the text is selected.
    let copied = |ui: &mut Ui| {
        ui.effects();
        ui.keys("cmd-c");
        ui.effects()
    };
    let path = [Effect::Copy("/code/acorn/kettle".to_string())];
    assert_eq!(copied(ui), path);
    ui.keys("cmd-a");
    assert!(copied(ui).is_empty(), "the text is for the clipboard");
    ui.keys("end right");
    assert_eq!(pane(ui), PaneId::Preview);
    assert_eq!(copied(ui), path);
    // Enter opens what the preview is about.
    ui.keys("enter");
    assert_eq!(*ui.plugin.ran.lock().unwrap(), ["code kettle"]);
    assert!(!ui.visible());
}

pub fn into_the_preview(ui: &mut Ui) {
    use navgator_app::shell::PaneId;
    let pane = |ui: &mut Ui| ui.with(|shell, _, _| shell.pane);
    let inside = |ui: &mut Ui| ui.rows().iter().filter(|row| row.starts_with(' ')).count();
    // What is folded opens first.
    ui.keys("right");
    assert_eq!(pane(ui), PaneId::List);
    assert_eq!(ui.selected(), "tidepool", "unfolding stays on the repo");
    let open = inside(ui);
    assert!(open > 0);
    ui.keys("right");
    assert_eq!(pane(ui), PaneId::Preview);
    ui.keys("left");
    assert_eq!(pane(ui), PaneId::List, "the first tab is beside the list");
    assert_eq!(inside(ui), open, "it folds nothing");
    // A worktree has nothing to unfold.
    ui.keys("down right");
    assert_eq!(pane(ui), PaneId::Preview);
    ui.keys("left left left");
    assert_eq!(inside(ui), 0);
    // The rows that are no items do what they say.
    ui.keys("cmd-down down right");
    assert_eq!(ui.above(), "settings", "it adds a source");
    ui.keys("escape");
    ui.text(">row comp");
    ui.keys("right");
    assert_eq!(pane(ui), PaneId::List, "a command has no preview");
}
