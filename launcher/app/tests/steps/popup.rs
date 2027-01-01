//! The popup over all apps, here in an offscreen window with a made-up page
//! behind it.

use crate::{demo, speed::report, Ui, PAGE};
use gpui::{
    div, prelude::*, px, rgb, size, AnyWindowHandle, Context, Entity, Pixels, Size, Window,
};
use navgator_core::{
    command::Command,
    config::FILE,
    host::Host,
    item::ItemId,
    plugin::Plugin,
    popup::{Ask, Named, Place as At, Popup, Style},
    world::Place,
};
use navgator_panel::popup::{Area, Band, PopupView};
use navgator_panel::shell::{Overlay, Section};
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// The popup on these colors, side by side.
struct Page(Entity<PopupView>, Rc<Cell<usize>>, [u32; 2]);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.1.set(self.1.get() + 1);
        let half = |color| div().h_full().flex_1().bg(rgb(color));
        div()
            .size_full()
            .relative()
            .flex()
            .children(self.2.map(half))
            .child(div().absolute().inset_0().child(self.0.clone()))
    }
}

/// Its window, what is in it, how often it went and how often it was drawn.
type Opened = (AnyWindowHandle, Entity<PopupView>, Rc<Cell<usize>>, Rc<Cell<usize>>);

/// Something bright and something dark below the popup.
fn open(ui: &mut Ui) -> Opened {
    open_on(ui, size(px(900.), px(100.)), [0xF4F4F5, 0x27272A])
}

fn open_on(ui: &mut Ui, page: Size<Pixels>, colors: [u32; 2]) -> Opened {
    let gone = Rc::new(Cell::new(0));
    let drawn = Rc::new(Cell::new(0));
    let draws = Rc::clone(&drawn);
    let count = Rc::clone(&gone);
    let mut view = None;
    let window = ui
        .cx
        .open_offscreen_window(page, |_, cx| {
            let popup = cx.new(|_| PopupView::new(move |_| count.set(count.get() + 1)));
            view = Some(popup.clone());
            cx.new(|_| Page(popup, draws, colors))
        })
        .expect("the offscreen window opens");
    (window.into(), view.expect("it is open"), gone, drawn)
}

fn popup(signs: &str, text: &str) -> Popup {
    Popup {
        signs: signs.chars().map(String::from).collect(),
        text: text.to_string(),
        ..Popup::default()
    }
}

/// A screen of 13 inches or so, with a Dock.
const AREA: Area = Area { wide: 1280., high: 730., dock: 70. };

fn add(
    ui: &mut Ui,
    window: AnyWindowHandle,
    view: &Entity<PopupView>,
    one: Popup,
    theme: Option<Named>,
) {
    let style = Style { theme, ..Style::default() };
    let band = Band::new(&style, Area { wide: 900., ..AREA });
    let update = |_, window: &mut Window, cx: &mut gpui::App| {
        view.update(cx, |view, cx| view.add(vec![one], &style, false, band, window, cx));
    };
    ui.cx.update_window(window, update).expect("the window is open");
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
        add(ui, window, &view, popup("⌘", text), None);
        ui.wait(Duration::from_millis(1000));
    }
    assert_eq!((on(ui).as_str(), gone.get()), ("TAB2 F11", 0), "each one starts the time anew");
    ui.wait(Duration::from_millis(600));
    assert_eq!((on(ui).as_str(), gone.get()), ("", 1), "nothing is left, and nobody keeps it");
    // The same ones on every look, beside what is short and what is long.
    for (look, theme, mode) in [
        (Some(Named::NeoBrutalist), "quiet", "light"),
        (Some(Named::GlassPill), "quiet", "light"),
        (None, "neo-brutalism", "light"),
        (None, "neo-brutalism", "dark"),
        (None, "catppuccin", "light"),
        (None, "catppuccin", "dark"),
    ] {
        let name = look.map_or(format!("{theme}-{mode}"), |look| format!("{look:?}"));
        ui.host.set("look.theme", "look.theme", &theme.into()).expect("valid");
        ui.host.set("look.mode", "look.mode", &mode.into()).expect("valid");
        ui.settle();
        let row = [("", "F1"), ("⌃⇧", "V"), ("⌘", "Tab"), ("⌘", "Tab"), ("⌃⌥⇧⌘", "Backspace")];
        for (signs, text) in row {
            add(ui, window, &view, popup(signs, text), look);
        }
        picture(ui, window, &name);
        let note = Popup { note: true, ..popup("", "Keys are hidden while you type a password") };
        add(ui, window, &view, note, look);
        picture(ui, window, &format!("{name}-note"));
        for (signs, text) in [("⌘", ""), ("⇧", "Space")] {
            add(ui, window, &view, popup(signs, text), look);
        }
        picture(ui, window, &format!("{name}-short"));
    }
    let _ = ui.cx.update_window(window, |_, window, _| window.remove_window());
}

