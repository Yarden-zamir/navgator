//! The popup over all apps, here in an offscreen window with a made-up page
//! behind it.

use super::Check::{self, Do};
use crate::{
    save, shots,
    speed::report,
    world::{Handle, Kind, CONFIG},
    Ui, PAGE,
};
use gpui::{
    div, point, prelude::*, px, rgb, size, AnyWindowHandle, Context, Entity, Pixels, ScrollDelta,
    ScrollEvent, Size, Window,
};
use navgator_core::popup::{Ask, Named, Place as At, Popup, Style};
use navgator_core::{command::Command, config::FILE, host::Host, world::Place};
use navgator_demo::Memory;
use navgator_mac::world::Mac;
use navgator_panel::popup::{Area, Band, PopupView};
use navgator_product::PRODUCT;
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

pub const CHECKS: &[Check] = &[
    // spec: docs/specs/popup.md#2,9
    Do("a popup counts, waits and goes", comes_and_goes),
    // spec: docs/specs/popup.md#4,15
    Do("a popup over the panel changes nothing else", over_the_panel),
    // spec: docs/specs/popup.md#14
    // spec: docs/specs/forms.md#11
    // spec: docs/specs/actions.md#15
    // spec: docs/specs/keys-on-screen.md#10
    Do("the keys on the screen turn on and off, and their settings show at once", keys),
    // spec: docs/specs/settings.md#20
    Do("the form of a plugin loses nothing, however it goes", keeps),
    // spec: docs/specs/clipboard.md#5
    Do("what the user passes in the form of the clipboard takes no clip", clips),
];

/// A screen of 13 inches or so, with a Dock.
const AREA: Area = Area { wide: 1280., high: 730., dock: 70. };

/// The popup on these colors, side by side.
struct Page(Entity<PopupView>, [u32; 2]);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let half = |color| div().h_full().flex_1().bg(rgb(color));
        let above = div().absolute().inset_0().child(self.0.clone());
        div().size_full().relative().flex().children(self.1.map(half)).child(above)
    }
}

/// Its window, what is in it and how often it went.
struct Opened {
    window: AnyWindowHandle,
    view: Entity<PopupView>,
    gone: Rc<Cell<usize>>,
}

impl Opened {
    fn new(ui: &mut Ui, page: Size<Pixels>, colors: [u32; 2]) -> Self {
        let gone = Rc::new(Cell::new(0));
        let (count, mut view) = (Rc::clone(&gone), None);
        let window = ui.cx.open_offscreen_window(page, |_, cx| {
            let popup = cx.new(|_| PopupView::new(move |_| count.set(count.get() + 1)));
            view = Some(popup.clone());
            cx.new(|_| Page(popup, colors))
        });
        let window = window.expect("the offscreen window opens").into();
        Self { window, view: view.expect("it is open"), gone }
    }

    /// `⌃⇧+V` is a key with its signs.
    fn add(&self, ui: &mut Ui, keys: &[&str], style: &Style, band: Band) {
        let popup = |key: &&str| {
            let (signs, text) = key.split_once('+').unwrap_or(("", key));
            let signs = signs.chars().map(String::from).collect();
            Popup { signs, text: text.to_string(), note: key.contains(' ') }
        };
        let all = keys.iter().map(popup).collect::<Vec<_>>();
        let quiet = keys.len() > 1;
        let add = |_, window: &mut Window, cx: &mut gpui::App| {
            self.view.update(cx, |view, cx| view.add(all, style, quiet, band, window, cx));
        };
        ui.cx.update_window(self.window, add).expect("the window is open");
    }

    fn image(&self, ui: &mut Ui) -> image::RgbaImage {
        ui.cx.capture_screenshot(self.window).expect("it draws")
    }

    fn close(self, ui: &mut Ui) {
        ui.cx
            .update_window(self.window, |_, window, _| window.remove_window())
            .expect("it is open");
    }
}

/// Over something bright and something dark.
fn both(ui: &mut Ui) -> Opened {
    Opened::new(ui, size(px(900.), px(100.)), [0xF4F4F5, 0x27272A])
}

