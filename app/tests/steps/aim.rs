//! A command is for what the user meant, whatever the list does meanwhile.

use super::actions::ran;
use crate::Ui;
use gpui::{point, px, Modifiers};
use navgator_app::shell::{Overlay, Request};
use navgator_core::plugin::{Effect, Outcome, Step};
use navgator_demo::id;
use std::sync::{Arc, Mutex};

fn press(ui: &mut Ui, name: &str, held: Modifiers) {
    let rows = ui.rows();
    let row = rows.iter().position(|row| row.trim() == name);
    let row = row.unwrap_or_else(|| panic!("no {name} in {rows:?}"));
    let at = point(px(200.), px(36. + 4. + 24.5 * (row as f32 + 0.5)));
    ui.cx
        .simulate_mouse_move(ui.window, at, None, Modifiers::default());
    ui.cx.simulate_click(ui.window, at, held);
    ui.settle();
}

fn many(ui: &mut Ui) -> Vec<String> {
    ui.with(|shell, _, _| shell.many.iter().map(|item| item.name.clone()).collect())
}

fn hidden(ui: &Ui, item: &str) -> bool {
    ui.host.marked(&id(item)).hidden.unwrap_or(false)
}

/// Let every action that waits come to its end.
fn end_all(ui: &mut Ui) {
    loop {
        let waiting = std::mem::take(&mut *ui.plugin.waiting.lock().unwrap());
        if waiting.is_empty() {
            return;
        }
        for sink in waiting {
            sink.put(Step::Finished(Outcome::default()));
            sink.done(Ok(()));
        }
        ui.settle();
    }
}

pub fn no_row(ui: &mut Ui) {
    let hide = |ui: &Ui, on: Option<bool>| {
        let gravel = id("acorn/gravel");
        ui.host
            .mark(&gravel, |mark| mark.hidden = on)
            .expect("it saves");
    };
    hide(ui, Some(true));
    ui.settle();
    let path = Some("/code/acorn/gravel".to_string());
    ui.with(|shell, window, cx| shell.request(Request::Actions(path), window, cx));
    ui.settle();
    let about = ui.with(|shell, _, _| match &shell.overlay {
        Some(Overlay::Actions(menu)) => menu.item.name.clone(),
        _ => "nothing".to_string(),
    });
    assert_eq!(about, "gravel", "and not the first row");
    // It stays the selected one, also for a command of the search.
    ui.keys("escape cmd-shift-p");
    ui.text("copy path");
    ui.effects();
    ui.keys("enter");
    let copied = ui.effects();
    assert_eq!(copied, [Effect::Copy("/code/acorn/gravel".to_string())]);
    // It has no row, so a selection begins with the row that was clicked.
    ui.with(|shell, _, cx| {
        let gravel = id("acorn/gravel");
        shell.list.update(cx, |list, cx| list.want(gravel, cx));
    });
    ui.settle();
    press(ui, "Downloads", Modifiers::command());
    ui.keys("enter");
    assert_eq!(ran(ui), ["code Downloads"]);
    hide(ui, None);
}

pub fn found_command(ui: &mut Ui) {
    ui.text("dark-paper");
    ui.keys("down");
    assert_eq!(ui.selected(), "  dark-paper");
    ui.keys("cmd-shift-p");
    ui.text("hide from");
    ui.keys("enter");
    assert!(hidden(ui, "acorn/lantern/dark-paper"), "{}", ui.toast());
    assert!(!hidden(ui, "acorn/tidepool"));
    ui.host
        .mark(&id("acorn/lantern/dark-paper"), |mark| mark.hidden = None)
        .expect("it saves");
}

pub fn one_is_left(ui: &mut Ui) {
    press(ui, "Downloads", Modifiers::default());
    press(ui, "lantern", Modifiers::command());
    assert_eq!(many(ui).len(), 2);
    press(ui, "lantern", Modifiers::command());
    assert_eq!(ui.selected(), "Downloads");
    ui.keys("enter");
    assert_eq!(ran(ui), ["code Downloads"]);
}