/// The app with the real plugin, which nobody told to listen.
fn with_keys(config: &str) -> Ui {
    with(Arc::new(navgator_plugins::keys::Keys::default()), config)
}

fn with(plugin: Arc<dyn Plugin>, config: &str) -> Ui {
    let world = navgator_demo::Memory::new(|job| job()).with(Place::Config, FILE, config);
    let host = Host::start(Arc::new(world), vec![plugin]);
    Ui::on(host, demo::Handle::default(), PAGE)
}

pub fn turns_on(ui: &mut Ui) {
    let config = "[[sources]]\nplugin = \"keys\"\n";
    let mut own = with_keys(config);
    let host = Arc::clone(&own.host);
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
        let one = popup("⌃⌥⇧⌘", &format!("F{}", at % 12 + 1));
        let before = drawn.get();
        let start = Instant::now();
        add(&mut ui, window, &view, one, Some(Named::NeoBrutalist));
        times.push(start.elapsed());
        assert!(drawn.get() > before, "it is on the screen by now");
    }
    report("a popup", times);
}

/// The settings of the keys show what each change does.
pub fn tries(ui: &mut Ui) {
    let config =
        "[look]\ntheme = \"neo-brutalism\"\nmode = \"dark\"\n[[sources]]\nplugin = \"keys\"\n";
    let mut own = with_keys(config);
    let host = Arc::clone(&own.host);
    let (send, heard) = std::sync::mpsc::channel();
    let send = std::sync::Mutex::new(send);
    host.on_popup(move |_, ask, style| {
        assert!(matches!(ask, Ask::Sample(all) if !all.is_empty()));
        send.lock().unwrap().send(style).expect("the check waits");
    });
    let tried = || heard.try_iter().last().expect("a sample");
    own.command(Command::Settings);
    own.text("hid level");
    // Past the two rows of the source, to the plugin.
    own.keys("down down enter");
    own.shot("keys-form");
    assert_eq!(tried(), Style::default(), "it shows as soon as the form is open");
    // What the switch is for is missing at once, and the rest shows as a whole.
    own.keys("down space");
    assert_eq!(tried().most, 7);
    // Any key counts as a value, also those that do something in a form.
    own.keys(&["down"; 8].join(" "));
    own.keys("enter");
    own.shot("keys-form-records");
    // Esc gives up, and only twice it is the key.
    let never = |host: &Host| host.config().plugins["keys"]["never"].clone();
    own.keys("escape");
    own.wait(Duration::from_secs(2));
    assert!(never(&host).is_null(), "nothing was recorded");
    own.keys("enter escape a enter");
    assert!(never(&host).is_null(), "another key only ends the wait");
    own.keys("escape escape enter cmd-k enter tab backspace");
    own.shot("keys-form-recorded");
    own.keys("down down");
    own.text("calculat");
    own.shot("keys-form-apps");
    own.keys("enter");
    let now = host.config().plugins["keys"]["not_in"].clone();
    assert_eq!(now, serde_json::json!(["Calculator"]), "it is no text that waits for an end");
    own.shot("keys-form-lists");
    own.keys("tab tab right");
    assert_eq!(tried().place, At::BottomRight);
    own.keys("down right right");
    assert_eq!(tried().size, 150);
    own.keys("down right right");
    assert_eq!(tried().offset, Some(10));
    own.shot("keys-form-changed");
    let saved = serde_json::json!({
        "shortcuts": false, "never": ["escape", "cmd+k"], "not_in": ["Calculator"],
        "place": "bottom-right", "size": 150, "offset": 10
    });
    assert_eq!(host.config().plugins["keys"], saved);
    own.keys("cmd-alt-z");
    assert!(!host.config().plugins.contains_key("keys"), "all of it goes back");
    // What only looked for an app is no value, so nothing of it stays.
    own.keys("shift-tab shift-tab shift-tab shift-tab");
    own.text("calculat");
    own.keys("escape escape");
    assert_eq!((own.toast().as_str(), host.config().plugins.get("keys")), ("", None));
    ui.fresh();
}

