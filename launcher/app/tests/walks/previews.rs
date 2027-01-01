//! The preview pane, with real websites from a small server in here.

use super::{
    looks,
    Check::{self, Do, Site},
};
use crate::{world::server, Ui};
use navgator_core::{
    doc::{Block, Doc},
    host::layout::Level,
};
use navgator_panel::{
    components::Drop,
    context::Spot,
    preview::{rows::To, PreviewEvent, PreviewPane},
};
use objc2_foundation::{NSDate, NSRunLoop};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub const CHECKS: &[Check] = &[
    // spec: docs/specs/previews.md#8
    Site("rows lead somewhere, and a tree folds with the arrows", &[
        ("tab down down down down", "tabs^'*Overview README Code Picture Stranger' body='branch src'"),
        // A file leads nowhere.
        ("right down", "body='branch web'"),
        ("up left", "body='branch src' pane=preview"),
        // Nothing is left to fold.
        ("left", "pane=list"),
        ("to:lantern to:tidepool tab down", "body='row moon-phase'"),
        ("down enter", "body='row #12 Show the moon' did='open https://github.com/acorn/tidepool/pull/12'"),
        // The row in the middle leads nowhere, so the next one is the action.
        ("down enter", "ran='worktree tidepool'"),
        ("show: to:lantern to:tidepool tab down enter", "on=moon-phase"),
    ]),
    Site("a long text scrolls to its end", &[
        ("tab tab:Code cmd-down", "ended=yes"),
        ("cmd-up pagedown", "ended=no"),
    ]),
    Site("a failure offers another try, and a slow one waits", &[
        ("trouble:'No issues' tab tab:Broken", "tabs~*Broken?"),
        ("trouble: cmd-shift-r", "tabs!?"),
        // It may become a website, so Enter does nothing yet.
        ("tab:Slow enter", "tabs~*Slow~ did= ran="),
        ("answer:", "tabs~*Slow tabs!~"),
    ]),
    // spec: docs/specs/previews.md#2,12
    Site("a site comes to the front, and takes the keyboard after Enter", &[
        ("", "tabs!Website"),
        ("site: to:lantern to:tidepool until:tabs^*Website tab shot:live", "pane=preview typing=no"),
        ("right", "tab=Overview"),
        ("left down enter", "typing=yes"),
        ("escape", "typing=no pane=preview"),
        ("enter cmd-shift-]", "tab=Overview"),
        ("down", "body='row moon-phase'"),
        // The panel hides: nothing of the page may stay on the screen.
        ("cmd-shift-[", "paints='yes, no'"),
        ("hide:", "paints='no, no'"),
    ]),
    Site("a site leaves a choice alone, and a page that is missing is no news", &[
        ("site: to:lantern to:tidepool tab:README until:tabs~Website!", "tab=README"),
        ("remember:off site:/missing to:lantern to:tidepool until:tabs~Website until:tabs!~", "tab=Overview"),
    ]),
    // spec: docs/specs/strangers.md#1
    Site("a stranger waits for a yes, which holds in both rows", &[
        ("stranger: tab tab:Stranger", "body^asks paints='no, no'"),
        // The first yes asks the plugin, which names a site that nobody saw yet.
        ("enter", "body^'asks http://127.0.0.1'"),
        ("enter until:paints^yes", "body!asks"),
        ("cmd-d until:paints~', yes'", ""),
        // It must not play on where nobody sees it.
        ("cmd-d", "paints~', no'"),
        // The answer holds until the user clears the data.
        ("to:lantern to:tidepool tab tab:Stranger until:paints^yes", ""),
        // That signs the user out everywhere, so in the settings one press only
        // asks. This comes first: each row says that it is done, and the second
        // one can be late.
        ("cmd-, 'website data' down enter pump:1000", "toast!fresh about:app.sites~'cannot be undone'"),
        ("enter until:toast~fresh escape escape to:tidepool tab tab:Stranger", "body^asks"),
        ("enter until:paints^yes", ""),
        ("escape to:'>clear web' enter until:body^asks tab tab:Stranger", "body^asks"),
    ]),
    // Walking past an item must not reach its server.
    Site("a server waits until the user looks", &[
        // Nothing else says anything about it, so it is the only tab.
        ("config:'[preview]\noff = [\"demo/about\"]' to:kettle", "asked=0 tabs=*Servers body=look"),
        // A panel that comes back is no look either.
        ("hide: show:", "asked=0"),
        ("cmd-2", "asked=1 tabs=*Servers~"),
        // Hiding stops it, and it goes on by itself.
        ("hide: show:", "asked=2 tabs=*Servers~"),
        // The next visit is a new one, and choosing the tab is enough.
        ("to:tidepool to:kettle", "asked=2 body=look"),
        ("cmd-shift-]", "asked=3"),
        ("answer:'One server'", "body='2 pieces'"),
        // What it said the last time shows, and nobody asks again.
        ("to:tidepool to:kettle", "asked=2 body=look"),
    ]),
    // spec: docs/specs/previews.md#4
    Site("previews have two rows", &[
        ("", "below="),
        // Below the three levels: Overview, README.
        ("cmd-p down down down down alt-up", "tabs^'README *Overview ' preview.top^'[\"looks/readme\",\"looks/all\"'"),
        // Past the end of the upper row is the lower one.
        ("alt-down alt-down alt-down alt-down alt-down alt-down alt-down alt-down alt-down", ""),
        ("shot:arrange", "below=*README preview.bottom='[\"looks/readme\"]' tabs!README"),
        // Both rows show, and the arrows go through them as one path.
        ("cmd-p cmd-1 right", "pane=preview"),
        ("right right right right right right wait:0 right shot:two-rows right", "pane=below"),
        ("left", "pane=preview"),
        // Tab visits each pane once, and the wide preview shows both rows.
        ("tab", "pane=below"),
        ("tab", "pane=list"),
        ("shift-tab cmd-shift-enter", "pane=below"),
        // Its tab has a menu, and going up leaves no empty row.
        ("cmd-shift-enter shift-f10 shot:tab-menu 'upper' enter", "below= pane=preview tabs~README"),
        // An item without such a preview has one row.
        ("config:'[preview]\nbottom = [\"looks/readme\"]'", "below=*README"),
        ("to:lantern", "below="),
    ]),
    // spec: docs/specs/previews.md#4
    Do("a tab can be dragged with the mouse", drag_a_tab),
    // spec: docs/specs/previews.md#5
    Do("a change holds for one, for some or for all", levels),
    // spec: docs/specs/previews.md#6
    Site("a pinned preview stays, and commands are for the one with the keyboard", &[
        ("right right cmd-d", "pane=list below~*README"),
        ("to:lantern shot:pinned", "below~*README items='lantern, tidepool'"),
        ("cmd-shift-c", "did='copy /code/acorn/lantern/dark-paper'"),
        ("shift-tab cmd-shift-c", "pane=below target=tidepool did~tidepool"),
        // News about it counts at once, not after the next move.
        ("ctrl-t 'fresh' enter", "tags:acorn/tidepool~fresh"),
        ("cmd-1 cmd-d", "below="),
    ]),
    // spec: docs/specs/previews.md#13
    Site("numbers go to tabs, and an item comes back with its tab", &[
        ("config:'[preview]\nbottom = [\"looks/readme\", \"looks/code\"]' alt-2", "tab=Picture"),
        // The lower row goes on counting.
        ("alt-8", "below='README *Code' pane=list"),
        ("alt-9 hold:alt shot:numbers hold:", "tab=Picture"),
        ("config: alt-3", "tab=Code"),
        ("to:lantern to:tidepool", "tab=Code"),
        ("remember:off to:lantern to:tidepool", "tab=Overview"),
    ]),
    Site("the menu of a tab and of a row are for what is under it", &[
        ("right right shift-f10 'hide' enter", "preview.off='[\"looks/readme\"]' tabs!README"),
        ("cmd-1 right tab:Overview down down shift-f10 'address' enter", "did='copy https://github.com/acorn/tidepool/pull/12'"),
    ]),
    Do("the menu of a tab is for that tab", tab_menus),
    Site("a refresh leaves the user in a site", &[
        ("site: to:lantern to:tidepool tab:README until:tabs~Website! tab tab:Website", ""),
        ("until:paints^yes enter", "typing=yes"),
        ("config:'[look]\ndensity = \"roomy\"'", "tab=Website typing=yes"),
        ("do:reload-preview", "tab=Website typing=yes"),
        // Once it is really gone, so is the tab.
        ("site:gone escape cmd-shift-r", "tabs!Website"),
    ]),
    Site("all previews can be in the lower row", &[
        ("config:'[preview]\nbottom = [\"looks/all\", \"looks/readme\", \"looks/code\", \"looks/picture\", \"looks/stranger\", \"looks/fail\", \"looks/wait\", \"demo/about\"]' shot:all-below", "tabs="),
        // Nothing is up there.
        ("right", "pane=below"),
        ("left", "pane=list"),
        ("cmd-d", "tabs~Overview below~*Overview"),
    ]),
    // spec: docs/specs/previews.md#11
    Site("the plus tab turns previews on and off, and makes one", &[
        ("do:add-preview down down down down enter", "tabs!README preview.off='[\"looks/readme\"]'"),
        ("enter", "tabs~README"),
        // The last row asks for a program.
        ("up up up up up enter tab 'Log' tab 'git log {name}'", "result='git log tidepool'"),
        ("enter", "previews.0.run='[\"git\",\"log\",\"{name}\"]' tabs~Log"),
    ]),
];

