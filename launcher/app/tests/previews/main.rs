//! Checks of the preview pane in an offscreen window, with real websites from a
//! small server in here. No test can show a window.
//!
//! `NAVGATOR_PREVIEWS=<folder>` writes pictures instead: every kind of block, in
//! each theme, light and dark, at each density.

mod plugin;

use gpui::{px, size, AnyWindowHandle, Entity, Focusable, MouseButton, VisualTestAppContext};
use navgator_core::{
    command::Command,
    config::{PreviewSettings, FILE},
    doc::{Block, Doc},
    host::{layout::Level, Host},
    item::Item,
    plugin::Effect,
    world::Place,
};
use navgator_demo::{Demo, Memory};
use navgator_panel::{
    components::Drop,
    context::Spot,
    platform::{self, pictures},
    preview::{rows::To, PreviewEvent, PreviewPane},
    shell::{Overlay, PaneId, Shell},
};
use objc2_foundation::{NSDate, NSRunLoop};
use plugin::{Handle, Looks};
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

const SOURCES: &str = "[[sources]]\nplugin = \"demo\"\n";
const SHOT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="640" height="240" viewBox="0 0 640 240"><rect width="640" height="240" fill="#0b4f6c"/><path d="M0 150 Q80 90 160 150 T320 150 T480 150 T640 150 V240 H0Z" fill="#20bf9f"/><circle cx="520" cy="60" r="28" fill="#fbe5a2"/></svg>"##;

struct Ui {
    cx: VisualTestAppContext,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    host: Arc<Host>,
    handle: Handle,
}

impl Ui {
    fn open(look: &str, folder: &Path, handle: Handle) -> Self {
        let picture = folder.join("shot.svg");
        std::fs::write(&picture, SHOT).expect("writable");
        *handle.picture.lock().unwrap() = picture.to_string_lossy().into_owned();
        let config = format!("{look}{SOURCES}");
        let world = Arc::new(Memory::new(|job| job()).of(&navgator_product::PRODUCT).with(
            Place::Config,
            FILE,
            &config,
        ));
        let host = Host::start(
            Arc::clone(&world) as _,
            vec![Arc::new(Demo::default()), Arc::new(Looks(handle.clone()))],
        );
        let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
        let settings = host.config();
        cx.update(|cx| {
            navgator_panel::init(&settings, cx);
            pictures::install(world, folder, cx);
        });
        let on = Arc::clone(&host);
        let window = cx
            .open_offscreen_window(size(px(1280.), px(800.)), |window, cx| {
                navgator_panel::open(on, window, cx)
            })
            .expect("the offscreen window opens");
        let shell = window.read_with(&cx, |root, _| navgator_panel::shell(root));
        let shell = shell.expect("the window is open");
        let mut ui = Self { cx, window: window.into(), shell, host, handle };
        ui.show();
        ui.text("tidepool");
        ui
    }

