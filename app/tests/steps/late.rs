//! What arrives after the user went on, and what shows when.

use super::actions::ran;
use crate::Ui;
use gpui::{px, size};
use navgator_app::{
    platform,
    preview::PreviewEvent,
    shell::{Overlay, Request, Shell},
};
use navgator_core::{
    command::Command,
    item::ItemId,
    plugin::{Action, Effect, Outcome, Sink, Step, Values},
    problem::Problem,
};
use std::{sync::atomic::Ordering, time::Duration};

/// A run that shows its dialog, and its end in the hand of the check.
fn slow(ui: &mut Ui) -> Sink<Step> {
    ui.with(|shell, window, cx| shell.start_named("slow", window, cx));
    ui.settle();
    assert_eq!(ui.above(), "progress");
    ran(ui);
    let sink = ui.plugin.waiting.lock().unwrap().pop();
    sink.expect("it runs")
}

fn end(ui: &mut Ui, sink: &Sink<Step>, outcome: Outcome) {
    sink.put(Step::Finished(outcome));
    sink.done(Ok(()));
    ui.settle();
}

fn selects_dark_paper() -> Outcome {
    Outcome {
        say: "The worktree is ready".to_string(),
        select: Some(navgator_demo::id("acorn/lantern/dark-paper")),
        ..Outcome::default()
    }
}

pub fn new_worktree(ui: &mut Ui) {
    ui.text("lantern");
    ui.with(|shell, window, cx| shell.start_named("worktree", window, cx));
    ui.settle();
    ui.text("feat/x");
    ui.keys("enter");
    assert_eq!(ui.selected(), "  dark-paper");
    ran(ui);
    ui.keys("enter");
    assert_eq!(ran(ui), ["code dark-paper"]);
}

pub fn link(ui: &mut Ui) {
    ui.text("kettle");
    ui.with(|shell, _, cx| {
        let id = navgator_demo::id("acorn/lantern/dark-paper");
        shell
            .preview
            .update(cx, |_, cx| cx.emit(PreviewEvent::Go(id)));
    });
    ui.settle();
    assert_eq!(
        (ui.query().as_str(), ui.selected().as_str()),
        ("", "  dark-paper")
    );
}

pub fn on_its_way(ui: &mut Ui) {
    let sink = slow(ui);
    let outcome = Outcome {
        select: Some(ItemId::new("path:/code/acorn/tidepool/not-yet")),
        ..selects_dark_paper()
    };
    end(ui, &sink, outcome);
    ui.keys("enter");
    assert!(ran(ui).is_empty(), "nothing else opens in its place");
    assert!(ui.visible());
    ui.keys("cmd-k");
    assert_eq!(ui.above(), "nothing", "there is no item to act on");
    // The user goes on, and it does not come back later.
    ui.keys("down up enter");
    assert_eq!(ran(ui), ["code moon-phase"]);
}

pub fn selects(ui: &mut Ui) {
    let sink = slow(ui);
    ui.keys("escape");
    ui.text("kettle");
    end(ui, &sink, selects_dark_paper());
    assert_eq!(
        (ui.query().as_str(), ui.selected().as_str()),
        ("kettle", "kettle")
    );
    assert!(
        ui.toast().contains("The worktree is ready"),
        "{}",
        ui.toast()
    );
    ui.shot("late-result");
    ui.with(|shell, window, cx| shell.read_toast(window, cx));
    ui.settle();
    assert_eq!(ui.selected(), "  dark-paper", "the message leads to it");
}

pub fn dismisses(ui: &mut Ui) {
    let sink = slow(ui);
    ui.keys("escape");
    ui.text("kett");
    end(ui, &sink, Outcome::default());
    assert!(ui.visible());
    assert_eq!(ui.query(), "kett");
    assert!(ui.toast().contains("Fetch"), "{}", ui.toast());
    // Nobody did anything since, so it ends as if the dialog was there.
    ui.fresh();
    let sink = slow(ui);
    ui.keys("escape");
    end(ui, &sink, Outcome::default());
    assert!(!ui.visible());
}