pub fn edit_ends(ui: &mut Ui) {
    let before = ui.host.catalog();
    let tags = |name: &str| {
        before
            .get(&id(name))
            .expect("it is there")
            .item
            .tags
            .clone()
    };
    let tidepool = tags("acorn/tidepool");
    press(ui, "lantern", Modifiers::default());
    ui.keys("ctrl-t");
    press(ui, "tidepool", Modifiers::default());
    let editing = ui.with(|shell, _, cx| shell.list.read(cx).editing().is_some());
    assert!(!editing, "the field was for lantern");
    ui.text("moved");
    assert_eq!(ui.query(), "moved", "the letters are for the search");
    let after = ui.host.catalog();
    let now = &after.get(&id("acorn/tidepool")).expect("there").item.tags;
    assert_eq!(*now, tidepool);
}

pub fn no_groups(ui: &mut Ui) {
    ui.keys("cmd-g");
    ui.keys("cmd-up right down right cmd-up");
    let rows = ui.rows();
    let count = rows.len().min(8);
    for _ in 1..count {
        ui.keys("shift-down");
    }
    let kinds = ui.with(|shell, _, _| {
        let kinds = shell.many.iter().map(|item| item.kind.clone());
        kinds.collect::<Vec<_>>()
    });
    assert!(kinds.len() > 1, "{rows:?}");
    assert!(!kinds.contains(&"group".to_string()), "{kinds:?}");
    ui.keys("escape cmd-g");
}

pub fn past_the_end(ui: &mut Ui) {
    ui.keys("cmd-down up shift-up");
    assert_eq!(many(ui).len(), 2);
    for _ in 0..4 {
        ui.keys("shift-down");
    }
    assert_ne!(ui.selected(), "+ Add a source");
    ui.keys("enter");
    assert_ne!(ui.above(), "settings");
}

pub fn search_keeps(ui: &mut Ui) {
    let target = |ui: &mut Ui| {
        ui.with(|shell, _, _| shell.target.as_ref().map(|item| item.name.clone()))
            .expect("a target")
    };
    let row = |ui: &mut Ui, name: &str| {
        press(ui, name, Modifiers::default());
        target(ui)
    };
    let folded = row(ui, "tidepool");
    ui.text("tidepool");
    assert_eq!(ui.selected(), "tidepool");
    assert_eq!(target(ui), folded, "a search changes nothing for Enter");
}

pub fn stop(ui: &mut Ui) {
    ui.keys("down");
    for _ in 0..7 {
        ui.keys("shift-down");
    }
    assert_eq!(many(ui).len(), 8);
    ui.with(|shell, window, cx| shell.start_named("slow", window, cx));
    ui.settle();
    assert_eq!(ui.above(), "many", "so many need a yes");
    ui.keys("enter");
    assert_eq!(ui.above(), "batch");
    ui.shot("batch");
    let began = ran(ui).len();
    assert!(began < 8, "some wait for their turn");
    ui.with(|shell, window, cx| shell.stop_shown(window, cx));
    ui.settle();
    end_all(ui);
    assert!(ran(ui).is_empty(), "nothing more begins");
    assert!(ui.toast().contains("then stopped"), "{}", ui.toast());
    assert!(ui.visible());
}

pub fn batch_leaves_work_alone(ui: &mut Ui) {
    ui.keys("down shift-down");
    ui.with(|shell, window, cx| shell.start_named("slow", window, cx));
    ui.settle();
    ui.keys("escape ctrl-t");
    ui.text("half");
    end_all(ui);
    assert!(ui.visible(), "the user types");
    assert!(ui.with(|shell, _, cx| shell.list.read(cx).editing().is_some()));
    // Without anything else going on, it ends as one action does.
    ui.fresh();
    ui.keys("down shift-down");
    ui.with(|shell, window, cx| shell.start_named("slow", window, cx));
    ui.settle();
    end_all(ui);
    assert!(!ui.visible());
}