    fn with<R>(
        &mut self,
        work: impl FnOnce(&mut Shell, &mut gpui::Window, &mut gpui::Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                shell.update(cx, |shell, cx| work(shell, window, cx))
            })
            .expect("the window is open")
    }

    fn pane<R>(&mut self, look: impl FnOnce(&PreviewPane, &gpui::App) -> R) -> R {
        self.with(|shell, _, cx| look(shell.preview.read(cx), cx))
    }

    fn settle(&mut self) {
        for _ in 0..6 {
            self.cx.advance_clock(Duration::from_millis(100));
            self.cx.run_until_parked();
        }
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(self.window, keys);
        self.settle();
    }

    fn text(&mut self, text: &str) {
        self.cx.simulate_input(self.window, text);
        self.settle();
    }

    fn run(&mut self, command: Command) {
        self.with(|shell, window, cx| shell.command(command, window, cx));
        self.settle();
    }

    /// The tabs as the user sees them: `*` is selected, `!` has news.
    fn tabs(&mut self) -> String {
        self.pane(|pane, cx| pane.describe_tabs(cx))
    }

    /// Those of the lower row.
    fn below(&mut self) -> String {
        self.with(|shell, _, cx| shell.below.read(cx).describe_tabs(cx))
    }

    #[track_caller]
    fn has(&mut self, tab: &str) {
        let tabs = self.tabs();
        assert!(tabs.contains(tab), "{tab} in {tabs}");
    }

    #[track_caller]
    fn lacks(&mut self, tab: &str) {
        let tabs = self.tabs();
        assert!(!tabs.contains(tab), "no {tab} in {tabs}");
    }

    #[track_caller]
    fn starts(&mut self, first: &str) {
        let tabs = self.tabs();
        assert!(tabs.starts_with(first), "{first} first in {tabs}");
    }

    /// Go on to a tab with the key for the next one.
    fn tab(&mut self, name: &str) {
        let wanted = format!("*{name}");
        for _ in 0..12 {
            let tabs = self.tabs();
            if tabs.split(' ').any(|tab| tab.trim_end_matches(['!', '~', '?']) == wanted) {
                return;
            }
            self.keys("cmd-shift-]");
        }
        panic!("no tab {name} in {}", self.tabs());
    }

    /// Select another item.
    fn to(&mut self, name: &str) {
        self.keys("cmd-1 cmd-a backspace");
        self.text(name);
    }

    /// Go away from the item and come back.
    fn again(&mut self) {
        self.hide(true);
        self.show();
        self.text("lantern");
        self.keys("cmd-a backspace");
        self.text("tidepool");
    }

    fn hide(&mut self, over: bool) {
        self.with(|shell, window, cx| {
            shell.overlay = None;
            shell.dismiss(over, window, cx);
        });
        self.settle();
    }

    fn show(&mut self) {
        self.with(|shell, window, cx| shell.show(window, cx));
        self.settle();
    }

    /// Write the `[preview]` of the config.
    fn config(&mut self, preview: &str) {
        let text = format!("{SOURCES}[preview]\n{preview}\n");
        self.host.write_config(&text).expect("valid");
        self.settle();
    }

    fn saved(&self) -> PreviewSettings {
        self.host.config().preview.clone()
    }

    fn focus(&mut self) -> PaneId {
        self.with(|shell, _, _| shell.pane)
    }

    fn item(&mut self) -> Arc<Item> {
        self.pane(|pane, _| pane.item.clone()).expect("an item")
    }

    fn toast(&mut self) -> String {
        self.with(|shell, _, _| {
            shell.toast.as_ref().map(|toast| toast.text.clone()).unwrap_or_default()
        })
    }

    /// Change one of the two rows.
    fn change(
        &mut self,
        lower: bool,
        change: impl FnOnce(&mut PreviewPane, &mut gpui::Context<PreviewPane>),
    ) {
        self.with(|shell, _, cx| {
            let row = if lower { &shell.below } else { &shell.preview };
            row.clone().update(cx, change);
        });
        self.settle();
    }

    /// Drop a tab on the upper row.
    fn drop(&mut self, key: &str, on: Drop) {
        self.change(false, |row, cx| row.dropped(key, on, cx));
    }

    fn move_for(&mut self, level: &Level, name: &str) {
        self.with(|shell, _, cx| shell.move_for(level, name, cx));
        self.settle();
    }

    /// Press the right button on a tab.
    fn menu_of(&mut self, lower: bool, key: &str) {
        let spot = Spot::Tab { below: lower, key: key.to_string() };
        let place = gpui::point(px(700.), px(40.));
        self.change(lower, |_, cx| cx.emit(PreviewEvent::Menu(spot, place)));
    }

    fn paints_page(&mut self) -> bool {
        self.pane(|pane, cx| pane.paints_page(cx))
    }

    fn is_in_page(&mut self) -> bool {
        self.pane(|pane, cx| pane.has_page_focus(cx))
    }

    /// What the plugin was asked to run.
    fn ran(&self) -> Vec<String> {
        self.handle.ran.lock().unwrap().clone()
    }

    /// The website of the item, from a server of its own.
    fn serve(&self) -> String {
        let url = server();
        *self.handle.site.lock().unwrap() = Some(url.clone());
        url
    }

    fn body(&mut self) -> String {
        self.pane(|pane, _| pane.describe_body())
    }

    /// Let WebKit work too, which has a clock of its own.
    fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "no {what}: {} | {}",
                self.tabs(),
                self.body()
            );
            let soon = NSDate::dateWithTimeIntervalSinceNow(0.005);
            NSRunLoop::currentRunLoop().runUntilDate(&soon);
            self.cx.run_until_parked();
        }
    }

    fn shot(&mut self, name: &str) {
        if let Some(folder) = std::env::var_os("NAVGATOR_SHOTS") {
            self.picture(Path::new(&folder), name);
        }
    }

    fn picture(&mut self, folder: &Path, name: &str) {
        self.cx.run_until_parked();
        let image = self.cx.capture_screenshot(self.window).expect("it draws");
        image.save(folder.join(format!("{name}.png"))).expect("writable");
    }
}

fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut bytes = [0; 4096];
            let read = stream.read(&mut bytes).unwrap_or(0);
            let text = String::from_utf8_lossy(&bytes[..read]).into_owned();
            let missing = text.starts_with("GET /missing");
            let status = if missing { "404 Not Found" } else { "200 OK" };
            let body = "<title>tides</title><h1>Tides</h1><input autofocus>";
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

fn rows_lead_somewhere(ui: &mut Ui) {
    ui.starts("*Overview README Code Picture Stranger");
    ui.keys("tab down down");
    assert_eq!(ui.body(), "row #12 Show the moon");
    platform::performed();
    ui.keys("enter");
    assert_eq!(platform::performed(), [Effect::OpenUrl(plugin::PAGE.to_string())]);
    // The row in the middle leads nowhere, so the next one is the action.
    ui.keys("down enter");
    assert_eq!(ui.ran(), ["worktree tidepool"]);
}

fn a_tree_folds_with_the_arrows(ui: &mut Ui) {
    ui.keys("tab down down down down");
    assert_eq!(ui.body(), "branch src");
    ui.keys("right down");
    assert_eq!(ui.body(), "branch web", "a file leads nowhere");
    ui.keys("up left");
    assert_eq!(ui.body(), "branch src");
    assert_eq!(ui.focus(), PaneId::Preview);
    ui.keys("left");
    assert_eq!(ui.focus(), PaneId::List, "nothing is left to fold");
}

fn a_long_text_scrolls_to_its_end(ui: &mut Ui) {
    ui.keys("tab");
    ui.tab("Code");
    let start = Instant::now();
    ui.keys("cmd-down");
    assert!(ui.pane(|pane, _| pane.is_at_end()));
    ui.keys("cmd-up pagedown");
    assert!(!ui.pane(|pane, _| pane.is_at_end()));
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}

fn a_failure_offers_another_try(ui: &mut Ui) {
    *ui.handle.fails.lock().unwrap() = true;
    ui.keys("tab");
    ui.tab("Broken");
    ui.has("*Broken?");
    *ui.handle.fails.lock().unwrap() = false;
    ui.keys("cmd-shift-r");
    ui.lacks("?");
    ui.tab("Slow");
    ui.has("*Slow~");
    platform::performed();
    ui.keys("enter");
    assert!(platform::performed().is_empty(), "it may become a website");
    assert!(ui.ran().is_empty());
    ui.handle.answer(None);
    ui.settle();
    ui.has("*Slow");
    ui.lacks("~");
}

fn a_site_comes_to_the_front_when_it_is_there(ui: &mut Ui) {
    // It was not there, so there was no tab.
    ui.lacks("Website");
    ui.serve();
    ui.keys("cmd-shift-r");
    // The reload was for the first tab. The next look at the item finds it.
    ui.again();
    ui.until("site", |ui| ui.tabs().starts_with("*Website "));
    ui.keys("tab");
    ui.shot("live");
    assert!(ui.with(|shell, window, cx| {
        let pane = shell.preview.read(cx);
        pane.focus_handle(cx).is_focused(window) && pane.takes_keys(window, cx)
    }));
    assert!(!ui.is_in_page(), "the arrows still go over the tabs");
    ui.keys("right");
    ui.has("*Overview");
    ui.keys("left down enter");
    assert!(ui.is_in_page(), "Enter gives the page the keyboard");
    ui.keys("escape");
    assert!(!ui.is_in_page(), "Esc takes it back");
    assert_eq!(ui.focus(), PaneId::Preview);
    ui.keys("enter cmd-shift-]");
    ui.has("*Overview");
    ui.keys("down");
    assert_eq!(ui.body(), "row moon-phase", "the pane has the keyboard back");
    // The panel hides: nothing of the page may stay on the screen.
    ui.keys("cmd-shift-[");
    assert!(ui.paints_page());
    ui.with(|shell, window, cx| shell.dismiss(false, window, cx));
    ui.cx.run_until_parked();
    assert!(!ui.paints_page());
}

fn a_site_does_not_take_the_place_of_a_choice(ui: &mut Ui) {
    let url = ui.serve();
    ui.again();
    ui.tab("README");
    ui.until("news", |ui| ui.tabs().contains("Website!"));
    ui.has("*README");
    // Without the choice from before, only news could move the tabs.
    ui.config("remember = \"off\"");
    // A page that is missing is no news.
    *ui.handle.site.lock().unwrap() = Some(format!("{url}/missing"));
    ui.again();
    ui.until("answer", |ui| ui.tabs().contains("Website") && !ui.tabs().contains('~'));
    ui.starts("*Overview");
}