pub fn fails(ui: &mut Ui) {
    let sink = slow(ui);
    ui.keys("escape");
    ui.text("kett");
    let fix = Action {
        plugin: "hands".to_string(),
        ..Action::new("install", "Install it", "")
    };
    sink.done(Err(Problem::new("No network").fix(fix)));
    ui.settle();
    assert_eq!((ui.above(), ui.toast().as_str()), ("nothing", "No network"));
    ui.keys("enter");
    assert_eq!(ran(ui), ["code kettle"], "Enter does what it did before");
}

pub fn goes_on(ui: &mut Ui) {
    let sink = slow(ui);
    ui.keys("escape");
    ui.text("kett");
    let next = Action {
        plugin: "hands".to_string(),
        values: Values::from([("branch".to_string(), "feat/steam".to_string())]),
        ..Action::new("worktree", "New worktree", "")
    };
    let outcome = Outcome {
        then: Some(Effect::Action(Box::new(next))),
        ..Outcome::default()
    };
    end(ui, &sink, outcome);
    assert_eq!(ui.above(), "nothing");
    ui.with(|shell, window, cx| shell.read_toast(window, cx));
    ui.settle();
    assert_eq!(ui.above(), "form");
    ui.keys("enter");
    let ran = ran(ui);
    assert!(
        ran[0].starts_with("worktree moon-phase branch=feat/steam"),
        "{ran:?}"
    );
}

pub fn hidden(ui: &mut Ui) {
    let sink = slow(ui);
    ui.with(|shell, window, cx| shell.dismiss(false, window, cx));
    ui.settle();
    sink.done(Err(Problem::new("The remote hung up")));
    ui.settle();
    assert!(
        !ui.visible(),
        "it does not take the keyboard of another app"
    );
    ui.wait(Duration::from_secs(60));
    ui.with(|shell, window, cx| shell.show(window, cx));
    ui.settle();
    assert_eq!(ui.toast(), "The remote hung up", "it waits to be read");
    ui.wait(Duration::from_secs(11));
    assert_eq!(ui.toast(), "");
}

pub fn live_search(ui: &mut Ui) {
    let type_on = |ui: &mut Ui, letter: &str| {
        ui.text(letter);
        let there = |ui: &mut Ui| ui.rows().iter().any(|row| row.starts_with("whal-"));
        let before = there(ui);
        ui.wait(Duration::from_millis(400));
        ui.settle();
        (before, there(ui))
    };
    ui.plugin.searches.lock().unwrap().clear();
    assert!(type_on(ui, "wha").1);
    assert_eq!(
        type_on(ui, "l"),
        (true, true),
        "they stay for the next letter"
    );
    assert_eq!(*ui.plugin.searches.lock().unwrap(), ["wha", "whal"]);
    ui.keys("escape");
    ui.settle();
    ui.text("whale");
    ui.wait(Duration::from_millis(400));
    ui.settle();
    assert_eq!(ui.rows(), ["whale-song"], "the old ones went");
}

pub fn show(ui: &mut Ui) {
    let scans = ui.plugin.scans.load(Ordering::SeqCst);
    ui.with(|shell, window, cx| shell.dismiss(true, window, cx));
    ui.settle();
    ui.plugin.clock.fetch_add(60, Ordering::SeqCst);
    ui.with(|shell, window, cx| shell.show(window, cx));
    ui.settle();
    assert_eq!(ui.plugin.scans.load(Ordering::SeqCst), scans);
    ui.keys("cmd-r");
    assert!(
        ui.plugin.scans.load(Ordering::SeqCst) > scans,
        "asking does"
    );
    ui.plugin.clock.store(0, Ordering::SeqCst);
}

