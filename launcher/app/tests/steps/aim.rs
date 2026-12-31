//! A command is for what the user meant, whatever the list does meanwhile.

use crate::Ui;
use gpui::Modifiers;
use navgator_core::{
    plugin::{Effect, Outcome},
    remote::Reply,
};
use navgator_demo::id;
use navgator_panel::shell::Request;

pub fn no_row(ui: &mut Ui) {
    let gravel = id("acorn/gravel");
    ui.host.mark(&gravel, |mark| mark.hidden = Some(true)).expect("it saves");
    ui.settle();
    ui.request(Request::Actions(Some("/code/acorn/gravel".to_string())));
    let about = ui.menu(|menu, _| menu.acting.as_ref().expect("actions").item.name.clone());
    assert_eq!(about, "gravel", "and not the first row");
    // It stays the selected one, also for a command of the search.
    ui.keys("escape cmd-shift-p");
    ui.text("copy path");
    ui.keys("enter");
    assert_eq!(ui.effects(), [Effect::Copy("/code/acorn/gravel".to_string())]);
    // It has no row, so a selection begins with the row that was clicked.
    ui.with(|shell, _, cx| shell.list.update(cx, |list, cx| list.want(gravel, cx)));
    ui.settle();
    ui.press("Downloads", Modifiers::command());
    ui.keys("enter");
    assert_eq!(ui.ran(), ["code Downloads"]);
}

pub fn found_command(ui: &mut Ui) {
    ui.text("dark-paper");
    ui.keys("down cmd-shift-p");
    ui.text("hide from");
    ui.keys("enter");
    let hidden = |name| ui.host.marked(&id(name)).hidden;
    assert_eq!(hidden("acorn/lantern/dark-paper"), Some(true));
    assert_eq!(hidden("acorn/tidepool"), None);
}

/// News moves the selection below an open menu.
pub fn menu_keeps_its_item(ui: &mut Ui) {
    let go = |ui: &mut Ui, name: &str| {
        let id = id(name);
        ui.with(|shell, _, cx| shell.list.update(cx, |list, cx| list.want(id, cx)));
        ui.settle();
    };
    let hide = |ui: &mut Ui| {
        ui.text("hide");
        ui.keys("enter");
        ["acorn/kettle", "acorn/lantern"].map(|name| ui.host.marked(&id(name)).hidden)
    };
    go(ui, "acorn/kettle");
    ui.keys("shift-f10");
    go(ui, "acorn/lantern");
    assert_eq!(hide(ui), [Some(true), None], "it is for the one that it names");
    // Of several, nobody knows any more which ones were meant.
    ui.fresh();
    ui.keys("shift-down shift-f10");
    go(ui, "acorn/lantern");
    ui.with(|shell, _, cx| shell.list.update(cx, |list, cx| list.choose_one(cx)));
    ui.settle();
    assert_eq!(hide(ui), [None, None]);
    assert!(ui.toast().contains("nothing was done"), "{}", ui.toast());
}

pub fn edit_ends(ui: &mut Ui) {
    let before = ui.tags(&id("acorn/tidepool"));
    ui.press("lantern", Modifiers::default());
    ui.keys("ctrl-t");
    ui.press("tidepool", Modifiers::default());
    assert!(!ui.editing(), "the field was for lantern");
    ui.text("moved");
    assert_eq!(ui.query(), "moved", "the letters are for the search");
    assert_eq!(ui.tags(&id("acorn/tidepool")), before);
}

pub fn search_keeps(ui: &mut Ui) {
    let folded = ui.target();
    ui.text("tidepool");
    assert_eq!(ui.selected(), "tidepool");
    assert_eq!(ui.target(), folded, "a search changes nothing for Enter");
}