fn a_stranger_waits_for_a_yes(ui: &mut Ui) {
    let url = server();
    *ui.handle.stranger.lock().unwrap() = Some(url.clone());
    let look = |ui: &mut Ui| {
        ui.keys("tab");
        ui.tab("Stranger");
    };
    ui.again();
    look(ui);
    assert!(ui.body().starts_with("asks"), "{}", ui.body());
    // The first yes asks the plugin, which names a site that nobody saw yet.
    ui.keys("enter");
    assert_eq!(ui.body(), format!("asks {url}"));
    ui.keys("enter");
    ui.until("page", Ui::paints_page);
    // The answer holds until the user clears the data.
    ui.again();
    look(ui);
    ui.until("page", Ui::paints_page);
    ui.keys("escape");
    ui.to(">clear web");
    ui.keys("enter");
    ui.until("message", |ui| ui.toast().contains("fresh"));
    ui.text("tidepool");
    look(ui);
    assert!(ui.body().starts_with("asks"), "{}", ui.body());
}

/// It signs the user out everywhere, so one press only asks.
fn the_settings_ask_before_they_clear_websites(ui: &mut Ui) {
    let said = |ui: &mut Ui| {
        ui.with(|shell, _, _| {
            shell.toast.as_ref().is_some_and(|toast| toast.text.contains("fresh"))
        })
    };
    ui.keys("cmd-,");
    ui.text("website data");
    // The first one is the shortcut for it.
    ui.keys("down enter");
    // As long as the clearing would take.
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) {
        assert!(!said(ui), "it only asks");
        let soon = NSDate::dateWithTimeIntervalSinceNow(0.02);
        NSRunLoop::currentRunLoop().runUntilDate(&soon);
        ui.cx.run_until_parked();
    }
    ui.keys("enter");
    ui.until("message", said);
}

fn the_plus_tab_turns_previews_on_and_off(ui: &mut Ui) {
    ui.run(Command::AddPreview);
    ui.keys("down down down down enter");
    ui.lacks("README");
    assert_eq!(ui.saved().off, ["looks/readme"]);
    ui.keys("enter");
    ui.has("README");
    // The last row asks for a program.
    ui.keys("up up up up up enter tab");
    ui.text("Log");
    ui.keys("tab");
    ui.text("git log {name}");
    let form = ui.with(|shell, _, _| match &shell.overlay {
        Some(Overlay::Form(form)) => form.outlook.result.clone(),
        _ => "no form".to_string(),
    });
    assert_eq!(form, "git log tidepool");
    ui.keys("enter");
    let own = ui.host.config().previews.clone();
    assert_eq!(own.len(), 1, "{:?}", ui.toast());
    assert_eq!(own[0].run, ["git", "log", "{name}"]);
    ui.has("Log");
}

fn previews_have_two_rows(ui: &mut Ui) {
    assert_eq!(ui.below(), "", "one row until the user wants two");
    // Below the three levels: Overview, README.
    ui.keys("cmd-p down down down down alt-up");
    ui.starts("README *Overview ");
    assert_eq!(ui.saved().top[..2], ["looks/readme", "looks/all"]);
    // Past the end of the upper row is the lower one.
    for _ in 0..13 {
        ui.keys("alt-down");
    }
    assert_eq!(ui.below(), "*README");
    assert_eq!(ui.saved().bottom, ["looks/readme"]);
    ui.lacks("README");
    ui.shot("arrange");
    // Both rows show, and the arrows go through them as one path.
    ui.keys("cmd-p cmd-1 right");
    assert_eq!(ui.focus(), PaneId::Preview);
    for _ in 1..ui.tabs().split(' ').count() {
        ui.keys("right");
    }
    // Then Tab visits each pane once, and the wide preview shows both rows.
    for (step, (key, pane)) in [
        ("", PaneId::Preview),
        ("right", PaneId::Below),
        ("right", PaneId::Below),
        ("left", PaneId::Preview),
        ("tab", PaneId::Below),
        ("tab", PaneId::List),
        ("shift-tab", PaneId::Below),
        ("cmd-shift-enter", PaneId::Below),
    ]
    .into_iter()
    .enumerate()
    {
        if !key.is_empty() {
            ui.keys(key);
        }
        assert_eq!(ui.focus(), pane, "{key} in step {step}");
        if step == 1 {
            ui.shot("two-rows");
        }
    }
    ui.keys("cmd-shift-enter");
    // Its tab has a menu, and going up leaves no empty row.
    ui.keys("shift-f10");
    ui.shot("tab-menu");
    ui.text("upper");
    ui.keys("enter");
    assert_eq!(ui.below(), "");
    assert_eq!(ui.focus(), PaneId::Preview, "nobody is left without the keyboard");
    ui.has("README");
    // An item without such a preview has one row.
    ui.config("bottom = [\"looks/readme\"]");
    assert_eq!(ui.below(), "*README");
    ui.to("lantern");
    assert_eq!(ui.below(), "");
}