pub fn hidden_preview(ui: &mut Ui) {
    let seen = |ui: &Ui| std::mem::take(&mut *ui.plugin.previews.lock().unwrap());
    ui.text("moon-phase");
    ui.keys("down");
    seen(ui);
    // The next session starts at the top, where nobody looks yet.
    ui.keys("cmd-a backspace alt-right alt-right");
    ui.settle();
    seen(ui);
    ui.with(|shell, window, cx| {
        shell
            .list
            .update(cx, |list, cx| list.command(Command::Down, cx));
        shell.dismiss(false, window, cx);
    });
    ui.settle();
    assert_eq!(seen(ui), Vec::<String>::new(), "nobody sees it");
    ui.with(|shell, window, cx| shell.show(window, cx));
    ui.settle();
    assert_eq!(seen(ui), ["main"], "now it matters");
}

pub fn badge(ui: &mut Ui) {
    // The repo itself is an hour younger than its last worktree.
    let id = navgator_demo::id("acorn/lantern");
    ui.host.opened(&id).expect("it saves");
    ui.settle();
    let (badge, time) = ui.with(|shell, _, cx| {
        let list = shell.list.read(cx);
        let at = list
            .catalog
            .at(&navgator_demo::id("acorn/lantern"))
            .unwrap();
        let row = (0..)
            .map_while(|line| list.lines.get(line).map(|_| line))
            .filter_map(|line| list.row_at(line))
            .find(|row| row.entry == at)
            .expect("its row");
        let child = list.stands_for(row).expect("a badge");
        let child = &list.catalog.entries[child];
        (
            navgator_app::time::age(list.ask.now, child.item.recent().unwrap()),
            list.when(&list.catalog.entries[at], row),
        )
    });
    assert_eq!(badge, time);

    // What the user hid is nothing that Enter opens.
    let stands = |ui: &mut Ui| {
        ui.with(|shell, _, cx| {
            let list = shell.list.read(cx);
            let at = list.catalog.at(&id).expect("it is there");
            let row = (0..list.lines.len())
                .filter_map(|line| list.row_at(line))
                .find(|row| row.entry == at)
                .expect("its row");
            let child = list.stands_for(row)?;
            Some(list.catalog.entries[child].item.id.clone())
        })
    };
    let last = stands(ui).expect("a worktree");
    ui.host
        .mark(&last, |mark| mark.hidden = Some(true))
        .expect("it saves");
    ui.settle();
    let next = stands(ui);
    ui.host
        .mark(&last, |mark| mark.hidden = None)
        .expect("it saves");
    ui.settle();
    assert!(next.is_some_and(|next| next != last), "the next one shows");
    assert_eq!(stands(ui), Some(last));
}

pub fn footer(ui: &mut Ui) {
    let offered = |ui: &mut Ui| {
        let hints = ui.with(|shell, _, cx| shell.hinted(cx));
        hints
            .into_iter()
            .map(|(command, _)| command)
            .collect::<Vec<_>>()
    };
    assert!(offered(ui).contains(&Command::Actions));
    ui.text("zzqqxx");
    let none = offered(ui);
    for command in [
        Command::Open,
        Command::Actions,
        Command::CopyPath,
        Command::EditTags,
    ] {
        assert!(!none.contains(&command), "{command:?} has no item");
    }
    assert!(none.contains(&Command::Create));
    ui.keys("escape ctrl-t");
    assert_eq!(offered(ui), [Command::Confirm, Command::Back]);
    ui.shot("footer-edit");
    let run = |ui: &mut Ui, command: Command| {
        ui.with(|shell, window, cx| shell.command(command, window, cx));
        ui.settle();
    };
    ui.text("harbor");
    run(ui, Command::Confirm);
    let tags = |ui: &Ui| {
        let catalog = ui.host.catalog();
        let entry = catalog.get(&navgator_demo::id("acorn/tidepool")).unwrap();
        entry.item.tags.clone()
    };
    assert!(tags(ui).contains(&"harbor".to_string()), "the button saves");
    ui.keys("ctrl-t");
    ui.text("never");
    run(ui, Command::Back);
    assert!(
        !tags(ui).contains(&"never".to_string()),
        "and this one does not"
    );
    assert!(ui.visible());
    let id = navgator_demo::id("acorn/tidepool");
    ui.host
        .mark(&id, |mark| mark.tags = None)
        .expect("it saves");
}

