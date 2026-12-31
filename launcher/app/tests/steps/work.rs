//! Things that belong together: on one line, in a preview and inside of an
//! item.

use crate::Ui;
use navgator_core::{
    command::Command,
    config::{Doing, Shortcut},
    item::ItemId,
    plugin::Effect,
};
use navgator_panel::shell::{PaneId, Request};

const WORK: &str = "\n[[sources]]\nplugin = \"work\"\n";
const PAPER: &str = "/code/acorn/lantern/dark-paper";

/// `WORK` goes before the keys of the config.
fn with_work(ui: &mut Ui, more: &str) {
    let text = format!(
        "{}{more}",
        crate::demo::CONFIG.replacen("\n[keys]", &format!("{WORK}\n[keys]"), 1)
    );
    ui.host.write_config(&text).expect("valid");
    ui.settle();
}

/// The parts of the selected line, by their names.
fn parts(ui: &mut Ui) -> Vec<String> {
    ui.with(|shell, _, cx| {
        let list = shell.list.read(cx);
        let row = list.row_at(list.at).expect("an item");
        row.parts.iter().map(|&at| list.catalog.entries[at].item.name.clone()).collect()
    })
}

fn opened(ui: &mut Ui) -> Vec<String> {
    let effects = ui.effects().into_iter();
    let args = effects.filter_map(|effect| match effect {
        Effect::Launch { args, .. } => args.into_iter().next(),
        _ => None,
    });
    args.collect()
}

pub fn one_line(ui: &mut Ui) {
    with_work(ui, "");
    ui.text("lantern");
    ui.keys("down");
    ui.settle();
    assert_eq!(ui.selected().trim(), "dark-paper");
    assert_eq!(parts(ui), ["Fold the paper", "feat: paper that glows"]);
    assert!(!ui.rows().iter().any(|row| row.contains("Plan the paper")), "an old one waits inside");
    ui.shot("one-line");
    // What the search finds has a line of its own.
    ui.keys("cmd-a");
    ui.text("glows");
    ui.keys("down");
    assert_eq!(parts(ui), ["Fold the paper"]);
    ui.fresh();
}

pub fn inside(ui: &mut Ui) {
    with_work(ui, "");
    ui.text("dark-paper");
    ui.keys("down");
    assert_eq!(ui.selected().trim(), "dark-paper");
    ui.keys("alt-right");
    let mut rows = ui.rows();
    rows.sort();
    assert_eq!(rows, ["Fold the paper", "Plan the paper", "feat: paper that glows"]);
    assert_eq!(ui.query(), "", "it is another list");
    ui.shot("inside");
    // An agent has nothing inside.
    ui.keys("alt-right");
    assert_eq!(ui.rows().len(), 3);
    assert!(ui.toast().contains("Nothing belongs to"), "{}", ui.toast());
    ui.keys("alt-left");
    assert_eq!((ui.query().as_str(), ui.selected().trim()), ("dark-paper", "dark-paper"));
    ui.keys("alt-right escape");
    assert!(ui.visible() && ui.rows().len() != 3, "back goes out first");
    ui.fresh();
}

pub fn in_a_preview(ui: &mut Ui) {
    with_work(ui, "");
    ui.text("lantern");
    ui.settle();
    ui.keys("cmd-2 down");
    ui.settle();
    assert_ne!(ui.pane(), PaneId::List);
    assert_eq!(ui.target(), "feat: paper that glows", "the actions are for the row");
    let hint = ui.with(|shell, _, _| shell.actions[0].hint.clone());
    assert_eq!(hint, "in dark-paper");
    ui.shot("item-in-preview");
    ui.keys("cmd-k");
    assert_eq!(ui.above(), "actions");
    ui.keys("escape");
    ui.keys("enter");
    assert_eq!(opened(ui), [PAPER], "its worktree is there already");
    ui.show();
    // Back in the list, the list counts again.
    ui.keys("escape");
    ui.text("lantern");
    ui.settle();
    assert_ne!(ui.target(), "feat: paper that glows");
    ui.fresh();
}

pub fn gets_a_folder(ui: &mut Ui) {
    with_work(ui, "");
    ui.text("lantern");
    ui.settle();
    ui.keys("cmd-2 down down");
    ui.settle();
    assert_eq!(ui.target(), "A second wick");
    let hint = ui.with(|shell, _, _| shell.actions[0].hint.clone());
    assert_eq!(hint, "makes a worktree first");
    ui.keys("enter");
    ui.settle();
    assert_eq!(opened(ui), ["/code/acorn/lantern/wick"], "first the worktree, then the editor");
    ui.fresh();
}