pub fn pick_is_safe(ui: &mut Ui) {
    let sink = ui.slow();
    let wait = ui.ask(|answer| Request::Pick { text: "kettle".to_string(), answer });
    ui.end(&sink, Outcome::default());
    assert!(ui.visible(), "the shell still waits for a path");
    assert_eq!(ui.query(), "kettle");
    // So does one that began while it waits.
    let sink = ui.slow();
    ui.end(&sink, Outcome::default());
    assert!(ui.visible());
    ui.keys("enter");
    assert_eq!(wait.recv(), Ok(Reply::Picked("/code/acorn/kettle".to_string())));
}

/// The menu and the question are open while another program changes the action.
pub fn changed_action_asks(ui: &mut Ui) {
    let own = |ui: &mut Ui, program: &str, confirm: &str| {
        ui.config(&format!(
            "\n[[actions]]\nid = \"mine\"\nlabel = \"Mine {program}\"\nrun = [\"{program}\"]\nrank = 99\n{confirm}"
        ));
    };
    let ask = "confirm = \"Really?\"\n";
    own(ui, "ls", "");
    ui.keys("down cmd-k");
    own(ui, "rm", ask);
    let first = ui.menu(|menu, _| menu.choices[menu.shown[menu.at]].row.label.clone());
    assert_eq!(first, "Mine rm", "it says what it does now");
    ui.keys("enter");
    assert_eq!((ui.above(), ui.effects().len()), ("confirm", 0));
    // A yes was for what the question said.
    own(ui, "dd", ask);
    assert_eq!(ui.above(), "nothing");
    assert!(ui.toast().contains("changed"), "{}", ui.toast());
    // Other changes of the config leave a question alone.
    ui.keys("cmd-k enter");
    ui.host.set("look.size", "look.size", &15.into()).expect("it saves");
    ui.settle();
    assert_eq!(ui.above(), "confirm");
    ui.keys("enter");
    assert_eq!(ui.effects().len(), 1);
}

pub fn config_changes_them(ui: &mut Ui) {
    let firsts = |ui: &mut Ui| {
        ui.with(|shell, _, _| [&shell.actions, &shell.common].map(|all| all[0].id.clone()))
    };
    ui.keys("down shift-down");
    assert_eq!(firsts(ui), ["code"; 2]);
    ui.config("\n[action_overrides.\"hands:code\"]\nhide = true\n");
    assert_eq!(firsts(ui), ["terminal"; 2]);
}

/// Someone reads the files of a project when it gets selected, and that takes a
/// while. What the user looks at already does not move.
pub fn late_actions(ui: &mut Ui) {
    let scripts = |ui: &mut Ui, now: &[&'static str]| {
        *ui.plugin.scripts.lock().unwrap() = now.to_vec();
        let item = ui.with(|shell, _, _| shell.target.clone().expect("it is selected"));
        ui.host.learn(&item);
        ui.settle();
    };
    let menu = |ui: &mut Ui| {
        ui.menu(|menu, _| {
            let rows = menu.shown.iter().map(|at| menu.choices[*at].row.label.to_string());
            (rows.collect::<Vec<_>>(), menu.at)
        })
    };
    *ui.plugin.scripts.lock().unwrap() = vec!["just dev"];
    ui.keys("down cmd-k");
    assert_eq!(menu(ui).0[..2], ["Open in the editor", "just dev"]);
    ui.keys("down down down");
    let before = menu(ui);
    scripts(ui, &["just dev", "just test"]);
    let (rows, at) = menu(ui);
    assert_eq!((&rows[..before.0.len()], at), (&before.0[..], before.1), "nothing moved");
    assert_eq!(rows.last().map(String::as_str), Some("just test"));
    ui.keys("escape cmd-k");
    assert_eq!(menu(ui).0[2], "just test", "now it has its own place");
    // A search for commands gets them too.
    ui.keys("escape cmd-shift-p");
    ui.text("t");
    ui.keys("down");
    let before = ui.selected();
    scripts(ui, &["just toast"]);
    assert_eq!(ui.selected(), before, "the user stays where they are");
    assert!(ui.rows().contains(&"just toast".to_string()), "{:?}", ui.rows());
    ui.keys("escape");
    scripts(ui, &[]);
}