pub fn key_names(ui: &mut Ui) {
    ui.keys("f1");
    ui.shot("keys-named");
    let keys = ui.with(|shell, _, cx| match &shell.overlay {
        Some(Overlay::Keys(names)) => Shell::listed_keys(names, cx),
        _ => panic!("the keys show"),
    });
    let place = |name: &str| {
        let group = keys.iter().find(|(at, _)| *at == name).expect("a group");
        group
            .1
            .iter()
            .map(|(name, _)| name.clone())
            .collect::<Vec<_>>()
    };
    let everywhere = place("Everywhere");
    assert!(
        everywhere.contains(&"Run the tests".to_string()),
        "{everywhere:?}"
    );
    assert!(!everywhere.contains(&"test".to_string()));
    let preview = place("In the preview");
    assert!(preview.len() > 5, "{preview:?}");
    // An own action has its name also when it is not for the selected item.
    ui.keys("escape");
    let old = crate::demo::CONFIG;
    let own = "[[actions]]\nid = \"polish\"\nlabel = \"Polish the brass\"\nwhen = \"zzqqxx\"\nrun = [\"polish\"]\n";
    ui.host
        .write_config(&format!("{old}\"cmd+u\" = \"polish\"\n\n{own}"))
        .expect("valid");
    ui.settle();
    ui.keys("f1");
    let names = ui.with(|shell, _, cx| match &shell.overlay {
        Some(Overlay::Keys(names)) => format!("{:?}", Shell::listed_keys(names, cx)),
        _ => panic!("the keys show"),
    });
    ui.host.write_config(old).expect("valid");
    assert!(names.contains("Polish the brass"), "{names}");
}

pub fn app_fix(ui: &mut Ui) {
    let fix = Action {
        plugin: "app".to_string(),
        ..Action::new(Command::Sources.id(), "Open the sources", "")
    };
    let problem = Problem::new("No folder to look in").fix(fix);
    ui.with(|shell, window, cx| {
        shell.trouble(problem, window, cx);
        shell.read_toast(window, cx);
    });
    ui.settle();
    ui.keys("enter");
    assert_eq!(ui.above(), "settings");
}

pub fn settings_cover(_: &mut Ui) {
    // On a wide screen the card leaves room, where the header of the preview
    // showed its buttons.
    let mut wide = Ui::open(crate::demo::CONFIG, size(px(1728.), px(900.)));
    let colors = |ui: &mut Ui| {
        let image = ui.image();
        let scale = image.width() / 1728;
        let area =
            image::imageops::crop_imm(&image, 1_640 * scale, 6 * scale, 80 * scale, 26 * scale);
        let area = area.to_image();
        let colors = area.pixels().collect::<std::collections::HashSet<_>>();
        colors.len()
    };
    assert!(colors(&mut wide) > 1, "the buttons are there");
    wide.keys("cmd-,");
    wide.shot("settings-cover");
    assert_eq!(colors(&mut wide), 1, "and the settings cover them");
}