fn a_change_holds_for_one_for_some_or_for_all(ui: &mut Ui) {
    let tidepool = ui.item();
    let level = |ui: &Ui| ui.host.layout(&tidepool).0;
    ui.drop("looks/readme", Drop::Before(0));
    ui.starts("README ");
    assert_eq!(level(ui), Level::All, "as before");
    ui.shot("level");
    // Only for this one: the others go back.
    let [_, (like, name), _] = ui.host.levels(&tidepool);
    ui.move_for(&Level::Item, "");
    assert_eq!(level(ui), Level::Item);
    assert!(ui.saved().top.is_empty());
    ui.starts("README ");
    // The next one starts there, and goes wider.
    ui.drop("looks/code", Drop::Before(0));
    assert_eq!(level(ui), Level::Item);
    ui.move_for(&like, &name);
    assert_eq!(level(ui), like);
    ui.starts("Code README ");
    assert_eq!(ui.saved().layouts.len(), 1);
    // The page behind the + says it too. The third row is for all items.
    ui.keys("cmd-p down down enter");
    assert_eq!(level(ui), Level::All);
    ui.has("Overview README Code");
}

fn a_pinned_preview_stays(ui: &mut Ui) {
    ui.keys("right right cmd-d");
    assert_eq!(ui.focus(), PaneId::List, "the user goes on in the list");
    assert!(ui.below().contains("*README"), "{}", ui.below());
    ui.to("lantern");
    assert!(ui.below().contains("*README"), "{}", ui.below());
    let names = ui.with(|shell, _, cx| {
        [&shell.preview, &shell.below].map(|pane| pane.read(cx).item.clone().expect("one"))
    });
    assert_eq!(names.map(|item| item.name.clone()), ["lantern", "tidepool"]);
    ui.shot("pinned");
    ui.keys("cmd-d");
    assert_eq!(ui.below(), "");
}

fn numbers_go_to_tabs(ui: &mut Ui) {
    ui.config("bottom = [\"looks/readme\", \"looks/code\"]");
    let upper = ui.tabs().split(' ').count();
    ui.keys("alt-2");
    ui.has("*Picture");
    ui.keys(&format!("alt-{}", upper + 2));
    assert_eq!(ui.below(), "README *Code", "the lower row goes on counting");
    assert_eq!(ui.focus(), PaneId::List, "the keyboard stays");
    ui.keys("alt-9");
    let place = |ui: &mut Ui| ui.pane(|pane, _| pane.tab_place(3));
    let before = place(ui);
    let (modifiers, capslock) = (gpui::Modifiers::alt(), gpui::Capslock::default());
    ui.cx.simulate_event(ui.window, gpui::ModifiersChangedEvent { modifiers, capslock });
    ui.settle();
    ui.shot("numbers");
    assert_eq!(place(ui), before, "the tabs stay where they are");
}

fn an_item_comes_back_with_its_tab(ui: &mut Ui) {
    ui.keys("alt-3");
    ui.has("*Code");
    ui.to("lantern");
    ui.to("tidepool");
    ui.has("*Code");
    ui.config("remember = \"off\"");
    ui.to("lantern");
    ui.to("tidepool");
    ui.starts("*Overview");
    let bad = format!("{SOURCES}[preview]\nremember = \"soon\"\n");
    assert!(ui.host.write_config(&bad).is_err());
}

fn a_tab_can_be_hidden_from_its_menu(ui: &mut Ui) {
    ui.keys("right right shift-f10");
    ui.text("hide");
    ui.keys("enter");
    assert_eq!(ui.saved().off, ["looks/readme"]);
    ui.lacks("README");
    // A row of a preview has a menu of its own.
    ui.keys("cmd-1 right");
    ui.tab("Overview");
    ui.keys("down down shift-f10");
    platform::performed();
    ui.text("address");
    ui.keys("enter");
    assert_eq!(platform::performed(), [Effect::Copy(plugin::PAGE.to_string())]);
}