/// However the form goes, all that was changed is in the file and in the form
/// the next time, also the text that nobody waited for.
pub fn keeps(ui: &mut Ui) {
    let typed = |own: &mut Ui| {
        own.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Settings(page)) => {
                let editor = page.read(cx).editor.clone().expect("the form is open");
                editor.read(cx).fields.typed(cx)
            }
            _ => panic!("the settings are open"),
        })
    };
    let open = |own: &mut Ui| {
        own.command(Command::Settings);
        own.keys("cmd-a");
        own.text("urandom");
        own.keys("down down enter");
    };
    for way in ["escape", "another row", "the cross", "hidden", "quit"] {
        let generator = Arc::new(navgator_plugins::tools::generator::Generator::default());
        let mut own = with(generator, "[[sources]]\nplugin = \"generator\"\n");
        open(&mut own);
        own.text("30");
        own.keys("tab");
        own.shot("keys-before-leaving");
        // No time passes until the form is out of sight.
        let window = own.window;
        own.cx.simulate_keystrokes(window, "cmd-a");
        own.cx.simulate_input(window, "!?");
        let saved = |own: &Ui| own.host.config().plugins["generator"].clone();
        assert!(saved(&own)["signs"].is_null(), "{way}: the text still waits");
        let before = typed(&mut own);
        match way {
            "escape" => own.cx.simulate_keystrokes(window, "escape"),
            "another row" => {
                let scroll = gpui::ScrollEvent {
                    position: gpui::point(px(900.), px(400.)),
                    delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(4000.))),
                    ..gpui::ScrollEvent::default()
                };
                own.cx.simulate_event(window, scroll);
                own.image();
                let at = gpui::point(px(900.), px(90.));
                own.cx.simulate_click(window, at, gpui::Modifiers::default());
            }
            "the cross" => own.with(|shell, window, cx| shell.command(Command::Back, window, cx)),
            "hidden" => own.with(|shell, window, cx| shell.command(Command::Leave, window, cx)),
            _ => own.cx.update(gpui::App::shutdown),
        }
        if way != "quit" {
            own.settle();
        }
        let wanted = serde_json::json!({ "length": 30, "signs": "!?" });
        assert_eq!(saved(&own), wanted, "{way}");
        if way == "quit" {
            break;
        }
        if way == "hidden" {
            own.show();
        }
        own.with(|shell, window, cx| {
            shell.open_settings(Section::Look, window, cx);
        });
        open(&mut own);
        assert_eq!(typed(&mut own), before, "{way}");
    }
    ui.fresh();
}