pub fn changes(ui: &mut Ui) {
    let asked = |ui: &mut Ui, text: &str| {
        ui.keys("cmd-a backspace cmd-backspace");
        ui.settle();
        ui.plugin.searches.lock().unwrap().clear();
        ui.text(text);
        ui.wait(Duration::from_millis(400));
        ui.settle();
        std::mem::take(&mut *ui.plugin.searches.lock().unwrap())
    };
    // The word alone reaches the sources. An owner or a name beside it would
    // start a search on GitHub, where nothing has changes.
    assert_eq!(asked(ui, "is:dirty "), ["is:dirty"]);
    assert_eq!(asked(ui, "@acorn moon is:dirty "), ["is:dirty"]);
    // Two repos of an owner are few, and GitHub knows the others. Eight are
    // enough.
    assert_eq!(asked(ui, "@harbor-labs "), ["@harbor-labs"]);
    assert_eq!(asked(ui, "@acorn "), Vec::<String>::new());
    // The sources read a filter better than its loose words.
    let whole = "@acorn lang:rust \"night sky\"";
    assert_eq!(asked(ui, whole), [whole]);
    assert_eq!(asked(ui, "ab"), Vec::<String>::new(), "too short");
    assert_eq!(asked(ui, "-@acorn zz"), Vec::<String>::new());
}

pub fn hidden_search(ui: &mut Ui) {
    let seen = |ui: &Ui| std::mem::take(&mut *ui.plugin.searches.lock().unwrap());
    let hide = |ui: &mut Ui, reset| {
        ui.with(|shell, window, cx| shell.dismiss(reset, window, cx));
        ui.settle();
        ui.wait(Duration::from_secs(1));
    };
    let show = |ui: &mut Ui| {
        ui.with(|shell, window, cx| shell.show(window, cx));
        ui.settle();
    };
    seen(ui);
    ui.cx.simulate_input(ui.window, "whale");
    hide(ui, false);
    assert_eq!(seen(ui), Vec::<String>::new(), "nobody waits for it");
    show(ui);
    assert_eq!(
        (ui.query().as_str(), seen(ui)),
        ("whale", vec!["whale".into()])
    );
    assert_eq!(ui.rows(), ["whale-song"]);
    // It is done, so the next look starts nothing.
    hide(ui, false);
    show(ui);
    assert_eq!(seen(ui), Vec::<String>::new());
    // One that runs already stops, and starts again.
    ui.keys("cmd-a backspace");
    ui.text("whelk");
    let running = |ui: &Ui| {
        let sinks = ui.plugin.looking.lock().unwrap();
        let stopped = sinks.iter().map(|sink| sink.cancel.is_cancelled());
        stopped.map(|stopped| !stopped).collect::<Vec<_>>()
    };
    assert_eq!(running(ui), [true]);
    hide(ui, false);
    assert_eq!(running(ui), [false]);
    show(ui);
    assert_eq!(running(ui), [false, true]);
    ui.keys("cmd-a backspace");
    ui.text("whale");
    assert_eq!(running(ui), [false, false]);
    seen(ui);
    // What it found goes with the search.
    hide(ui, true);
    let live = ui.host.live();
    assert!(live.is_empty(), "{live:?}");
    show(ui);
    assert_eq!(seen(ui), Vec::<String>::new());
}

pub fn stopped_too_late(ui: &mut Ui) {
    let stopped = |ui: &mut Ui| {
        let sink = slow(ui);
        ui.with(|shell, window, cx| shell.stop_shown(window, cx));
        ui.settle();
        assert!(sink.cancel.is_cancelled());
        sink
    };
    let sink = stopped(ui);
    end(ui, &sink, selects_dark_paper());
    assert!(
        ui.toast().contains("The worktree is ready"),
        "{}",
        ui.toast()
    );
    assert_eq!(ui.selected(), "tidepool", "it takes nothing over");
    ui.with(|shell, window, cx| shell.read_toast(window, cx));
    ui.settle();
    assert_eq!(ui.selected(), "  dark-paper", "the message leads to it");

    // The last step of what the user stopped does not start by itself.
    ui.fresh();
    let sink = stopped(ui);
    let outcome = Outcome {
        then: Some(Effect::OpenUrl("https://example.com".to_string())),
        ..Outcome::default()
    };
    end(ui, &sink, outcome);
    assert!(ui.effects().is_empty() && ui.visible());

    // It really stopped, and the user knows.
    ui.fresh();
    let sink = stopped(ui);
    sink.done(Ok(()));
    ui.settle();
    assert_eq!(ui.toast(), "");
}