fn a_refresh_leaves_the_user_in_a_site(ui: &mut Ui) {
    ui.serve();
    ui.again();
    ui.tab("README");
    ui.until("site", |ui| ui.tabs().contains("Website!"));
    ui.keys("tab");
    ui.tab("Website");
    ui.until("page", Ui::paints_page);
    ui.keys("enter");
    let there = |ui: &mut Ui| {
        ui.settle();
        ui.has("*Website");
        assert!(ui.is_in_page());
    };
    there(ui);
    let other = format!("[look]\ndensity = \"roomy\"\n{SOURCES}");
    ui.host.write_config(&other).expect("valid");
    there(ui);
    ui.run(Command::ReloadPreview);
    there(ui);
    // Once it is really gone, so is the tab.
    *ui.handle.site.lock().unwrap() = None;
    ui.keys("escape cmd-shift-r");
    ui.lacks("Website");
}

fn rows_of_one_item_change_at_once(ui: &mut Ui) {
    let shift = |ui: &mut Ui, lower: bool, to: To| {
        ui.change(lower, |row, cx| row.shift_tab("looks/readme", &to, true, cx));
    };
    shift(ui, false, To::First { below: false });
    ui.move_for(&Level::Item, "");
    shift(ui, false, To::Last { below: true });
    assert_eq!(ui.below(), "*README");
    ui.lacks("README");
    shift(ui, true, To::Last { below: false });
    assert_eq!(ui.below(), "");
    ui.has("README");
}

fn a_message_about_a_move_ends_with_the_next_change(ui: &mut Ui) {
    let first = To::First { below: false };
    ui.change(false, |row, cx| row.shift_tab("looks/readme", &first, true, cx));
    assert_eq!(ui.toast(), "README moved for");
    // The first preview below the three levels is README now.
    ui.keys("cmd-p down down down enter");
    assert_eq!(ui.saved().off, ["looks/readme"]);
    assert_eq!(ui.toast(), "");
}

fn the_menu_of_a_tab_is_for_that_tab(ui: &mut Ui) {
    // Overview is open.
    ui.menu_of(false, "looks/code");
    ui.text("keep");
    ui.keys("enter");
    assert!(ui.below().contains("*Code"), "{}", ui.below());
    // With another item selected, its row is still about the pinned one.
    let item = ui.item();
    let own = ui.host.layout(&item).1;
    ui.host.set_layout("Rows", &item, &Level::Item, Some(&own)).expect("it saves");
    ui.to("lantern");
    ui.menu_of(true, "looks/readme");
    ui.text("hide");
    ui.keys("enter");
    assert!(!ui.below().contains("README"), "{}", ui.below());
    assert_eq!(ui.host.layout(&item).1.off, ["looks/readme"]);
    assert!(ui.saved().off.is_empty());
    ui.menu_of(true, "looks/code");
    ui.text("let it");
    ui.keys("enter");
    assert_eq!(ui.below(), "");
    // Another item came into the preview while the menu was open.
    ui.to("tidepool");
    ui.menu_of(false, "looks/code");
    ui.host.mark(&item.id, |mark| mark.hidden = Some(true)).expect("it saves");
    ui.with(|shell, window, cx| shell.set_search("", window, cx));
    ui.settle();
    assert_ne!(ui.item().id, item.id);
    ui.keys("k e e p enter");
    assert_eq!(ui.below(), "", "it is not for this one");
}

fn a_tab_lands_where_it_is_dropped_beside_a_site(ui: &mut Ui) {
    ui.serve();
    ui.again();
    ui.until("site", |ui| ui.tabs().starts_with("*Website "));
    ui.drop("looks/readme", Drop::Before(0));
    ui.starts("README *Website Overview ");
    ui.drop("looks/site", Drop::Before(0));
    ui.starts("*Website README Overview ");
}

/// To the right, a tab lands behind the one below the pointer.
fn the_mouse_takes_a_tab_both_ways(ui: &mut Ui) {
    let none = gpui::Modifiers::default();
    let drag = |ui: &mut Ui, from: usize, to: usize| {
        let place = |ui: &mut Ui, at| ui.pane(|pane, _| pane.tab_place(at)).expect("a tab");
        let (from, to) = (place(ui, from), place(ui, to));
        ui.cx.simulate_mouse_move(ui.window, from, None, none);
        ui.cx.simulate_mouse_down(ui.window, from, MouseButton::Left, none);
        for _ in 0..2 {
            ui.cx.simulate_mouse_move(ui.window, to, MouseButton::Left, none);
            ui.cx.run_until_parked();
        }
        ui.cx.simulate_mouse_up(ui.window, to, MouseButton::Left, none);
        ui.settle();
    };
    drag(ui, 0, 2);
    ui.starts("README Code *Overview ");
    drag(ui, 2, 1);
    ui.starts("README *Overview Code ");
}