pub fn pick_is_safe(ui: &mut Ui) {
    ui.with(|shell, window, cx| shell.start_named("slow", window, cx));
    ui.settle();
    let said = Arc::new(Mutex::new(0));
    let count = Arc::clone(&said);
    let request = Request::Pick {
        text: "kettle".to_string(),
        answer: Box::new(move |_| *count.lock().unwrap() += 1),
    };
    ui.with(|shell, window, cx| shell.request(request, window, cx));
    ui.settle();
    end_all(ui);
    assert!(ui.visible(), "the shell still waits for a path");
    assert_eq!((*said.lock().unwrap(), ui.query().as_str()), (0, "kettle"));
    ui.keys("enter");
    assert_eq!(*said.lock().unwrap(), 1);
}

/// The menu and the question are open while another program changes the action.
pub fn changed_action_asks(ui: &mut Ui) {
    let own = |ui: &mut Ui, program: &str, confirm: &str| {
        let own = format!(
            "\n[[actions]]\nid = \"mine\"\nlabel = \"Mine {program}\"\nrun = [\"{program}\"]\nrank = 99\n{confirm}"
        );
        let config = format!("{}{own}", crate::demo::CONFIG);
        ui.host.write_config(&config).expect("valid");
        ui.settle();
    };
    let ask = "confirm = \"Really?\"\n";
    own(ui, "ls", "");
    ui.keys("down cmd-k");
    ui.effects();
    own(ui, "rm", ask);
    let first = ui.with(|shell, _, _| match &shell.overlay {
        Some(Overlay::Actions(menu)) => menu.describe()[menu.at].clone(),
        _ => "no menu".to_string(),
    });
    assert_eq!(first, "Mine rm", "it says what it does now");
    ui.keys("enter");
    assert_eq!((ui.above(), ui.effects().len()), ("confirm", 0));
    // A yes was for what the question said.
    own(ui, "dd", ask);
    assert_eq!(ui.above(), "nothing");
    assert!(ui.toast().contains("changed"), "{}", ui.toast());
    // Other changes of the config leave a question alone.
    ui.keys("cmd-k enter");
    assert_eq!(ui.above(), "confirm");
    ui.host
        .set_config("look.size", &15.into())
        .expect("it saves");
    ui.settle();
    assert_eq!(ui.above(), "confirm");
    ui.keys("enter");
    assert_eq!(ui.effects().len(), 1);
    ui.host.write_config(crate::demo::CONFIG).expect("valid");
    ui.settle();
}

pub fn late_choices(ui: &mut Ui) {
    ui.keys("down");
    let item = ui.with(|shell, _, _| shell.target.clone().expect("it is selected"));
    let scripts = |ui: &mut Ui, now: &[&'static str]| {
        *ui.plugin.scripts.lock().unwrap() = now.to_vec();
        ui.host.learn(&item);
        ui.settle();
    };
    ui.keys("cmd-shift-p");
    ui.text("t");
    ui.keys("down");
    let before = ui.selected();
    let target = ui.with(|shell, _, _| shell.target.clone());
    assert_eq!(target.as_ref(), Some(&item), "it is still for that one");
    scripts(ui, &["just test"]);
    assert_eq!(ui.selected(), before, "the user stays where they are");
    assert!(
        ui.rows().contains(&"just test".to_string()),
        "{:?}",
        ui.rows()
    );
    ui.keys("escape");
    scripts(ui, &[]);
}

pub fn config_changes_them(ui: &mut Ui) {
    let firsts = |ui: &mut Ui| {
        ui.with(|shell, _, _| {
            let id = |all: &[navgator_core::plugin::Action]| all.first().map(|one| one.id.clone());
            (id(&shell.actions), id(&shell.common))
        })
    };
    ui.keys("down shift-down");
    let code = Some("code".to_string());
    assert_eq!(firsts(ui), (code.clone(), code));
    let off = "\n[action_overrides.\"hands:code\"]\nhide = true\n";
    let config = format!("{}{off}", crate::demo::CONFIG);
    ui.host.write_config(&config).expect("valid");
    ui.settle();
    let terminal = Some("terminal".to_string());
    assert_eq!(firsts(ui), (terminal.clone(), terminal));
    ui.host.write_config(crate::demo::CONFIG).expect("valid");
    ui.settle();
}