fn ask_to_quit(ui: &mut Ui) {
    platform::has_quit();
    ui.with(|shell, window, cx| shell.request(Request::Quit, window, cx));
    ui.settle();
}

pub fn quit(ui: &mut Ui) {
    ask_to_quit(ui);
    assert!(platform::has_quit(), "nothing to wait for");
    *ui = Ui::open(crate::demo::CONFIG, size(px(1280.), px(800.)));

    let sink = slow(ui);
    ask_to_quit(ui);
    assert!(sink.cancel.is_cancelled(), "the run hears of it");
    assert!(!platform::has_quit(), "it may be in the middle of a step");
    sink.done(Err(Problem::new("Stopped")));
    ui.settle();
    assert!(platform::has_quit());
    *ui = Ui::open(crate::demo::CONFIG, size(px(1280.), px(800.)));
}

pub fn quit_anyway(ui: &mut Ui) {
    let _never_ends = slow(ui);
    ask_to_quit(ui);
    assert!(!platform::has_quit());
    ui.wait(Duration::from_secs(5));
    ui.settle();
    assert!(platform::has_quit());
    *ui = Ui::open(crate::demo::CONFIG, size(px(1280.), px(800.)));
}

fn menu(ui: &mut Ui) -> (Vec<String>, usize) {
    ui.with(|shell, _, _| {
        let Some(Overlay::Actions(menu)) = &shell.overlay else {
            panic!("the action menu is open");
        };
        (menu.describe(), menu.at)
    })
}

pub fn more_actions(ui: &mut Ui) {
    let scripts = |ui: &Ui, now: &[&'static str]| {
        *ui.plugin.scripts.lock().unwrap() = now.to_vec();
    };
    // Someone reads the files of a project when it gets selected.
    scripts(ui, &["just dev"]);
    ui.keys("down cmd-k");
    let (rows, _) = menu(ui);
    assert_eq!(rows[..2], ["Open in the editor", "just dev"]);
    assert_eq!(rows.last().map(String::as_str), Some("-"));

    // The menu is open for a while, and then there is one more.
    ui.keys("down down down");
    let before = menu(ui);
    scripts(ui, &["just dev", "just test"]);
    let host = std::sync::Arc::clone(&ui.host);
    let item = ui.with(|shell, _, _| shell.target.clone().expect("it is selected"));
    host.learn(&item);
    ui.settle();
    let (rows, at) = menu(ui);
    assert_eq!(rows[..before.0.len()], before.0, "nothing moved");
    assert_eq!(at, before.1);
    assert_eq!(rows.last().map(String::as_str), Some("just test"));
    ui.keys("escape");
    ui.keys("cmd-k");
    assert_eq!(menu(ui).0[2], "just test", "now it has its own place");
    ui.keys("escape");
    scripts(ui, &[]);
    host.learn(&item);
    ui.settle();
}

pub fn open_editor(ui: &mut Ui) {
    platform::stay_open(true);
    ui.keys("enter");
    assert_eq!(ui.above(), "progress", "the program still runs");
    // Its window comes and takes the keyboard.
    ui.with(|shell, window, cx| shell.blurred(window, cx));
    ui.settle();
    assert!(!ui.visible() && ui.above() == "nothing");
    ask_to_quit(ui);
    assert!(platform::has_quit(), "it goes on without the app");
    *ui = Ui::open(crate::demo::CONFIG, size(px(1280.), px(800.)));

    // Four at a time, and none of them ends.
    ui.effects();
    ui.keys("cmd-shift-right cmd-up");
    ui.keys("shift-down shift-down shift-down shift-down shift-down enter");
    assert_eq!(ui.effects().len(), 4);
    ui.wait(Duration::from_secs(4));
    ui.settle();
    assert_eq!(ui.effects().len(), 2, "the others do not wait");
    platform::stay_open(false);
    *ui = Ui::open(crate::demo::CONFIG, size(px(1280.), px(800.)));
}