pub fn views(ui: &mut Ui) {
    with_work(
        ui,
        "\n[[views]]\nname = \"Needs me\"\nshow = [\"kind:pull\", \"kind:agent plan\"]\n",
    );
    ui.text("view:needs-me ");
    ui.settle();
    let rows = ui.rows();
    for name in ["feat: paper that glows", "Plan the paper"] {
        assert!(rows.iter().any(|row| row.trim() == name), "{name} is in {rows:?}");
    }
    assert!(!rows.iter().any(|row| row.trim() == "Fold the paper"));
    ui.fresh();
}

pub fn searches(ui: &mut Ui) {
    let search = || Request::Search("kind:worktree".to_string());
    ui.hide(true);
    ui.request(search());
    ui.settle();
    let text =
        |ui: &mut Ui| ui.with(|shell, _, cx| shell.list.read(cx).ask.text.trim().to_string());
    assert_eq!((ui.visible(), text(ui).as_str()), (true, "kind:worktree"));
    ui.request(search());
    ui.settle();
    assert!(!ui.visible(), "the same key again hides it");
    // With another search in it, the panel stays and shows this one.
    ui.show();
    ui.text("lantern");
    ui.request(search());
    ui.settle();
    assert_eq!((ui.visible(), text(ui).as_str()), (true, "kind:worktree"));
    ui.fresh();
}

pub fn titles(ui: &mut Ui) {
    with_work(ui, "");
    ui.text("lantern");
    ui.keys("down");
    ui.settle();
    let title = |ui: &mut Ui| {
        ui.with(|shell, _, cx| {
            let list = shell.list.read(cx);
            let row = list.row_at(list.at).expect("an item").clone();
            list.title(&list.catalog.entries[row.entry], &row.parts).to_string()
        })
    };
    assert_eq!(title(ui), "paper that glows");
    let id = ItemId::new(format!("path:{PAPER}"));
    ui.host.mark(&id, |mark| mark.name = Some("my paper".to_string())).expect("it saves");
    ui.settle();
    assert_eq!(title(ui), "my paper");
    ui.fresh();
}

pub fn shortcuts(ui: &mut Ui) {
    let doing =
        |run: &str, on: &str| Request::Do(Doing { run: run.to_string(), on: Some(on.to_string()) });
    let paper = format!("path:{PAPER}");
    ui.hide(true);
    ui.request(doing("hands:code", &paper));
    ui.settle();
    assert_eq!(opened(ui), [PAPER]);
    assert!(!ui.visible(), "nobody needs the panel for it");
    // It asks before it removes something, and that needs the panel.
    ui.request(doing("hands:remove", &paper));
    ui.settle();
    assert_eq!((ui.visible(), ui.above()), (true, "confirm"));
    ui.keys("escape");
    ui.request(doing("hands:code", "path:/gone"));
    ui.settle();
    assert_eq!(opened(ui), Vec::<String>::new());
    assert!(ui.toast().contains("does nothing"), "{}", ui.toast());

    // Nobody looked at the scripts of this project yet.
    *ui.plugin.scripts.lock().unwrap() = vec!["just first"];
    ui.ran();
    let gravel = navgator_demo::id("acorn/gravel").to_string();
    ui.hide(true);
    ui.request(doing("hands:just first", &gravel));
    ui.settle();
    let ran = ui.ran();
    ui.plugin.scripts.lock().unwrap().clear();
    ui.request(doing("hands:no such", &gravel));
    ui.settle();
    assert_eq!(ran, ["just first gravel"], "once");
    assert!(ui.toast().contains("does nothing") && ui.ran().is_empty());

    // The menu of actions records one.
    ui.fresh();
    ui.with(|shell, window, cx| {
        let action = shell.actions[0].clone();
        shell.command(Command::Actions, window, cx);
        shell.do_action(navgator_panel::choice::ActionDo::Shortcut(action), window, cx);
    });
    assert_eq!(ui.above(), "record");
    ui.keys("j");
    assert_eq!(ui.above(), "record", "a plain key belongs to the other apps");
    ui.keys("ctrl-alt-j");
    assert_eq!(ui.above(), "nothing");
    let shortcuts = ui.host.config().shortcuts.clone();
    assert!(matches!(&shortcuts["ctrl+alt+j"], Shortcut::Run(doing) if doing.run == "hands:code"));
    ui.fresh();
}

pub fn presets(ui: &mut Ui) {
    ui.command(Command::Presets);
    assert_eq!(ui.above(), "presets");
    ui.shot("presets");
    // The last one turns everything off.
    ui.keys("up enter");
    ui.settle();
    assert_eq!(ui.above(), "nothing");
    let config = ui.host.config();
    assert!(config.off.contains(&"demo".to_string()), "{:?}", config.off);
    assert_eq!(config.sources.len(), 2, "nothing of the user is lost");
    assert!(ui.host.catalog().get(&ItemId::path("/code/acorn/lantern")).is_none());
    ui.config("");
    assert!(ui.host.catalog().get(&ItemId::path("/code/acorn/lantern")).is_some());
    ui.fresh();
}
