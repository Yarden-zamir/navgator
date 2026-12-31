//! What arrives after the user went on, and what shows when.

use crate::{take, Ui};
use gpui::{px, size};
use navgator_core::{
    command::Command,
    item::ItemId,
    plugin::{values, Action, Effect, Outcome, Sink, Step},
    problem::Problem,
};
use navgator_demo::id;
use navgator_panel::{platform, preview::PreviewEvent, shell::Request};
use std::{sync::atomic::Ordering, time::Duration};

fn ready() -> Outcome {
    Outcome::say("The worktree is ready").select(id("acorn/lantern/dark-paper"))
}

pub fn link(ui: &mut Ui) {
    ui.text("kettle");
    let go = PreviewEvent::Go(id("acorn/lantern/dark-paper"));
    ui.with(|shell, _, cx| shell.preview.update(cx, |_, cx| cx.emit(go)));
    ui.settle();
    assert_eq!((ui.query().as_str(), ui.selected().as_str()), ("", "  dark-paper"));
}

pub fn on_its_way(ui: &mut Ui) {
    let sink = ui.slow();
    ui.end(sink, ready().select(ItemId::new("path:/code/acorn/tidepool/not-yet")));
    ui.keys("enter");
    assert!(ui.ran().is_empty() && ui.visible(), "nothing else opens in its place");
    ui.keys("cmd-k");
    assert_eq!(ui.above(), "nothing", "there is no item to act on");
    // The user goes on, and it does not come back later.
    ui.keys("down up enter");
    assert_eq!(ui.ran(), ["code moon-phase"]);
}

/// Once the user went on, the end of a run is only a message.
pub fn ends(ui: &mut Ui) {
    // Short work shows nothing.
    ui.with(|shell, window, cx| shell.start_named(&"slow".into(), window, cx));
    assert_eq!(ui.above(), "nothing");
    ui.settle();
    assert_eq!(ui.above(), "progress");
    ui.shot("progress");

    // It selects nothing.
    ui.fresh();
    let sink = ui.slow();
    ui.keys("escape");
    ui.text("kettle");
    ui.end(sink, ready());
    assert_eq!((ui.query().as_str(), ui.selected().as_str()), ("kettle", "kettle"));
    assert!(ui.toast().contains("The worktree is ready"), "{}", ui.toast());
    ui.shot("late-result");
    ui.read_toast();
    assert_eq!(ui.selected(), "  dark-paper", "the message leads to it");

    // It hides nothing.
    ui.fresh();
    let sink = ui.slow();
    ui.keys("escape");
    ui.text("kett");
    ui.end(sink, Outcome::default());
    assert!(ui.visible() && ui.query() == "kett");
    assert!(ui.toast().contains("Fetch"), "{}", ui.toast());

    // It takes no key and no edit away.
    let sink = ui.slow();
    ui.keys("escape");
    ui.command(Command::EditNote);
    let fix = Action::new("install", "Install it", "").of("hands");
    sink.done(Err(Problem::new("No network").fix(fix)));
    ui.settle();
    assert!(ui.editing());
    assert_eq!((ui.above(), ui.toast().as_str()), ("nothing", "No network"));
    ui.keys("escape enter");
    assert_eq!(ui.ran(), ["code kettle"], "Enter does what it did before");

    // Nobody did anything since, so it ends as if the dialog was there.
    ui.fresh();
    let sink = ui.slow();
    ui.keys("escape");
    ui.end(sink, Outcome::default());
    assert!(!ui.visible());
}

pub fn goes_on(ui: &mut Ui) {
    let sink = ui.slow();
    ui.keys("escape");
    ui.text("kett");
    let next = Action::new("worktree", "New worktree", "").of("hands");
    let next = Action { values: values([("branch", "feat/steam")]), ..next };
    ui.end(sink, Outcome::default().then(Effect::Action(Box::new(next))));
    assert_eq!(ui.above(), "nothing");
    ui.read_toast();
    assert_eq!(ui.above(), "form");
    ui.keys("enter");
    let ran = ui.ran();
    assert!(ran[0].starts_with("worktree moon-phase branch=feat/steam"), "{ran:?}");
}

pub fn hidden(ui: &mut Ui) {
    let sink = ui.slow();
    ui.hide(false);
    sink.done(Err(Problem::new("The remote hung up")));
    ui.settle();
    assert!(!ui.visible(), "it does not take the keyboard of another app");
    ui.wait(Duration::from_secs(60));
    ui.show();
    assert_eq!(ui.toast(), "The remote hung up", "it waits to be read");
    ui.wait(Duration::from_secs(11));
    assert_eq!(ui.toast(), "");
}

