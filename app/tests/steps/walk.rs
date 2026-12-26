use crate::Ui;
use gpui::{Modifiers, MouseButton};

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
    ui.keys("right");
    assert_eq!(ui.selected(), "tidepool", "unfolding stays on the repo");
    ui.keys("right");
    let child = ui.selected();
    assert!(child.starts_with("  "), "{child}");
    ui.keys("down right");
    assert!(ui.selected().starts_with("  "), "a leaf has nothing inside");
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
    ui.keys("right alt-down alt-down alt-down");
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
    assert_eq!(ui.above(), "actions");
    ui.keys("escape");
    ui.shot("hover");
}