impl Ui {
    /// Let WebKit work too, which has a clock of its own, until this holds.
    pub fn until(&mut self, wish: &str) {
        let start = Instant::now();
        while let Some(wrong) = self.misses(wish) {
            assert!(start.elapsed() < Duration::from_secs(60), "{wrong}");
            self.pump(Duration::from_millis(5));
        }
    }

    pub fn pump(&mut self, time: Duration) {
        let start = Instant::now();
        while start.elapsed() < time {
            let soon = NSDate::dateWithTimeIntervalSinceNow(0.005);
            NSRunLoop::currentRunLoop().runUntilDate(&soon);
            self.cx.run_until_parked();
        }
    }
}

/// Change one of the two rows.
fn change(
    ui: &mut Ui,
    lower: bool,
    change: impl FnOnce(&mut PreviewPane, &mut gpui::Context<PreviewPane>),
) {
    ui.shell(|shell, _, cx| {
        let row = if lower { &shell.below } else { &shell.preview };
        row.clone().update(cx, change);
    });
}

fn drag_a_tab(_: &mut Ui) {
    let drag = |ui: &mut Ui, from: usize, to: usize| {
        let way = ui.with(|shell, _, cx| {
            let row = shell.preview.read(cx);
            [from, to, to].map(|at| row.tab_place(at).expect("a tab"))
        });
        ui.drag(&way, |_| {});
    };
    let mut ui = looks("");
    // To the right, a tab lands behind the one below the pointer.
    drag(&mut ui, 0, 2);
    ui.walk(&[("", "tabs^'README Code *Overview '")]);
    drag(&mut ui, 2, 1);
    ui.walk(&[("", "tabs^'README *Overview Code '")]);
    // Beside a site that came to the front by itself, too.
    let mut ui = looks("");
    ui.keys("site: to:lantern to:tidepool until:tabs^'*Website '");
    for (key, wanted) in
        [("readme", "README *Website Overview "), ("site", "*Website README Overview ")]
    {
        change(&mut ui, false, |row, cx| row.dropped(&format!("looks/{key}"), Drop::Before(0), cx));
        assert!(ui.tell("tabs").starts_with(wanted), "{}", ui.tell("tabs"));
    }
    // To the lower row.
    let mut ui = Ui::open(crate::Kind::Demo, crate::world::CONFIG, crate::PAGE);
    ui.walk(&[("cmd-shift-right down", "tabs='*About Log' below=")]);
    let log = ui.with(|shell, _, cx| shell.preview.read(cx).tab_place(1)).expect("it is drawn");
    let step = |at: f32| gpui::point(gpui::px(860.), log.y + (gpui::px(700.) - log.y) * (at / 8.));
    let way = std::iter::once(log).chain((1..=8_u8).map(|at| step(f32::from(at))));
    ui.drag(&way.collect::<Vec<_>>(), |ui| ui.keys("shot:07-drag"));
    ui.walk(&[("", "tabs=*About below=*Log preview.bottom='[\"hands/log\"]' toast~'moved for'")]);
}