fn commands_are_for_the_preview_with_the_keyboard(ui: &mut Ui) {
    let copy = |ui: &mut Ui| {
        platform::performed();
        ui.keys("cmd-shift-c");
        match &platform::performed()[..] {
            [Effect::Copy(path)] => path.clone(),
            other => panic!("{other:?}"),
        }
    };
    let target = |ui: &mut Ui| ui.with(|shell, _, _| shell.target.clone()).expect("a target");
    ui.keys("right cmd-d");
    ui.to("lantern");
    assert!(copy(ui).contains("lantern"));
    ui.keys("shift-tab");
    assert_eq!(ui.focus(), PaneId::Below);
    assert!(copy(ui).contains("tidepool"));
    let pinned = target(ui);
    assert_eq!(pinned.name, "tidepool");
    // News about it counts at once, not after the next move.
    let tags = vec!["fresh".to_string()];
    ui.host.mark(&pinned.id, |mark| mark.tags = Some(tags.clone())).expect("it saves");
    ui.settle();
    assert_eq!(target(ui).tags, tags);
    ui.keys("shift-tab");
    assert_ne!(target(ui).name, "tidepool");
    assert!(copy(ui).contains("lantern"));
}

fn a_yes_holds_in_both_rows(ui: &mut Ui) {
    *ui.handle.stranger.lock().unwrap() = Some(server());
    ui.again();
    ui.keys("tab");
    ui.tab("Stranger");
    // The second yes is for the site that the first one brought.
    ui.keys("enter");
    ui.keys("enter");
    ui.until("page", Ui::paints_page);
    let shows = |ui: &mut Ui| ui.with(|shell, _, cx| shell.below.read(cx).paints_page(cx));
    ui.keys("cmd-d");
    ui.until("page below", shows);
    // It must not play on where nobody sees it.
    ui.keys("cmd-d");
    ui.cx.run_until_parked();
    assert!(!shows(ui));
}

fn all_previews_can_be_in_the_lower_row(ui: &mut Ui) {
    let keys = ui.pane(|pane, _| pane.shown());
    ui.config(&format!("bottom = {keys:?}"));
    assert_eq!(ui.tabs(), "");
    ui.shot("all-below");
    ui.keys("right");
    assert_eq!(ui.focus(), PaneId::Below, "nothing is up there");
    ui.keys("left");
    assert_eq!(ui.focus(), PaneId::List);
    ui.keys("cmd-d");
    ui.has("Overview");
    assert!(ui.below().contains("*Overview"), "both rows have all of them: {}", ui.below());
}

/// Walking past an item must not reach its server.
fn a_server_waits_until_the_user_looks(ui: &mut Ui) {
    let asked = |ui: &Ui| ui.handle.waiting.lock().unwrap().len();
    // Nothing else says anything about it, so it is the only tab.
    ui.config("off = [\"demo/about\"]");
    ui.to("kettle");
    assert_eq!(asked(ui), 0, "it is only selected");
    assert_eq!((ui.tabs().as_str(), ui.body().as_str()), ("*Servers", "look"));
    // A panel that comes back is no look either.
    ui.hide(false);
    ui.show();
    assert_eq!(asked(ui), 0);
    ui.keys("cmd-2");
    assert_eq!((asked(ui), ui.tabs().as_str()), (1, "*Servers~"));
    // Hiding stops it, and it goes on by itself.
    ui.hide(false);
    ui.show();
    assert_eq!((asked(ui), ui.tabs().as_str()), (2, "*Servers~"));
    // The next visit is a new one, and choosing the tab is enough.
    ui.to("tidepool");
    ui.to("kettle");
    assert_eq!((asked(ui), ui.body().as_str()), (2, "look"));
    ui.keys("cmd-shift-]");
    assert_eq!(asked(ui), 3);
    ui.handle.answer(Some(Doc::of([Block::note("One server")])));
    ui.settle();
    assert_eq!(ui.body(), "2 pieces");
    // What it said the last time shows, and nobody asks again.
    ui.to("tidepool");
    ui.to("kettle");
    assert_eq!((asked(ui), ui.body().as_str()), (2, "look"));
}