fn comes_and_goes(ui: &mut Ui) {
    let popup = both(ui);
    let plain = Style::default();
    let band = |style: &Style| Band::new(style, Area { wide: 900., ..AREA });
    let on = |ui: &mut Ui| {
        ui.cx.read(|cx| {
            let shown = popup.view.read(cx).board().shown().iter();
            shown.map(|(one, count)| format!("{}{count}", one.text)).collect::<Vec<_>>().join(" ")
        })
    };
    for key in ["⌘+TAB", "⌘+TAB", "⌘+F1"] {
        popup.add(ui, &[key], &plain, band(&plain));
        ui.wait(Duration::from_millis(1000));
    }
    assert_eq!((&*on(ui), popup.gone.get()), ("TAB2 F11", 0), "each one starts the time anew");
    ui.wait(Duration::from_millis(600));
    assert_eq!((&*on(ui), popup.gone.get()), ("", 1), "nothing is left, and nobody keeps it");
    // The same ones on every look, beside what is short and what is long.
    for (theme, look, mode) in [
        (Some(Named::NeoBrutalist), "quiet", "light"),
        (Some(Named::GlassPill), "quiet", "light"),
        (None, "neo-brutalism", "light"),
        (None, "neo-brutalism", "dark"),
        (None, "catppuccin", "light"),
        (None, "catppuccin", "dark"),
    ] {
        let name = theme.map_or(format!("{look}-{mode}"), |theme| format!("{theme:?}"));
        ui.host.set("look.theme", "look.theme", &look.into()).expect("valid");
        ui.host.set("look.mode", "look.mode", &mode.into()).expect("valid");
        ui.settle();
        let style = Style { theme, ..Style::default() };
        for (keys, end) in [
            (&["F1", "⌃⇧+V", "⌘+Tab", "⌘+Tab", "⌃⌥⇧⌘+Backspace"][..], ""),
            (&["Keys are hidden while you type a password"], "-note"),
            (&["⌘+", "⇧+Space"], "-short"),
        ] {
            for key in keys {
                popup.add(ui, &[key], &style, band(&style));
            }
            if let Some(folder) = shots() {
                save(&popup.image(ui), &folder, &format!("popup-{name}{end}"));
            }
        }
    }
    popup.close(ui);
}

/// The real plugin for the keys.
fn keys(_: &mut Ui) {
    let config = "[[sources]]\nplugin = \"keys\"\n";
    Ui::open(Kind::Keys, config, PAGE).walk(&[
        ("'keys on' shot:01-keys-off enter", "plugins.keys.on=true state:keys:screen=on"),
        ("show: 'keys on' shot:02-keys-on do:settings 'hid level' shot:03-keys-settings", ""),
        ("do:undo", "plugins.keys.on= state:keys:screen="),
    ]);
    let look = "[look]\ntheme = \"neo-brutalism\"\nmode = \"dark\"\n";
    let mut ui = Ui::open(Kind::Keys, &format!("{look}{config}"), PAGE);
    let (send, heard) = std::sync::mpsc::channel();
    let send = std::sync::Mutex::new(send);
    ui.host.on_popup(move |_, ask, style| {
        assert!(matches!(ask, Ask::Sample(all) if !all.is_empty()));
        send.lock().expect("one thread").send(style).expect("the check waits");
    });
    let tried = |ui: &mut Ui, keys: &str| {
        ui.keys(keys);
        let style = heard.try_iter().last().expect("a sample");
        (style.place, style.size, style.offset, style.most)
    };
    let open = "do:settings 'hid level' down down enter shot:01-keys-form";
    assert_eq!(tried(&mut ui, open), (At::Bottom, 100, None, 4), "with the form");
    // What the switch is for is missing at once, and the rest shows as a whole.
    assert_eq!(tried(&mut ui, "down space").3, 7);
    ui.walk(&[
        // Esc gives up, and only twice it is the key. Another key ends the wait.
        ("field:never enter shot:02-keys-form-records escape wait:2000", "plugins.keys.never="),
        ("enter escape a enter", "plugins.keys.never="),
        (
            "escape escape enter cmd-k enter tab backspace",
            "plugins.keys.never='[\"escape\",\"cmd+k\"]'",
        ),
        // An app is no text that waits for an end.
        (
            "field:not_in 'calculat' shot:03-keys-form-apps enter",
            "plugins.keys.not_in='[\"Calculator\"]'",
        ),
        ("field:place", ""),
    ]);
    assert_eq!(tried(&mut ui, "right").0, At::BottomRight);
    assert_eq!(tried(&mut ui, "down right right").1, 150);
    assert_eq!(tried(&mut ui, "down right right").2, Some(10));
    ui.walk(&[
        ("shot:04-keys-form-changed", "plugins.keys.place=bottom-right plugins.keys.size=150"),
        ("", "plugins.keys.offset=10 plugins.keys.shortcuts=false"),
        ("cmd-alt-z", "plugins.keys="),
        // What only looked for an app is no value, so nothing of it stays.
        ("field:not_in 'calculat' escape escape", "toast= plugins.keys="),
    ]);
}