fn levels(_: &mut Ui) {
    let mut ui = looks("");
    let item =
        |ui: &mut Ui| ui.with(|shell, _, cx| shell.preview.read(cx).item.clone()).expect("one");
    let tidepool = item(&mut ui);
    let level = |ui: &Ui| ui.host.layout(&tidepool).0;
    let drop = |ui: &mut Ui, key: &str| {
        change(ui, false, |row, cx| row.dropped(key, Drop::Before(0), cx));
    };
    let for_level = |ui: &mut Ui, level: &Level, name: &str| {
        ui.shell(|shell, _, cx| shell.move_for(level, name, cx));
    };
    drop(&mut ui, "looks/readme");
    assert_eq!(level(&ui), Level::All, "as before");
    ui.walk(&[("shot:level", "tabs^'README ' toast~'moved for'")]);
    // Only for this one: the others go back.
    let [_, (like, name), _] = ui.host.levels(&tidepool);
    for_level(&mut ui, &Level::Item, "");
    assert_eq!(level(&ui), Level::Item);
    ui.walk(&[("", "preview.top= tabs^'README '")]);
    // The next one starts there, and goes wider.
    drop(&mut ui, "looks/code");
    assert_eq!(level(&ui), Level::Item);
    for_level(&mut ui, &like, &name);
    assert_eq!(level(&ui), like);
    ui.walk(&[
        ("", "tabs^'Code README ' preview.layouts.0.when~: preview.layouts.1="),
        // The page behind the + says it too. The third row is for all items.
        ("cmd-p down down enter", "tabs~'Overview README Code'"),
    ]);
    assert_eq!(level(&ui), Level::All);
    // A message about a move ends with the next change, and both rows of one
    // item change at once.
    let shift = |ui: &mut Ui, lower: bool, to: To| {
        change(ui, lower, |row, cx| row.shift_tab("looks/readme", &to, true, cx));
    };
    shift(&mut ui, false, To::First { below: false });
    ui.walk(&[("", "toast='README moved for'")]);
    for_level(&mut ui, &Level::Item, "");
    shift(&mut ui, false, To::Last { below: true });
    ui.walk(&[("", "below=*README tabs!README")]);
    shift(&mut ui, true, To::Last { below: false });
    ui.walk(&[("", "below= tabs~README")]);
}

