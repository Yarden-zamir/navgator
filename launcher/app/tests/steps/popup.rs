//! The popup over all apps, here in an offscreen window with a made-up page
//! behind it.

use crate::{demo, Ui, PAGE};
use gpui::{div, prelude::*, px, rgb, size, AnyWindowHandle, Context, Entity, Window};
use navgator_core::{
    command::Command, config::FILE, host::Host, item::ItemId, plugin::Plugin, popup::Popup,
    world::Place,
};
use navgator_panel::popup::PopupView;
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// Something bright and something dark below the popup.
struct Page(Entity<PopupView>, Rc<Cell<usize>>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.1.set(self.1.get() + 1);
        let half = |color| div().h_full().flex_1().bg(rgb(color));
        div()
            .size_full()
            .relative()
            .flex()
            .children([half(0xF4F4F5), half(0x27272A)])
            .child(div().absolute().inset_0().child(self.0.clone()))
    }
}

/// Its window, what is in it, how often it went and how often it was drawn.
type Opened = (AnyWindowHandle, Entity<PopupView>, Rc<Cell<usize>>, Rc<Cell<usize>>);

fn open(ui: &mut Ui) -> Opened {
    let gone = Rc::new(Cell::new(0));
    let drawn = Rc::new(Cell::new(0));
    let draws = Rc::clone(&drawn);
    let count = Rc::clone(&gone);
    let mut view = None;
    let window = ui
        .cx
        .open_offscreen_window(size(px(900.), px(100.)), |_, cx| {
            let popup = cx.new(|_| PopupView::new(move |_| count.set(count.get() + 1)));
            view = Some(popup.clone());
            cx.new(|_| Page(popup, draws))
        })
        .expect("the offscreen window opens");
    (window.into(), view.expect("it is open"), gone, drawn)
}

fn popup(signs: &str, text: &str, look: &str) -> Popup {
    Popup {
        signs: signs.chars().map(String::from).collect(),
        text: text.to_string(),
        look: look.to_string(),
        stay: Duration::from_millis(1500),
        ..Popup::default()
    }
}

fn add(ui: &mut Ui, window: AnyWindowHandle, view: &Entity<PopupView>, one: Popup) {
    ui.cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |view, cx| view.add(one, window, cx))
        })
        .expect("the window is open");
}

fn picture(ui: &mut Ui, window: AnyWindowHandle, name: &str) {
    if let Some(folder) = std::env::var_os("NAVGATOR_SHOTS") {
        let image = ui.cx.capture_screenshot(window).expect("it draws");
        let path = std::path::Path::new(&folder).join(format!("popup-{name}.png"));
        image.save(path).expect("the picture is written");
    }
}

pub fn comes_and_goes(ui: &mut Ui) {
    let (window, view, gone, _) = open(ui);
    let on = |ui: &mut Ui| {
        ui.cx.read(|cx| {
            let shown = view.read(cx).board().shown().iter();
            shown.map(|(one, count)| format!("{}{count}", one.text)).collect::<Vec<_>>().join(" ")
        })
    };
    for text in ["TAB", "TAB", "F1"] {
        add(ui, window, &view, popup("⌘", text, ""));
        ui.wait(Duration::from_millis(1000));
    }
    assert_eq!((on(ui).as_str(), gone.get()), ("TAB2 F11", 0), "each one starts the time anew");
    ui.wait(Duration::from_millis(600));
    ui.wait(Duration::from_millis(200));
    assert_eq!((on(ui).as_str(), gone.get()), ("", 1), "nothing is left, and nobody keeps it");
    // The same ones on every look, beside what is short and what is long.
    for (look, mode, name) in [
        ("neo-brutalist", "light", "neo-brutalist"),
        ("glass-pill", "light", "glass-pill"),
        ("neo-brutalism", "light", "neo-brutalism-light"),
        ("neo-brutalism", "dark", "neo-brutalism-dark"),
        ("catppuccin", "light", "catppuccin-light"),
        ("catppuccin", "dark", "catppuccin-dark"),
    ] {
        ui.host.set_config("look.mode", &mode.into()).expect("valid");
        ui.settle();
        let row = [("", "F1"), ("⌃⇧", "V"), ("⌘", "Tab"), ("⌘", "Tab"), ("⌃⌥⇧⌘", "Backspace")];
        for (signs, text) in row {
            add(ui, window, &view, popup(signs, text, look));
        }
        picture(ui, window, name);
        let note =
            Popup { note: true, ..popup("", "Keys are hidden while you type a password", look) };
        add(ui, window, &view, note);
        picture(ui, window, &format!("{name}-note"));
        for (signs, text) in [("⌘", ""), ("⇧", "Space")] {
            add(ui, window, &view, popup(signs, text, look));
        }
        picture(ui, window, &format!("{name}-short"));
    }
    let _ = ui.cx.update_window(window, |_, window, _| window.remove_window());
}

/// The real plugin, which nobody told to listen.
pub fn turns_on(ui: &mut Ui) {
    let config = "[[sources]]\nplugin = \"keys\"\n";
    let world = navgator_demo::Memory::new(|job| job()).with(Place::Config, FILE, config);
    let plugin = Arc::new(navgator_plugins::keys::Keys::default()) as Arc<dyn Plugin>;
    let host = Host::start(Arc::new(world), vec![plugin]);
    let mut own = Ui::on(Arc::clone(&host), demo::Handle::default(), PAGE);
    let is_on = || host.config().plugins.get("keys").is_some_and(|keys| keys["on"] == true);
    let state = || {
        let catalog = host.catalog();
        let item = &catalog.get(&ItemId::new("keys:screen")).expect("it is there").item;
        item.state.as_ref().map(|state| state.text.clone())
    };
    own.text("keys on");
    own.shot("keys-off");
    own.keys("enter");
    assert!(is_on(), "{:?}", own.toast());
    assert_eq!(state().as_deref(), Some("on"));
    own.show();
    own.text("keys on");
    own.shot("keys-on");
    own.command(Command::Settings);
    own.text("hid level");
    own.shot("keys-settings");
    own.command(Command::Undo);
    assert!(!is_on(), "undo takes it back");
    assert_eq!(state(), None);
    ui.fresh();
}

/// How long it takes from the word of a plugin to a frame for the GPU.
pub fn speed() {
    let mut ui = Ui::open(demo::CONFIG, PAGE);
    let (window, view, _, drawn) = open(&mut ui);
    let mut times = Vec::new();
    for at in 0..300 {
        let one = popup("⌃⌥⇧⌘", &format!("F{}", at % 12 + 1), "neo-brutalist");
        let before = drawn.get();
        let start = Instant::now();
        add(&mut ui, window, &view, one);
        times.push(start.elapsed().as_secs_f32() * 1e3);
        assert!(drawn.get() > before, "it is on the screen by now");
    }
    times.sort_by(f32::total_cmp);
    println!("a popup: median {:.2} ms, p95 {:.2} ms", times[150], times[285]);
}
