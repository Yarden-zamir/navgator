//! Checks of the preview pane in an offscreen window, with real websites from a
//! small server in here. No test can show a window.
//!
//! `NAVGATOR_PREVIEWS=<folder>` writes pictures instead: every kind of block, in
//! each theme, light and dark, at each density.

mod plugin;

use gpui::{px, size, AnyWindowHandle, Entity, Focusable, VisualTestAppContext};
use navgator_app::{
    context::Spot,
    platform::{self, pictures},
    preview::{rows::To, PreviewEvent, PreviewPane},
    shell::{Overlay, PaneId, Shell},
};
use navgator_core::{
    command::Command,
    config::FILE,
    doc::{Block, Doc},
    host::{layout::Level, Host},
    plugin::Effect,
    world::Place,
};
use navgator_demo::{Demo, Memory};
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
        let world = Arc::new(Memory::new(|job| job()).with(Place::Config, FILE, &config));
        let host = Host::start(
            Arc::clone(&world) as _,
            vec![Arc::new(Demo::default()), Arc::new(Looks(handle.clone()))],
        );
        let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
        let settings = host.config();
        cx.update(|cx| {
            navgator_app::init(&settings, cx);
            pictures::install(world, folder, cx);
        });
        let on = Arc::clone(&host);
        let window = cx
            .open_offscreen_window(size(px(1280.), px(800.)), |window, cx| {
                navgator_app::open(on, window, cx)
            })
            .expect("the offscreen window opens");
        let shell = cx
            .update_window(window.into(), |root, _, cx| {
                let root = root.downcast::<gpui_component::Root>().expect("our root");
                navgator_app::shell(root.read(cx))
            })
            .expect("the window is open");
        let mut ui = Self {
            cx,
            window: window.into(),
            shell,
            host,
            handle,
        };
        ui.with(|shell, window, cx| shell.show(window, cx));
        ui.settle();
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

    /// The tabs as the user sees them: `*` is selected, `!` has news.
    fn tabs(&mut self) -> String {
        self.pane(|pane, cx| pane.describe_tabs(cx))
    }

    fn tab(&mut self, name: &str) {
        for _ in 0..12 {
            if self
                .tabs()
                .split(' ')
                .any(|tab| tab.trim_end_matches(['!', '~', '?']) == format!("*{name}"))
            {
                return;
            }
            self.keys("cmd-shift-]");
        }
        panic!("no tab {name} in {}", self.tabs());
    }

    fn body(&mut self) -> String {
        self.pane(|pane, cx| pane.describe_body(cx))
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

    fn picture(&mut self, folder: &Path, name: &str) {
        self.cx.run_until_parked();
        let image = self.cx.capture_screenshot(self.window).expect("it draws");
        image
            .save(folder.join(format!("{name}.png")))
            .expect("writable");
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
    assert!(
        ui.tabs()
            .starts_with("*Overview README Code Picture Stranger"),
        "{}",
        ui.tabs()
    );
    ui.keys("tab down down");
    assert_eq!(ui.body(), "row #12 Show the moon");
    platform::performed();
    ui.keys("enter");
    let page = "https://github.com/acorn/tidepool/pull/12".to_string();
    assert_eq!(platform::performed(), [Effect::OpenUrl(page)]);
    // The row in the middle leads nowhere, so the next one is the action.
    ui.keys("down enter");
    assert_eq!(*ui.handle.ran.lock().unwrap(), ["worktree tidepool"]);
}

fn a_tree_folds_with_the_arrows(ui: &mut Ui) {
    ui.keys("tab down down down down");
    assert_eq!(ui.body(), "branch src");
    ui.keys("right down");
    assert_eq!(ui.body(), "branch web", "a file leads nowhere");
    ui.keys("up left");
    assert_eq!(ui.body(), "branch src");
    let list = |ui: &mut Ui| ui.with(|shell, _, _| shell.pane == PaneId::List);
    assert!(!list(ui));
    ui.keys("left");
    assert!(list(ui), "nothing is left to fold");
}

fn a_long_text_scrolls_to_its_end(ui: &mut Ui) {
    ui.keys("tab");
    ui.tab("Code");
    let start = Instant::now();
    ui.keys("cmd-down");
    assert!(ui.pane(|pane, _| pane.is_at_end()));
    ui.keys("cmd-up pagedown");
    assert!(!ui.pane(|pane, _| pane.is_at_end()));
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
}

fn a_failure_offers_another_try(ui: &mut Ui) {
    *ui.handle.fails.lock().unwrap() = true;
    ui.keys("tab");
    ui.tab("Broken");
    assert!(ui.tabs().contains("*Broken?"), "{}", ui.tabs());
    *ui.handle.fails.lock().unwrap() = false;
    ui.keys("cmd-shift-r");
    assert!(!ui.tabs().contains('?'), "{}", ui.tabs());
    ui.tab("Slow");
    assert!(ui.tabs().contains("*Slow~"), "{}", ui.tabs());
    platform::performed();
    ui.keys("enter");
    assert!(platform::performed().is_empty(), "it may become a website");
    assert!(ui.handle.ran.lock().unwrap().is_empty());
    let sink = ui.handle.waiting.lock().unwrap().pop().expect("it waits");
    sink.done(Ok(()));
    ui.settle();
    assert!(ui.tabs().contains("*Slow") && !ui.tabs().contains('~'));
}

fn a_site_comes_to_the_front_when_it_is_there(ui: &mut Ui) {
    // It was not there, so there was no tab.
    assert!(!ui.tabs().contains("Website"));
    *ui.handle.site.lock().unwrap() = Some(server());
    ui.keys("cmd-shift-r");
    // The reload was for the first tab. The next look at the item finds it.
    fresh(ui);
    ui.until("site", |ui| ui.tabs().starts_with("*Website "));
    ui.keys("tab");
    if let Some(folder) = std::env::var_os("NAVGATOR_SHOTS") {
        ui.picture(Path::new(&folder), "live");
    }
    assert!(ui.with(|shell, window, cx| {
        let pane = shell.preview.read(cx);
        pane.focus_handle(cx).is_focused(window) && pane.takes_keys(window, cx)
    }));
    let inside = |ui: &mut Ui| ui.pane(|pane, cx| pane.has_page_focus(cx));
    assert!(!inside(ui), "the arrows still go over the tabs");
    ui.keys("right");
    assert!(ui.tabs().contains("*Overview"), "{}", ui.tabs());
    ui.keys("left down enter");
    assert!(inside(ui), "Enter gives the page the keyboard");
    ui.keys("escape");
    assert!(!inside(ui), "Esc takes it back");
    assert!(ui.with(|shell, _, _| shell.pane == PaneId::Preview));
    ui.keys("enter cmd-shift-]");
    assert!(ui.tabs().contains("*Overview"));
    ui.keys("down");
    assert_eq!(
        ui.body(),
        "row moon-phase",
        "the pane has the keyboard back"
    );
    // The panel hides: nothing of the page may stay on the screen.
    ui.keys("cmd-shift-[");
    assert!(ui.pane(|pane, cx| pane.paints_page(cx)));
    ui.with(|shell, window, cx| shell.dismiss(false, window, cx));
    ui.cx.run_until_parked();
    assert!(!ui.pane(|pane, cx| pane.paints_page(cx)));
}

fn a_site_does_not_take_the_place_of_a_choice(ui: &mut Ui) {
    *ui.handle.site.lock().unwrap() = Some(server());
    fresh_then(ui, |ui| ui.tab("README"));
    ui.until("news", |ui| ui.tabs().contains("Website!"));
    assert!(ui.tabs().contains("*README"), "{}", ui.tabs());
    // Without the choice from before, only news could move the tabs.
    let off = format!("{SOURCES}[preview]\nremember = \"off\"\n");
    ui.host.write_config(&off).expect("valid");
    // A page that is missing is no news.
    let missing = format!("{}/missing", server());
    *ui.handle.site.lock().unwrap() = Some(missing);
    fresh(ui);
    ui.until("answer", |ui| {
        ui.tabs().contains("Website") && !ui.tabs().contains('~')
    });
    assert!(ui.tabs().starts_with("*Overview"), "{}", ui.tabs());
}

fn a_stranger_waits_for_a_yes(ui: &mut Ui) {
    let url = server();
    *ui.handle.stranger.lock().unwrap() = Some(url.clone());
    fresh(ui);
    ui.keys("tab");
    ui.tab("Stranger");
    assert!(ui.body().starts_with("asks"), "{}", ui.body());
    // The first yes asks the plugin, which names a site that nobody saw yet.
    ui.keys("enter");
    assert_eq!(ui.body(), format!("asks {url}"));
    ui.keys("enter");
    ui.until("page", |ui| ui.pane(|pane, cx| pane.paints_page(cx)));
    // The answer holds until the user clears the data.
    fresh(ui);
    ui.keys("tab");
    ui.tab("Stranger");
    ui.until("page", |ui| ui.pane(|pane, cx| pane.paints_page(cx)));
    ui.keys("escape cmd-a backspace");
    ui.text(">clear web");
    ui.keys("enter");
    ui.until("message", |ui| {
        ui.with(|shell, _, _| {
            shell
                .toast
                .as_ref()
                .is_some_and(|toast| toast.text.contains("fresh"))
        })
    });
    ui.text("tidepool");
    ui.keys("tab");
    ui.tab("Stranger");
    assert!(ui.body().starts_with("asks"), "{}", ui.body());
}

fn the_plus_tab_turns_previews_on_and_off(ui: &mut Ui) {
    ui.with(|shell, window, cx| {
        shell.command(navgator_core::command::Command::AddPreview, window, cx);
    });
    ui.settle();
    ui.keys("down down down down enter");
    assert!(!ui.tabs().contains("README"), "{}", ui.tabs());
    assert_eq!(ui.host.config().preview.off, ["looks/readme"]);
    ui.keys("enter");
    assert!(ui.tabs().contains("README"), "{}", ui.tabs());
    // The last row asks for a program.
    ui.keys("up up up up up enter");
    ui.keys("tab");
    ui.text("Log");
    ui.keys("tab");
    ui.text("git log {name}");
    let form = ui.with(|shell, _, _| match &shell.overlay {
        Some(Overlay::Form(form)) => form.outlook.result.clone(),
        _ => "no form".to_string(),
    });
    assert_eq!(form, "git log tidepool");
    ui.keys("enter");
    let config = ui.host.config();
    assert_eq!(
        config.previews.len(),
        1,
        "{:?}",
        ui.with(|shell, _, _| shell.toast.as_ref().map(|toast| toast.text.clone()))
    );
    assert_eq!(config.previews[0].run, ["git", "log", "{name}"]);
    assert!(ui.tabs().contains("Log"), "{}", ui.tabs());
}

fn shot(ui: &mut Ui, name: &str) {
    if let Some(folder) = std::env::var_os("NAVGATOR_SHOTS") {
        ui.picture(Path::new(&folder), name);
    }
}

fn below(ui: &mut Ui) -> String {
    ui.with(|shell, _, cx| shell.below.read(cx).describe_tabs(cx))
}

fn pane(ui: &mut Ui) -> PaneId {
    ui.with(|shell, _, _| shell.pane)
}

fn previews_have_two_rows(ui: &mut Ui) {
    assert_eq!(below(ui), "", "one row until the user wants two");
    // Below the three levels: Overview, README.
    ui.keys("cmd-p down down down down");
    ui.keys("alt-up");
    let first = ui.tabs();
    assert!(first.starts_with("README *Overview "), "{first}");
    let config = ui.host.config().preview.clone();
    assert_eq!(config.top[..2], ["looks/readme", "looks/all"]);
    ui.keys("alt-down");
    // Past the end of the upper row is the lower one.
    for _ in 0..12 {
        ui.keys("alt-down");
    }
    assert_eq!(below(ui), "*README");
    assert_eq!(ui.host.config().preview.bottom, ["looks/readme"]);
    assert!(!ui.tabs().contains("README"), "{}", ui.tabs());
    shot(ui, "arrange");
    // Both rows show, and the arrows go through them as one path.
    ui.keys("cmd-p cmd-1 right");
    assert_eq!(pane(ui), PaneId::Preview);
    let count = ui.tabs().split(' ').count();
    for _ in 1..count {
        ui.keys("right");
    }
    assert_eq!(pane(ui), PaneId::Preview, "{}", ui.tabs());
    ui.keys("right");
    assert_eq!(pane(ui), PaneId::Below);
    shot(ui, "two-rows");
    ui.keys("right");
    assert_eq!(pane(ui), PaneId::Below, "it has an end");
    ui.keys("left");
    assert_eq!(pane(ui), PaneId::Preview);
    // Tab visits each pane once.
    ui.keys("tab");
    assert_eq!(pane(ui), PaneId::Below);
    ui.keys("tab");
    assert_eq!(pane(ui), PaneId::List);
    ui.keys("shift-tab");
    assert_eq!(pane(ui), PaneId::Below);
    ui.keys("cmd-shift-enter");
    assert_eq!(pane(ui), PaneId::Below, "wide shows both rows");
    ui.keys("cmd-shift-enter");
    // Its tab has a menu, and going up leaves no empty row.
    ui.keys("shift-f10");
    shot(ui, "tab-menu");
    ui.text("upper");
    ui.keys("enter");
    assert_eq!(below(ui), "");
    assert_eq!(
        pane(ui),
        PaneId::Preview,
        "nobody is left without the keyboard"
    );
    assert!(ui.tabs().contains("README"), "{}", ui.tabs());
    // An item without such a preview has one row.
    let two = format!("{SOURCES}[preview]\nbottom = [\"looks/readme\"]\n");
    ui.host.write_config(&two).expect("valid");
    ui.settle();
    assert_eq!(below(ui), "*README");
    ui.keys("cmd-1 cmd-a backspace");
    ui.text("lantern");
    assert_eq!(below(ui), "");
}

fn a_change_holds_for_one_for_some_or_for_all(ui: &mut Ui) {
    use navgator_app::components::Drop;
    let item = |ui: &mut Ui| ui.pane(|pane, _| pane.item.clone()).expect("an item");
    let drop = |ui: &mut Ui, key: &str, on: Drop| {
        ui.with(|shell, _, cx| {
            let preview = shell.preview.clone();
            preview.update(cx, |preview, cx| preview.dropped(key, on, cx));
        });
        ui.settle();
    };
    drop(ui, "looks/readme", Drop::Before(0));
    assert!(ui.tabs().starts_with("README "), "{}", ui.tabs());
    let tidepool = item(ui);
    assert_eq!(ui.host.layout(&tidepool).0, Level::All, "as before");
    shot(ui, "level");
    // Only for this one: the others go back.
    let [_, (like, name), _] = ui.host.levels(&tidepool);
    ui.with(|shell, window, cx| shell.move_for(&Level::Item, "", window, cx));
    ui.settle();
    assert_eq!(ui.host.layout(&tidepool).0, Level::Item);
    assert!(ui.host.config().preview.top.is_empty());
    assert!(ui.tabs().starts_with("README "), "{}", ui.tabs());
    // The next one starts there, and goes wider.
    drop(ui, "looks/code", Drop::Before(0));
    assert_eq!(ui.host.layout(&tidepool).0, Level::Item);
    ui.with(|shell, window, cx| shell.move_for(&like, &name, window, cx));
    ui.settle();
    assert_eq!(ui.host.layout(&tidepool).0, like);
    assert!(ui.tabs().starts_with("Code README "), "{}", ui.tabs());
    assert_eq!(ui.host.config().preview.layouts.len(), 1);
    // The page behind the + says it too. The third row is for all items.
    ui.keys("cmd-p down down enter");
    assert_eq!(ui.host.layout(&tidepool).0, Level::All);
    assert!(ui.tabs().contains("Overview README Code"), "{}", ui.tabs());
}

fn a_pinned_preview_stays(ui: &mut Ui) {
    ui.keys("right right cmd-d");
    assert_eq!(pane(ui), PaneId::List, "the user goes on in the list");
    assert!(below(ui).contains("*README"), "{}", below(ui));
    ui.keys("cmd-a backspace");
    ui.text("lantern");
    assert!(below(ui).contains("*README"), "{}", below(ui));
    let names = ui.with(|shell, _, cx| {
        let name =
            |pane: &Entity<PreviewPane>| pane.read(cx).item.clone().map(|one| one.name.clone());
        (name(&shell.preview), name(&shell.below))
    });
    assert_eq!(names, (Some("lantern".into()), Some("tidepool".into())));
    shot(ui, "pinned");
    ui.keys("cmd-d");
    assert_eq!(below(ui), "");
}

fn numbers_go_to_tabs(ui: &mut Ui) {
    let two = format!("{SOURCES}[preview]\nbottom = [\"looks/readme\", \"looks/code\"]\n");
    ui.host.write_config(&two).expect("valid");
    ui.settle();
    let upper = ui.tabs().split(' ').count();
    ui.keys("alt-2");
    assert!(ui.tabs().contains("*Picture"), "{}", ui.tabs());
    ui.keys(&format!("alt-{}", upper + 2));
    assert_eq!(below(ui), "README *Code", "the lower row goes on counting");
    assert_eq!(pane(ui), PaneId::List, "the keyboard stays");
    ui.keys("alt-9");
    let event = gpui::ModifiersChangedEvent {
        modifiers: gpui::Modifiers::alt(),
        capslock: gpui::Capslock::default(),
    };
    let place = |ui: &mut Ui| ui.pane(|pane, _| pane.tab_place(3));
    let before = place(ui);
    ui.cx.simulate_event(ui.window, event);
    ui.settle();
    shot(ui, "numbers");
    assert_eq!(place(ui), before, "the tabs stay where they are");
}

fn an_item_comes_back_with_its_tab(ui: &mut Ui) {
    let to = |ui: &mut Ui, name: &str| {
        ui.keys("cmd-1 cmd-a backspace");
        ui.text(name);
    };
    ui.keys("alt-3");
    assert!(ui.tabs().contains("*Code"), "{}", ui.tabs());
    to(ui, "lantern");
    to(ui, "tidepool");
    assert!(ui.tabs().contains("*Code"), "{}", ui.tabs());
    let off = format!("{SOURCES}[preview]\nremember = \"off\"\n");
    ui.host.write_config(&off).expect("valid");
    ui.settle();
    to(ui, "lantern");
    to(ui, "tidepool");
    assert!(ui.tabs().starts_with("*Overview"), "{}", ui.tabs());
    let bad = format!("{SOURCES}[preview]\nremember = \"soon\"\n");
    assert!(ui.host.write_config(&bad).is_err());
}

fn a_tab_can_be_hidden_from_its_menu(ui: &mut Ui) {
    ui.keys("right right shift-f10");
    ui.text("hide");
    ui.keys("enter");
    assert_eq!(ui.host.config().preview.off, ["looks/readme"]);
    assert!(!ui.tabs().contains("README"), "{}", ui.tabs());
    // A row of a preview has a menu of its own.
    ui.keys("cmd-1 right");
    ui.tab("Overview");
    ui.keys("down down shift-f10");
    platform::performed();
    ui.text("address");
    ui.keys("enter");
    let copied = platform::performed();
    let page = "https://github.com/acorn/tidepool/pull/12".to_string();
    assert_eq!(copied, [Effect::Copy(page)]);
}

/// Press the right button on a tab.
fn menu_of(ui: &mut Ui, lower: bool, key: &str) {
    let spot = Spot::Tab {
        below: lower,
        key: key.to_string(),
    };
    ui.with(|shell, _, cx| {
        let row = if lower { &shell.below } else { &shell.preview };
        let place = gpui::point(px(700.), px(40.));
        row.clone()
            .update(cx, |_, cx| cx.emit(PreviewEvent::Menu(spot, place)));
    });
    ui.settle();
}

fn to(ui: &mut Ui, name: &str) {
    ui.keys("cmd-1 cmd-a backspace");
    ui.text(name);
}

fn a_refresh_leaves_the_user_in_a_site(ui: &mut Ui) {
    *ui.handle.site.lock().unwrap() = Some(server());
    fresh_then(ui, |ui| ui.tab("README"));
    ui.until("site", |ui| ui.tabs().contains("Website!"));
    ui.keys("tab");
    ui.tab("Website");
    ui.until("page", |ui| ui.pane(|pane, cx| pane.paints_page(cx)));
    ui.keys("enter");
    let there = |ui: &mut Ui| {
        ui.settle();
        assert!(ui.tabs().contains("*Website"), "{}", ui.tabs());
        assert!(ui.pane(|pane, cx| pane.has_page_focus(cx)));
    };
    there(ui);
    let other = format!("[look]\ndensity = \"roomy\"\n{SOURCES}");
    ui.host.write_config(&other).expect("valid");
    there(ui);
    ui.with(|shell, window, cx| {
        shell.command(Command::ReloadPreview, window, cx);
    });
    there(ui);
    // Once it is really gone, so is the tab.
    *ui.handle.site.lock().unwrap() = None;
    ui.keys("escape cmd-shift-r");
    assert!(!ui.tabs().contains("Website"), "{}", ui.tabs());
}

fn rows_of_one_item_change_at_once(ui: &mut Ui) {
    let shift = |ui: &mut Ui, lower: bool, to: To| {
        ui.with(|shell, _, cx| {
            let row = if lower { &shell.below } else { &shell.preview };
            row.clone()
                .update(cx, |row, cx| row.shift_tab("looks/readme", &to, true, cx));
        });
        ui.settle();
    };
    shift(ui, false, To::First { below: false });
    ui.with(|shell, window, cx| shell.move_for(&Level::Item, "", window, cx));
    ui.settle();
    shift(ui, false, To::Last { below: true });
    assert_eq!(below(ui), "*README");
    assert!(!ui.tabs().contains("README"), "{}", ui.tabs());
    shift(ui, true, To::Last { below: false });
    assert_eq!(below(ui), "");
    assert!(ui.tabs().contains("README"), "{}", ui.tabs());
}

fn a_message_about_a_move_ends_with_the_next_change(ui: &mut Ui) {
    let offered =
        |ui: &mut Ui| ui.with(|shell, _, _| shell.toast.as_ref().map(|toast| toast.text.clone()));
    ui.with(|shell, _, cx| {
        let preview = shell.preview.clone();
        let to = To::First { below: false };
        preview.update(cx, |preview, cx| {
            preview.shift_tab("looks/readme", &to, true, cx);
        });
    });
    ui.settle();
    assert_eq!(offered(ui).as_deref(), Some("README moved for"));
    // The first preview below the three levels is README now.
    ui.keys("cmd-p down down down enter");
    assert_eq!(ui.host.config().preview.off, ["looks/readme"]);
    assert_eq!(offered(ui), None);
}

fn the_menu_of_a_tab_is_for_that_tab(ui: &mut Ui) {
    // Overview is open.
    menu_of(ui, false, "looks/code");
    ui.text("keep");
    ui.keys("enter");
    assert!(below(ui).contains("*Code"), "{}", below(ui));
    // With another item selected, its row is still about the pinned one.
    let item = ui.pane(|pane, _| pane.item.clone()).expect("an item");
    let own = ui.host.layout(&item).1;
    ui.host
        .set_layout(&item, &Level::Item, Some(own))
        .expect("it saves");
    to(ui, "lantern");
    menu_of(ui, true, "looks/readme");
    ui.text("hide");
    ui.keys("enter");
    assert!(!below(ui).contains("README"), "{}", below(ui));
    assert_eq!(ui.host.layout(&item).1.off, ["looks/readme"]);
    assert!(ui.host.config().preview.off.is_empty());
    menu_of(ui, true, "looks/code");
    ui.text("let it");
    ui.keys("enter");
    assert_eq!(below(ui), "");
    // Another item came into the preview while the menu was open.
    to(ui, "tidepool");
    menu_of(ui, false, "looks/code");
    ui.host
        .mark(&item.id, |mark| mark.hidden = Some(true))
        .expect("it saves");
    ui.with(|shell, window, cx| shell.set_search("", window, cx));
    ui.settle();
    let now = ui.pane(|pane, _| pane.item.clone()).expect("an item");
    assert_ne!(now.id, item.id);
    ui.keys("k e e p enter");
    assert_eq!(below(ui), "", "it is not for this one");
}

fn a_tab_lands_where_it_is_dropped_beside_a_site(ui: &mut Ui) {
    use navgator_app::components::Drop;
    *ui.handle.site.lock().unwrap() = Some(server());
    fresh(ui);
    ui.until("site", |ui| ui.tabs().starts_with("*Website "));
    let drop = |ui: &mut Ui, key: &str, on: Drop| {
        ui.with(|shell, _, cx| {
            let preview = shell.preview.clone();
            preview.update(cx, |preview, cx| preview.dropped(key, on, cx));
        });
        ui.settle();
    };
    drop(ui, "looks/readme", Drop::Before(0));
    let tabs = ui.tabs();
    assert!(tabs.starts_with("README *Website Overview "), "{tabs}");
    drop(ui, "looks/site", Drop::Before(0));
    let tabs = ui.tabs();
    assert!(tabs.starts_with("*Website README Overview "), "{tabs}");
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
    ui.keys("right cmd-d");
    to(ui, "lantern");
    assert!(copy(ui).contains("lantern"));
    let act = |ui: &mut Ui| {
        ui.with(|shell, _, _| shell.target.as_ref().map(|item| item.name.clone()))
            .expect("a target")
    };
    ui.keys("shift-tab");
    assert_eq!(pane(ui), PaneId::Below);
    assert!(copy(ui).contains("tidepool"));
    assert_eq!(act(ui), "tidepool");
    // News about it counts at once, not after the next move.
    let id = ui.with(|shell, _, _| shell.target.as_ref().map(|item| item.id.clone()));
    let tags = Some(vec!["fresh".to_string()]);
    ui.host
        .mark(&id.expect("a target"), |mark| mark.tags.clone_from(&tags))
        .expect("it saves");
    ui.settle();
    let now = ui.with(|shell, _, _| shell.target.as_ref().map(|item| item.tags.clone()));
    assert_eq!(now, tags);
    ui.keys("shift-tab");
    assert_ne!(act(ui), "tidepool");
    assert!(copy(ui).contains("lantern"));
}

fn a_yes_holds_in_both_rows(ui: &mut Ui) {
    *ui.handle.stranger.lock().unwrap() = Some(server());
    fresh(ui);
    ui.keys("tab");
    ui.tab("Stranger");
    ui.keys("enter");
    ui.keys("enter");
    ui.until("page", |ui| ui.pane(|pane, cx| pane.paints_page(cx)));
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
    let keys = keys.iter().map(|key| format!("{key:?}"));
    let keys = keys.collect::<Vec<_>>().join(", ");
    let all = format!("{SOURCES}[preview]\nbottom = [{keys}]\n");
    ui.host.write_config(&all).expect("valid");
    ui.settle();
    assert_eq!(ui.tabs(), "");
    shot(ui, "all-below");
    ui.keys("right");
    assert_eq!(pane(ui), PaneId::Below, "nothing is up there");
    ui.keys("left");
    assert_eq!(pane(ui), PaneId::List);
    ui.keys("cmd-d");
    assert!(ui.tabs().contains("Overview"), "both rows have all of them");
    assert!(below(ui).contains("*Overview"), "{}", below(ui));
}

/// Go away from the item and come back.
fn fresh(ui: &mut Ui) {
    fresh_then(ui, |_| {});
}

fn fresh_then(ui: &mut Ui, then: impl FnOnce(&mut Ui)) {
    ui.with(|shell, window, cx| {
        shell.overlay = None;
        shell.dismiss(true, window, cx);
    });
    ui.settle();
    ui.with(|shell, window, cx| shell.show(window, cx));
    ui.text("lantern");
    ui.keys("cmd-a backspace");
    ui.text("tidepool");
    then(ui);
}

/// Walking past an item must not reach its server.
fn a_server_waits_until_the_user_looks(ui: &mut Ui) {
    let asked = |ui: &Ui| ui.handle.waiting.lock().unwrap().len();
    let to = |ui: &mut Ui, name: &str| {
        ui.keys("cmd-1 cmd-a backspace");
        ui.text(name);
    };
    // Nothing else says anything about it, so it is the only tab.
    let one = format!("{SOURCES}[preview]\noff = [\"demo/about\"]\n");
    ui.host.write_config(&one).expect("valid");
    to(ui, "kettle");
    assert_eq!(asked(ui), 0, "it is only selected");
    assert_eq!(
        (ui.tabs().as_str(), ui.body().as_str()),
        ("*Servers", "look")
    );
    // A panel that comes back is no look either.
    ui.with(|shell, window, cx| shell.dismiss(false, window, cx));
    ui.settle();
    ui.with(|shell, window, cx| shell.show(window, cx));
    ui.settle();
    assert_eq!(asked(ui), 0);
    ui.keys("cmd-2");
    assert_eq!((asked(ui), ui.tabs().as_str()), (1, "*Servers~"));
    // Hiding stops it, and it goes on by itself.
    ui.with(|shell, window, cx| shell.dismiss(false, window, cx));
    ui.settle();
    ui.with(|shell, window, cx| shell.show(window, cx));
    ui.settle();
    assert_eq!((asked(ui), ui.tabs().as_str()), (2, "*Servers~"));
    // The next visit is a new one, and choosing the tab is enough.
    to(ui, "tidepool");
    to(ui, "kettle");
    assert_eq!((asked(ui), ui.body().as_str()), (2, "look"));
    ui.keys("cmd-shift-]");
    assert_eq!(asked(ui), 3);
    let sink = ui.handle.waiting.lock().unwrap().pop().expect("it runs");
    sink.put(Doc::of([Block::Note {
        text: "One server".to_string(),
    }]));
    sink.done(Ok(()));
    ui.settle();
    assert_eq!(ui.body(), "2 pieces");
    // What it said the last time shows, and nobody asks again.
    to(ui, "tidepool");
    to(ui, "kettle");
    assert_eq!((asked(ui), ui.body().as_str()), (2, "look"));
}

type Check = (&'static str, fn(&mut Ui));

const CHECKS: &[Check] = &[
    ("rows lead somewhere", rows_lead_somewhere),
    ("a tree folds with the arrows", a_tree_folds_with_the_arrows),
    (
        "a long text scrolls to its end",
        a_long_text_scrolls_to_its_end,
    ),
    ("a failure offers another try", a_failure_offers_another_try),
    (
        "a site comes to the front",
        a_site_comes_to_the_front_when_it_is_there,
    ),
    (
        "a site leaves a choice alone",
        a_site_does_not_take_the_place_of_a_choice,
    ),
    ("a stranger waits for a yes", a_stranger_waits_for_a_yes),
    (
        "a server waits until the user looks",
        a_server_waits_until_the_user_looks,
    ),
    ("previews have two rows", previews_have_two_rows),
    (
        "a change holds for one, for some or for all",
        a_change_holds_for_one_for_some_or_for_all,
    ),
    ("a pinned preview stays", a_pinned_preview_stays),
    ("numbers go to tabs", numbers_go_to_tabs),
    (
        "an item comes back with its tab",
        an_item_comes_back_with_its_tab,
    ),
    (
        "a tab can be hidden from its menu",
        a_tab_can_be_hidden_from_its_menu,
    ),
    (
        "a refresh leaves the user in a site",
        a_refresh_leaves_the_user_in_a_site,
    ),
    (
        "rows of one item change at once",
        rows_of_one_item_change_at_once,
    ),
    (
        "a message about a move ends with the next change",
        a_message_about_a_move_ends_with_the_next_change,
    ),
    (
        "the menu of a tab is for that tab",
        the_menu_of_a_tab_is_for_that_tab,
    ),
    (
        "a tab lands where it is dropped beside a site",
        a_tab_lands_where_it_is_dropped_beside_a_site,
    ),
    (
        "commands are for the preview with the keyboard",
        commands_are_for_the_preview_with_the_keyboard,
    ),
    ("a yes holds in both rows", a_yes_holds_in_both_rows),
    (
        "all previews can be in the lower row",
        all_previews_can_be_in_the_lower_row,
    ),
    (
        "the plus tab turns previews on and off",
        the_plus_tab_turns_previews_on_and_off,
    ),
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
            let tabs = [
                ("README", "readme"),
                ("Code", "code"),
                ("Stranger", "stranger"),
            ];
            let more = [
                ("Picture", "picture"),
                ("Broken", "broken"),
                ("Slow", "slow"),
            ];
            let more = more.iter().filter(|_| density == "normal");
            for (tab, what) in tabs.iter().chain(more) {
                ui.tab(tab);
                ui.picture(folder, &name(what));
            }
            ui.with(|shell, window, cx| {
                shell.command(navgator_core::command::Command::AddPreview, window, cx);
            });
            ui.keys("down");
            ui.picture(folder, &name("offers"));
            ui.keys("cmd-1 cmd-a backspace");
            ui.text("kettle");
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