fn tab_menus(_: &mut Ui) {
    let mut ui = looks("");
    // The right button on a tab.
    let menu = |ui: &mut Ui, lower: bool, key: &str| {
        let spot = Spot::Tab { below: lower, key: key.to_string() };
        let place = gpui::point(gpui::px(700.), gpui::px(40.));
        change(ui, lower, |_, cx| cx.emit(PreviewEvent::Menu(spot, place)));
    };
    menu(&mut ui, false, "looks/code");
    ui.walk(&[("'keep' enter", "below~*Code")]);
    // With another item selected, its row is still about the pinned one.
    let item = ui.with(|shell, _, _| shell.target.clone()).expect("tidepool");
    let item = ui
        .host
        .catalog()
        .get(&navgator_demo::id("acorn/tidepool"))
        .map_or(item, |one| Arc::new(one.item.clone()));
    let own = ui.host.layout(&item).1;
    ui.host.use_level("Rows", &item, &Level::Item, Some(&own)).expect("it saves");
    ui.keys("to:lantern");
    menu(&mut ui, true, "looks/readme");
    ui.walk(&[("'hide' enter", "below!README preview.off=[]")]);
    assert_eq!(ui.host.layout(&item).1.off, ["looks/readme"]);
    menu(&mut ui, true, "looks/code");
    ui.walk(&[("'let it' enter", "below="), ("to:tidepool", "")]);
    // Another item came into the preview while the menu was open.
    menu(&mut ui, false, "looks/code");
    ui.walk(&[
        ("mark-hidden:acorn/tidepool search:", "items!tidepool"),
        ("k e e p enter", "below="),
    ]);
}

/// Let the slow preview have its answer.
pub fn answer(ui: &mut Ui, text: &str) {
    let sink = ui.hands.lock().loading.pop().expect("it waits");
    if !text.is_empty() {
        sink.put(Doc::of([Block::note(text)]));
    }
    sink.done(Ok(()));
}

pub fn serve(ui: &mut Ui, path: &str) {
    let site = (path != "gone").then(|| format!("{}{path}", server()));
    ui.hands.lock().site = site;
}
