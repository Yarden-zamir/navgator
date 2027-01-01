//! How it looks: sizes, themes and the eyes.

use super::Check::{self, Do, Walk};
use crate::{Ui, PAGE};
use gpui::{point, px, size};

pub const CHECKS: &[Check] = &[
    // spec: docs/specs/look.md#5
    Walk(
        "zoom goes in steps and stays",
        &[
            ("cmd-= shot:26-zoom", "rem=15.4 written:app.json~1.1"),
            ("cmd-- cmd-- shot:27-zoom-out", "rem=12.6"),
            ("cmd-0 shot:28-zoom-back", "rem=14.0"),
        ],
    ),
    // spec: docs/specs/look.md#4
    Do("themes show at once, cancel and save", themes),
    // spec: docs/specs/look.md#8
    Walk(
        "the eyes follow the work, and the mouse after a click",
        &[
            ("point:900,700 down down down", "eyes^Calm"),
            // They squint at it.
            ("point:24,18 shot:30-eyes-squint", "eyes^Curious on=gravel"),
            ("click:24,18", "on=gravel"),
            ("point:900,700 shot:31-eyes-follow", "eyes^Curious"),
            ("point:24,700", "eyes^Curious"),
            ("wait:9000", "eyes^Calm"),
            ("poke:24,18", "eyes^Dizzy"),
            // The preview has the keyboard.
            ("wait:12000 tab", "eyes^'Calm 1.0 0.0'"),
            ("shift-tab 'zzzz' shot:32-eyes-lost", "eyes^Lost rows="),
            ("wait:121000 shot:33-eyes-asleep", "eyes^Asleep"),
            ("hide:reset show:", "eyes^Calm"),
        ],
    ),
    // spec: docs/specs/look.md#6
    Do("the width of the list can be dragged", drag),
    // spec: docs/specs/look.md#6
    Walk(
        "the wide preview and the narrow window",
        &[
            ("cmd-shift-enter shot:34-wide", "wide=yes pane=preview"),
            ("escape", "wide=no pane=list"),
            ("size:480,700 shot:01-narrow tab shot:02-narrow-preview escape 'tide'", "on=tidepool"),
        ],
    ),
    Do("the settings cover the preview", settings_cover),
    Do("the fields below a row look right in every density", densities),
];

fn themes(ui: &mut Ui) {
    let colors = ["cmd-t", "right", "shot:29-themes escape", "cmd-t right enter"].map(|keys| {
        ui.keys(keys);
        ui.tell("surface")
    });
    assert!(colors[0] != colors[1] && colors[2] == colors[0] && colors[3] == colors[1]);
    assert_eq!(ui.tell("look.theme"), "neo-brutalism");
    // The dialog begins with the chosen one, however its id is written.
    ui.keys("config:'[look]\ntheme = \"Console\"'");
    let console = ui.tell("surface");
    ui.keys("cmd-t");
    assert_eq!((ui.tell("surface"), ui.tell("above")), (console, "themes".to_string()));
    ui.walk(&[
        ("escape '>theme console'", "chosen=yes"),
        // One that does not exist says so and still shows something.
        ("escape escape config:'[look]\ntheme = \"nope\"'", "toast~nope"),
    ]);
}

fn drag(ui: &mut Ui) {
    let share = |ui: &mut Ui| ui.with(|shell, _, _| shell.saved.list);
    assert_eq!(share(ui), None);
    let edge = 1280. * 0.38;
    let way = [(edge, 400.), (edge + 20., 400.), (600., 400.), (640., 400.), (640., 790.)];
    // The pointer can be anywhere by the end, such as over the footer.
    ui.drag(&way.map(|(x, y)| point(px(x), px(y))), |_| {});
    let (kept, _) = navgator_panel::shell::Saved::load(&ui.host);
    assert_eq!(kept.list, share(ui), "it is saved");
    assert!(share(ui).is_some_and(|share| (share - 0.5).abs() < 0.01), "{:?}", share(ui));
    ui.again();
}

/// On a wide screen the card leaves room, where the header of the preview showed
/// its buttons.
fn settings_cover(ui: &mut Ui) {
    let colors = |ui: &mut Ui| {
        let image = ui.image();
        let [x, y, wide, high] = [1_640, 6, 80, 26].map(|side| side * image.width() / 1728);
        let area = image::imageops::crop_imm(&image, x, y, wide, high).to_image();
        area.pixels().collect::<std::collections::HashSet<_>>().len()
    };
    ui.keys("size:1728,900");
    assert!(colors(ui) > 1, "the buttons are there");
    ui.keys("cmd-, shot:01-settings-cover");
    assert_eq!(colors(ui), 1, "and the settings cover them");
}

/// Only for who looks at the pictures.
fn densities(_: &mut Ui) {
    for (label, look) in [
        ("compact-dark", "theme = \"tokyo-night\"\nmode = \"dark\"\ndensity = \"compact\""),
        ("roomy-light", "theme = \"quiet\"\nmode = \"light\"\ndensity = \"roomy\""),
    ] {
        let config = format!("[look]\n{look}\n{}", crate::world::CONFIG);
        // So low that the last row has to scroll.
        let mut low = Ui::open(crate::Kind::Demo, &config, size(PAGE.width, px(560.)));
        for (keys, name) in [
            ("cmd-n", "create"),
            ("escape right down ctrl-t", "nested-tags"),
            ("escape cmd-down ctrl-t", "last-tags"),
            ("escape cmd-shift-n", "last-note"),
        ] {
            low.keys(&format!("{keys} shot:round2-{label}-{name}"));
        }
    }
}