pub fn stopped(ui: &mut Ui) {
    let stopped = |ui: &mut Ui| {
        ui.fresh();
        let sink = ui.slow();
        ui.with(|shell, window, cx| shell.stop_shown(window, cx));
        ui.settle();
        assert!(sink.cancel.is_cancelled());
        sink
    };
    // The stop came too late.
    let sink = stopped(ui);
    ui.end(sink, ready());
    assert_eq!(ui.toast(), "Too late to stop: The worktree is ready");
    assert_eq!(ui.selected(), "tidepool", "it takes nothing over");
    ui.read_toast();
    assert_eq!(ui.selected(), "  dark-paper", "the message leads to it");
    // The last step of what the user stopped does not start by itself.
    let sink = stopped(ui);
    ui.end(sink, Outcome::default().then(Effect::OpenUrl("https://example.com".to_string())));
    assert!(ui.effects().is_empty() && ui.visible());
    let search = || Outcome::default().then(Effect::Search("kettle".to_string()));
    let sink = stopped(ui);
    ui.end(sink, search());
    assert_eq!(ui.query(), "", "nor does a search");
    ui.fresh();
    let sink = ui.slow();
    ui.keys("escape");
    ui.text("lamp");
    ui.end(sink, search());
    assert_eq!(ui.query(), "lamp", "and none takes the place of what the user types");
    ui.fresh();
    let sink = ui.slow();
    ui.end(sink, search());
    assert_eq!((ui.visible(), ui.query().trim()), (true, "kettle"), "it does for who waits");
    // It really stopped, and the user knows.
    for end in [Ok(()), Err(Problem::new("Stopped"))] {
        stopped(ui).done(end);
        ui.settle();
        assert_eq!((ui.above(), ui.toast()), ("nothing", String::new()));
    }
}

/// The user types, and stops for a while.
fn search(ui: &mut Ui, text: &str) {
    ui.text(text);
    ui.wait(Duration::from_millis(400));
    ui.settle();
}

pub fn live_search(ui: &mut Ui) {
    let there = |ui: &mut Ui| ui.rows().iter().any(|row| row.starts_with("whal-"));
    take(&ui.plugin.searches);
    search(ui, "wha");
    assert!(there(ui));
    ui.text("l");
    assert!(there(ui), "they stay for the next letter");
    search(ui, "");
    assert!(there(ui));
    assert_eq!(take(&ui.plugin.searches), ["wha", "whal"]);
    ui.keys("escape");
    search(ui, "whale");
    assert_eq!(ui.rows(), ["whale-song"], "the old ones went");
}

pub fn asks_the_sources(ui: &mut Ui) {
    let whole = "@acorn lang:rust \"night sky\"";
    for (text, asked) in [
        // The word alone reaches the sources. An owner or a name beside it
        // would start a search on GitHub, where nothing has changes.
        ("is:dirty ", Some("is:dirty")),
        ("@acorn moon is:dirty ", Some("is:dirty")),
        // Two repos of an owner are few, and GitHub knows the others. Eight are
        // enough.
        ("@harbor-labs ", Some("@harbor-labs")),
        ("@acorn ", None),
        // The sources read a filter better than its loose words.
        (whole, Some(whole)),
        ("ab", None),
        ("-@acorn zz", None),
    ] {
        ui.keys("cmd-a backspace cmd-backspace");
        take(&ui.plugin.searches);
        search(ui, text);
        assert_eq!(take(&ui.plugin.searches), Vec::from_iter(asked), "{text}");
    }
}