/// The popup alone, on this color.
fn alone(ui: &mut Ui, style: &Style, band: Band, color: u32) -> image::RgbaImage {
    let page = size(px(AREA.wide), px(band.high));
    let (window, view, ..) = open_on(ui, page, [color; 2]);
    let row = [("⌃⇧", "V"), ("⌘", "Tab"), ("⌃⌥⇧⌘", "F1"), ("⇧", "Space"), ("⇧", "Space")];
    let all = row.map(|(signs, text)| popup(signs, text)).to_vec();
    let update = |_, window: &mut Window, cx: &mut gpui::App| {
        view.update(cx, |view, cx| view.add(all, style, true, band, window, cx));
    };
    ui.cx.update_window(window, update).expect("the window is open");
    let image = ui.cx.capture_screenshot(window).expect("it draws");
    let _ = ui.cx.update_window(window, |_, window, _| window.remove_window());
    image
}

/// Panel and popup together, as the user has them: what is clear in the window
/// of the popup leaves the panel as it is, to the last pixel.
pub fn over_the_panel(ui: &mut Ui) {
    let look =
        "[look]\ntheme = \"neo-brutalism\"\nmode = \"dark\"\ndensity = \"roomy\"\nsize = 20\n";
    let mut own = Ui::open(&format!("{look}{}", demo::CONFIG), PAGE);
    own.keys("right down");
    let below = own.image();
    let scale = below.width() as f32 / AREA.wide;
    let style = |place| Style { place, theme: Some(Named::NeoBrutalist), ..Style::default() };
    use navgator_core::popup::Place::*;
    let mut all = [TopLeft, Top, TopRight, Left, Center, Right, BottomLeft, Bottom, BottomRight]
        .map(|place| (format!("place-{place:?}"), style(place)))
        .to_vec();
    all.extend(
        [50, 100, 200, 400].map(|size| (format!("size-{size}"), Style { size, ..style(Bottom) })),
    );
    let stack = Style { stack: true, size: 150, offset: Some(30), ..style(TopRight) };
    all.push(("stack".to_string(), stack));
    let shots = std::env::var_os("NAVGATOR_SHOTS").map(std::path::PathBuf::from);
    if shots.is_none() {
        // Enough to see that nothing else is drawn, and that a side is a side.
        let some = ["place-TopLeft", "place-Bottom", "place-Right"];
        all.retain(|(name, _)| some.contains(&name.as_str()));
    }
    for (name, style) in all {
        let band = Band::new(&style, AREA);
        let [black, white] = [0x000000, 0xFFFFFF].map(|color| alone(ui, &style, band, color));
        let mut both = below.clone();
        let top = (band.top * scale).round() as i64;
        let (mut inked, mut left) = (0, (black.width(), 0));
        for (x, y, dark) in black.enumerate_pixels() {
            let light = white.get_pixel(x, y);
            // On black there is only the popup, and on white what shines through.
            let clear = light[0].saturating_sub(dark[0]);
            if clear < 255 {
                inked += 1;
                left = (left.0.min(x), left.1.max(x));
            }
            let at = i64::from(y) + top;
            if at < 0 || at >= i64::from(both.height()) {
                continue;
            }
            let pixel = both.get_pixel_mut(x, at as u32);
            for channel in 0..3 {
                let through = u32::from(pixel[channel]) * u32::from(clear) / 255;
                pixel[channel] = (u32::from(dark[channel]) + through).min(255) as u8;
            }
        }
        assert!(inked > 0, "{name} shows");
        let from_right = black.width() - 1 - left.1;
        let edge = (24. * scale) as u32;
        // The shadow goes 3 further to the right.
        let shadow = (3. * scale * style.scale()).ceil() as u32 + 1;
        match name.as_str() {
            "place-TopLeft" => assert!(left.0.abs_diff(edge) <= 1, "{left:?}"),
            "place-Bottom" => assert!(left.0.abs_diff(from_right) <= shadow, "{left:?}"),
            "place-Right" => assert!(from_right.abs_diff(edge) <= shadow, "{left:?}"),
            _ => {}
        }
        let wide = left.1 - left.0;
        assert!(
            style.size > 200 || wide < black.width() * 9 / 10,
            "{name}: no line from side to side"
        );
        if let Some(folder) = &shots {
            both.save(folder.join(format!("over-{name}.png"))).expect("written");
        }
    }
    ui.fresh();
}