/// However the form goes, all that was changed is in the file and in the form
/// the next time, also the text that nobody waited for.
fn keeps(_: &mut Ui) {
    let open = "do:settings cmd-a 'urandom' down down enter";
    for way in ["escape", "another row", "the cross", "hidden", "quit"] {
        let config = "[[sources]]\nplugin = \"generator\"\n";
        let mut ui = Ui::open(Kind::Generator, config, PAGE);
        ui.keys(&format!("{open} '30' tab"));
        // No time passes until the form is out of sight.
        let window = ui.window;
        ui.cx.simulate_keystrokes(window, "cmd-a");
        ui.cx.simulate_input(window, "!?");
        assert_eq!(ui.tell("plugins.generator.signs"), "", "{way}: the text still waits");
        let before = ui.tell("typed");
        match way {
            "escape" => ui.cx.simulate_keystrokes(window, "escape"),
            "another row" => {
                let delta = ScrollDelta::Pixels(point(px(0.), px(4000.)));
                let position = point(px(900.), px(400.));
                let scroll = ScrollEvent { position, delta, ..ScrollEvent::default() };
                ui.cx.simulate_event(window, scroll);
                ui.image();
                ui.cx.simulate_click(window, point(px(900.), px(90.)), Default::default());
            }
            "quit" => ui.cx.update(gpui::App::shutdown),
            _ => ui.with(|shell, window, cx| {
                let command = if way == "hidden" { Command::Leave } else { Command::Back };
                shell.command(command, window, cx);
            }),
        }
        let saved = |ui: &mut Ui| {
            ["length", "signs"].map(|key| ui.tell(&format!("plugins.generator.{key}")))
        };
        if way == "quit" {
            assert_eq!(saved(&mut ui), ["30", "!?"], "{way}");
            break;
        }
        ui.settle();
        assert_eq!(saved(&mut ui), ["30", "!?"], "{way}");
        ui.keys(if way == "hidden" { "show: section:look" } else { "section:look" });
        ui.keys(open);
        assert_eq!(ui.tell("typed"), before, "{way}");
    }
}