type Check = (&'static str, fn(&mut Ui));

const CHECKS: &[Check] = &[
    // spec: docs/specs/previews.md#8
    ("rows lead somewhere", rows_lead_somewhere),
    ("a tree folds with the arrows", a_tree_folds_with_the_arrows),
    ("a long text scrolls to its end", a_long_text_scrolls_to_its_end),
    ("a failure offers another try", a_failure_offers_another_try),
    // spec: docs/specs/previews.md#2
    ("a site comes to the front", a_site_comes_to_the_front_when_it_is_there),
    ("a site leaves a choice alone", a_site_does_not_take_the_place_of_a_choice),
    // spec: docs/specs/strangers.md#1
    ("a stranger waits for a yes", a_stranger_waits_for_a_yes),
    ("the settings ask before they clear websites", the_settings_ask_before_they_clear_websites),
    ("a server waits until the user looks", a_server_waits_until_the_user_looks),
    // spec: docs/specs/previews.md#4
    ("previews have two rows", previews_have_two_rows),
    // spec: docs/specs/previews.md#5
    ("a change holds for one, for some or for all", a_change_holds_for_one_for_some_or_for_all),
    // spec: docs/specs/previews.md#6
    ("a pinned preview stays", a_pinned_preview_stays),
    ("numbers go to tabs", numbers_go_to_tabs),
    // spec: docs/specs/previews.md#13
    ("an item comes back with its tab", an_item_comes_back_with_its_tab),
    ("a tab can be hidden from its menu", a_tab_can_be_hidden_from_its_menu),
    ("a refresh leaves the user in a site", a_refresh_leaves_the_user_in_a_site),
    ("rows of one item change at once", rows_of_one_item_change_at_once),
    (
        "a message about a move ends with the next change",
        a_message_about_a_move_ends_with_the_next_change,
    ),
    ("the menu of a tab is for that tab", the_menu_of_a_tab_is_for_that_tab),
    (
        "a tab lands where it is dropped beside a site",
        a_tab_lands_where_it_is_dropped_beside_a_site,
    ),
    (
        "commands are for the preview with the keyboard",
        commands_are_for_the_preview_with_the_keyboard,
    ),
    ("the mouse takes a tab both ways", the_mouse_takes_a_tab_both_ways),
    ("a yes holds in both rows", a_yes_holds_in_both_rows),
    ("all previews can be in the lower row", all_previews_can_be_in_the_lower_row),
    ("the plus tab turns previews on and off", the_plus_tab_turns_previews_on_and_off),
];

/// `NAVGATOR_GALLERY` names the theme and `NAVGATOR_MODE` light or dark, so that
/// several processes can share the work.
fn gallery(folder: &Path, cache: &Path) {
    let theme = std::env::var("NAVGATOR_GALLERY").unwrap_or_else(|_| "quiet".to_string());
    let only = std::env::var("NAVGATOR_MODE").ok();
    let modes = ["light", "dark"].into_iter();
    for mode in modes.filter(|mode| only.as_ref().is_none_or(|only| only == mode)) {
        for density in ["compact", "normal", "roomy"] {
            let look = format!(
                "[look]\ntheme = \"{theme}\"\nmode = \"{mode}\"\ndensity = \"{density}\"\n"
            );
            let handle = Handle::default();
            *handle.fails.lock().unwrap() = true;
            *handle.stranger.lock().unwrap() = Some("https://tides.example/map".to_string());
            let mut ui = Ui::open(&look, cache, handle);
            let name = |what: &str| format!("{theme}-{mode}-{density}-{what}");
            ui.keys("tab down down");
            ui.picture(folder, &name("all"));
            let tabs = [("README", "readme"), ("Code", "code"), ("Stranger", "stranger")];
            let more = [("Picture", "picture"), ("Broken", "broken"), ("Slow", "slow")];
            let more = more.iter().filter(|_| density == "normal");
            for (tab, what) in tabs.iter().chain(more) {
                ui.tab(tab);
                ui.picture(folder, &name(what));
            }
            ui.with(|shell, window, cx| shell.command(Command::AddPreview, window, cx));
            ui.keys("down");
            ui.picture(folder, &name("offers"));
            ui.to("kettle");
            ui.picture(folder, &name("look"));
        }
    }
}

fn main() {
    // First of all: no test may touch the screen, the clipboard or a program.
    platform::stay_offscreen();
    let cache = tempfile::tempdir().expect("a folder");
    if let Some(folder) = std::env::var_os("NAVGATOR_PREVIEWS") {
        gallery(Path::new(&folder), cache.path());
        std::process::exit(0);
    }
    let wanted = std::env::args().skip(1).find(|arg| !arg.starts_with('-'));
    for (name, check) in CHECKS {
        if wanted.as_ref().is_some_and(|wanted| !name.contains(wanted)) {
            continue;
        }
        let mut ui = Ui::open("", cache.path(), Handle::default());
        check(&mut ui);
        println!("ok   {name}");
    }
    drop(cache);
    // The offscreen platform keeps threads that never end.
    std::process::exit(0);
}