pub fn hidden_search(ui: &mut Ui) {
    let asked = |ui: &Ui| take(&ui.plugin.searches);
    let hide = |ui: &mut Ui, reset| {
        ui.hide(reset);
        ui.wait(Duration::from_secs(1));
    };
    asked(ui);
    ui.panel.cx.simulate_input(ui.panel.window, "whale");
    hide(ui, false);
    assert!(asked(ui).is_empty(), "nobody waits for it");
    ui.show();
    assert_eq!((ui.query().as_str(), &asked(ui)[..]), ("whale", &["whale".to_string()][..]));
    assert_eq!(ui.rows(), ["whale-song"]);
    // It is done, so the next look starts nothing.
    hide(ui, false);
    ui.show();
    assert!(asked(ui).is_empty());
    // Neither does one that comes while nobody looks.
    ui.hide(false);
    ui.with(|shell, window, cx| shell.set_search("whal", window, cx));
    ui.wait(Duration::from_secs(1));
    assert!(asked(ui).is_empty());
    ui.show();
    assert_eq!(asked(ui), ["whal"]);
    // One that runs already stops, and starts again.
    ui.keys("cmd-a backspace");
    ui.text("whelk");
    let running = |ui: &Ui| {
        let sinks = ui.plugin.looking.lock().unwrap();
        sinks.iter().map(|sink| !sink.cancel.is_cancelled()).collect::<Vec<_>>()
    };
    assert_eq!(running(ui), [true]);
    hide(ui, false);
    assert_eq!(running(ui), [false]);
    ui.show();
    assert_eq!(running(ui), [false, true]);
    ui.keys("cmd-a backspace");
    ui.text("whale");
    assert_eq!(running(ui), [false, false]);
    asked(ui);
    // What it found goes with the search.
    hide(ui, true);
    let live = ui.host.live();
    assert!(live.is_empty(), "{live:?}");
    ui.show();
    assert!(asked(ui).is_empty());
}

pub fn show(ui: &mut Ui) {
    let scans = |ui: &Ui| ui.plugin.scans.load(Ordering::SeqCst);
    let before = scans(ui);
    ui.hide(true);
    ui.plugin.clock.store(60, Ordering::SeqCst);
    ui.show();
    assert_eq!(scans(ui), before);
    ui.keys("cmd-r");
    assert!(scans(ui) > before, "asking does");
    ui.plugin.clock.store(0, Ordering::SeqCst);
}

/// No item changes meanwhile, so no new list says what time it is.
pub fn ages(ui: &mut Ui) {
    for (text, hours) in [("", 2), ("kettle", 5)] {
        ui.text(text);
        ui.hide(false);
        ui.plugin.clock.store(hours * 3_600, Ordering::SeqCst);
        ui.show();
        let now = ui.with(|shell, _, cx| shell.list.read(cx).ask.now);
        assert_eq!(now, navgator_demo::NOW + hours * 3_600);
        assert_eq!(ui.query(), text);
    }
    ui.plugin.clock.store(0, Ordering::SeqCst);
    ui.hide(true);
    ui.show();
}

pub fn hidden_preview(ui: &mut Ui) {
    ui.text("moon-phase");
    ui.keys("down");
    // The next session starts at the top, where nobody looks yet.
    ui.keys("cmd-a backspace right down");
    take(&ui.plugin.previews);
    ui.with(|shell, window, cx| {
        shell.list.update(cx, |list, cx| list.command(Command::Down, cx));
        shell.dismiss(false, window, cx);
    });
    ui.settle();
    assert!(take(&ui.plugin.previews).is_empty(), "nobody sees it");
    ui.show();
    assert_eq!(take(&ui.plugin.previews), ["main"], "now it matters");
}

pub fn badge(ui: &mut Ui) {
    let id = id("acorn/lantern");
    // The repo itself is an hour younger than its last worktree.
    ui.host.opened(&id).expect("it saves");
    ui.settle();
    // The worktree that the row names, its age, and the time in the row.
    let row = |ui: &mut Ui| {
        ui.with(|shell, _, cx| {
            let list = shell.list.read(cx);
            let at = list.catalog.at(&id).expect("it is there");
            let mut rows = (0..list.lines.len()).filter_map(|line| list.row_at(line));
            let row = rows.find(|row| row.entry == at).expect("its row");
            let child = &list.catalog.entries[list.stands_for(row).expect("a worktree")].item;
            let age = navgator_panel::time::age(list.ask.now, child.recent().unwrap());
            (child.id.clone(), age, list.when(&list.catalog.entries[at], row))
        })
    };
    let (last, age, time) = row(ui);
    assert_eq!(age, time);
    // What the user hid is nothing that Enter opens.
    ui.host.mark(&last, |mark| mark.hidden = Some(true)).expect("it saves");
    ui.settle();
    assert_ne!(row(ui).0, last, "the next one shows");
}