/// The real clipboard with clips of the last months: a form writes each value
/// that the user passes, and nothing brings a clip back.
fn clips(_: &mut Ui) {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() as i64;
    for (config, keys) in [
        // One step behind "For ever" is "A week".
        ("days = 0", "field:days space"),
        ("days = 90", "field:days left left right right"),
        ("most = 500", "field:most '1' wait:700 '000' wait:700"),
        ("most = 500", "field:most backspace backspace wait:700 '00' wait:700"),
    ] {
        let home = tempfile::tempdir().unwrap();
        let at = |name: &str| home.path().join(name);
        let clip = |at: i64| {
            let body = serde_json::json!({ "text": format!("lantern {at}") });
            serde_json::json!({ "id": at.to_string(), "at": now - at * 2 * 86_400, "body": body })
        };
        let all = (0..40).map(clip).collect::<Vec<_>>();
        let file = at("user/clipboard/clips.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let store = serde_json::json!({ "clips": all, "seen": now, "next": 50 });
        std::fs::write(&file, store.to_string()).unwrap();
        let first = |_: &_| Ok(String::new());
        let mac = Mac::at(&PRODUCT, first, at("home"), at("config"), at("user"), at("cache"));
        let mac = Arc::new(mac);
        let config =
            format!("[[sources]]\nplugin = \"clipboard\"\n[plugins.clipboard]\n{config}\n");
        let world = Memory::new(|job| job()).of(&PRODUCT).with(Place::Config, FILE, &config);
        let plugin = Arc::new(navgator_plugins::clipboard::Clipboard::open(&mac));
        let host = Host::start(Arc::new(world), vec![plugin]);
        let mut ui = Ui::on(host, Handle::default(), Kind::Generator, &config, PAGE);
        let has = || std::fs::read_to_string(&file).unwrap().matches("lantern").count();
        ui.keys("do:settings cmd-a 'nspasteboard' down down enter");
        ui.keys(&format!("{keys} do:refresh"));
        assert_eq!(has(), 40, "{config}{keys}");
        // Discard brings all of it back, and the clips never went.
        ui.keys("cmd-alt-z do:refresh");
        assert_eq!(has(), 40, "{config}{keys}, and back");
    }
}

/// Panel and popup together, as the user has them: what is clear in the window
/// of the popup leaves the panel as it is, to the last pixel.
fn over_the_panel(_: &mut Ui) {
    let look =
        "[look]\ntheme = \"neo-brutalism\"\nmode = \"dark\"\ndensity = \"roomy\"\nsize = 20\n";
    let mut ui = Ui::open(Kind::Demo, &format!("{look}{CONFIG}"), PAGE);
    ui.keys("right down");
    let below = ui.image();
    let scale = below.width() as f32 / AREA.wide;
    let style = |place| Style { place, theme: Some(Named::NeoBrutalist), ..Style::default() };
    use At::*;
    // Three are enough to see that nothing else is drawn, and that a side is a
    // side. The others are for who looks at the pictures.
    let mut all = [TopLeft, Bottom, Right].map(|at| (format!("place-{at:?}"), style(at))).to_vec();
    if shots().is_some() {
        let more = [Top, TopRight, Left, Center, BottomLeft, BottomRight];
        all.extend(more.map(|at| (format!("place-{at:?}"), style(at))));
        let sizes = [50, 100, 200, 400];
        all.extend(sizes.map(|size| (format!("size-{size}"), Style { size, ..style(Bottom) })));
        let stack = Style { stack: true, size: 150, offset: Some(30), ..style(TopRight) };
        all.push(("stack".to_string(), stack));
    }
    for (name, style) in all {
        let band = Band::new(&style, AREA);
        // On black there is only the popup, and on white what shines through.
        let [black, white] = [0x000000, 0xFFFFFF].map(|color| {
            let alone = Opened::new(&mut ui, size(px(AREA.wide), px(band.high)), [color; 2]);
            let keys = ["⌃⇧+V", "⌘+Tab", "⌃⌥⇧⌘+F1", "⇧+Space", "⇧+Space"];
            alone.add(&mut ui, &keys, &style, band);
            let image = alone.image(&mut ui);
            alone.close(&mut ui);
            image
        });
        let (mut both, top) = (below.clone(), (band.top * scale).round() as i64);
        let (mut left, mut right) = (black.width(), 0);
        for (x, y, dark) in black.enumerate_pixels() {
            let clear = white.get_pixel(x, y)[0].saturating_sub(dark[0]);
            if clear < 255 {
                (left, right) = (left.min(x), right.max(x));
            }
            let at = u32::try_from(i64::from(y) + top).ok().filter(|at| *at < both.height());
            let Some(at) = at else { continue };
            let pixel = both.get_pixel_mut(x, at);
            for channel in 0..3 {
                let through = u32::from(pixel[channel]) * u32::from(clear) / 255;
                pixel[channel] = (u32::from(dark[channel]) + through).min(255) as u8;
            }
        }
        let (edge, from_right) = ((24. * scale) as u32, black.width() - 1 - right);
        // The shadow goes 3 further to the right.
        let shadow = (3. * scale * style.scale()).ceil() as u32 + 1;
        let stands = match style.place {
            TopLeft => left.abs_diff(edge) <= 1,
            Bottom => left.abs_diff(from_right) <= shadow,
            Right => from_right.abs_diff(edge) <= shadow,
            _ => true,
        };
        assert!(stands, "{name}: {left} to {right}");
        let wide = right - left;
        assert!(
            style.size > 200 || wide < black.width() * 9 / 10,
            "{name}: no line from side to side"
        );
        if let Some(folder) = shots() {
            save(&both, &folder, &format!("over-{name}"));
        }
    }
}

/// How long it takes from the word of a plugin to a frame for the GPU.
pub fn speed() {
    let mut ui = Ui::open(Kind::Demo, CONFIG, PAGE);
    let popup = both(&mut ui);
    let style = Style { theme: Some(Named::NeoBrutalist), ..Style::default() };
    let band = Band::new(&style, Area { wide: 900., ..AREA });
    let times = (1..=300).map(|at| {
        let key = format!("⌃⌥⇧⌘+F{}", at % 12 + 1);
        let start = Instant::now();
        popup.add(&mut ui, &[&key], &style, band);
        start.elapsed()
    });
    report("a popup", times.collect());
}