pub fn footer(ui: &mut Ui) {
    let offered = |ui: &mut Ui| {
        let hints = ui.with(|shell, _, cx| shell.hinted(cx));
        hints.into_iter().map(|(command, _)| command).collect::<Vec<_>>()
    };
    assert!(offered(ui).contains(&Command::Actions));
    ui.text("zzqqxx");
    assert_eq!(offered(ui), [Command::Create], "the others have no item");
    ui.keys("escape ctrl-t");
    assert_eq!(offered(ui), [Command::Confirm, Command::Back]);
    ui.shot("footer-edit");
    let tidepool = id("acorn/tidepool");
    ui.text("harbor");
    ui.command(Command::Confirm);
    assert!(ui.tags(&tidepool).contains(&"harbor".to_string()), "the button saves");
    ui.keys("ctrl-t");
    ui.text("never");
    ui.command(Command::Back);
    assert!(!ui.tags(&tidepool).contains(&"never".to_string()), "and this one does not");
    assert!(ui.visible());
}

pub fn key_names(ui: &mut Ui) {
    // An own action has its name also when it is not for the selected item.
    ui.config(
        "\"cmd+u\" = \"polish\"\n\n[[actions]]\nid = \"polish\"\nlabel = \"Polish the brass\"\nwhen = \"zzqqxx\"\nrun = [\"polish\"]\n",
    );
    ui.keys("f1");
    assert_eq!(ui.above(), "keys");
    let keys = ui.with(|shell, _, cx| shell.listed_keys(cx));
    let place = |name: &str| {
        let (_, lines) = keys.iter().find(|(at, _)| *at == name).expect("a group");
        lines.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>()
    };
    let everywhere = place("Everywhere");
    for name in ["Run the tests", "Polish the brass"] {
        assert!(everywhere.contains(&name), "{everywhere:?}");
    }
    assert!(!everywhere.contains(&"test"));
    assert!(place("In the preview").len() > 5);
}

pub fn settings_cover(_: &mut Ui) {
    // On a wide screen the card leaves room, where the header of the preview
    // showed its buttons.
    let mut wide = Ui::open(crate::demo::CONFIG, size(px(1728.), px(900.)));
    let colors = |ui: &mut Ui| {
        let image = ui.image();
        let [x, y, width, height] = [1_640, 6, 80, 26].map(|side| side * image.width() / 1728);
        let area = image::imageops::crop_imm(&image, x, y, width, height).to_image();
        area.pixels().collect::<std::collections::HashSet<_>>().len()
    };
    assert!(colors(&mut wide) > 1, "the buttons are there");
    wide.keys("cmd-,");
    wide.shot("settings-cover");
    assert_eq!(colors(&mut wide), 1, "and the settings cover them");
}

/// Ask the app to quit. `true` when it did at once.
fn quits(ui: &mut Ui) -> bool {
    platform::has_quit();
    ui.request(Request::Quit);
    platform::has_quit()
}

pub fn quit(ui: &mut Ui) {
    assert!(quits(ui), "nothing to wait for");
    type End = fn(&mut Ui, Sink<Step>);
    let ends: [End; 2] = [
        |ui, sink| {
            sink.done(Err(Problem::new("Stopped")));
            ui.settle();
        },
        // It hears nothing, and does not keep the app.
        |ui, sink| {
            ui.wait(Duration::from_secs(5));
            ui.settle();
            drop(sink);
        },
    ];
    for end in ends {
        ui.again();
        let sink = ui.slow();
        assert!(!quits(ui), "it may be in the middle of a step");
        assert!(sink.cancel.is_cancelled(), "the run hears of it");
        end(ui, sink);
        assert!(platform::has_quit());
    }
    ui.again();
}

pub fn open_editor(ui: &mut Ui) {
    platform::stay_open(true);
    ui.keys("enter");
    assert_eq!(ui.above(), "progress", "the program still runs");
    // Its window comes and takes the keyboard.
    ui.with(|shell, window, cx| shell.blurred(window, cx));
    ui.settle();
    assert!(!ui.visible() && ui.above() == "nothing");
    assert!(quits(ui), "it goes on without the app");

    // Four at a time, and none of them ends.
    ui.again();
    ui.effects();
    ui.keys("cmd-shift-right cmd-up");
    ui.keys("shift-down shift-down shift-down shift-down shift-down enter");
    assert_eq!(ui.effects().len(), 4);
    ui.wait(Duration::from_secs(4));
    ui.settle();
    assert_eq!(ui.effects().len(), 2, "the others do not wait");
    platform::stay_open(false);
    ui.again();
}
