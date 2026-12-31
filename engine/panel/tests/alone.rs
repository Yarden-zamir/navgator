//! The engine without navgator: another product with one plugin, and one with
//! none. Nothing here may come from the launcher. No test can show a window.

mod window;

use gpui::{px, size};
use navgator_core::{
    command::Command,
    config::FILE,
    doc::{Block, Doc},
    host::Host,
    item::{Item, ItemId},
    list::Row,
    memory::Memory,
    plugin::{
        Action, Batch, Field, FieldKind, Info, Kind, Outcome, Plugin, Reading, Scan, Sink, Step,
        Tab, Values,
    },
    product::Product,
    world::Place,
};
use navgator_panel::{platform, shell::Overlay};
use std::sync::{Arc, Mutex};
use window::Window;

const HARBOR: Product = Product {
    name: "Harbor",
    id: "harbor",
    about: "every boat, one key away",
    defaults: "[[sources]]\nplugin = \"boats\"\n[[rules]]\nwhen = \"is:sunk\"\nhide = true\n",
    takes: "the name or the number of a boat",
    ..Product::BARE
};

/// What it did, in order.
type Log = Arc<Mutex<Vec<String>>>;

struct Boats(Log);

impl Plugin for Boats {
    fn info(&self) -> Info {
        Info {
            id: "boats".to_string(),
            name: "Boats".to_string(),
            source: Some(serde_json::json!({ "type": "object" })),
            kinds: vec![Kind::new("boat", "Boat", "B").picture("B")],
            names: vec!["skipper".to_string()],
            ..Info::default()
        }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let boat = |name: &str, skipper: &str, flag: &str| {
            let mut boat = Item::new(ItemId::new(format!("boat:{name}")), "boat", name);
            boat.facts.insert("skipper".to_string(), skipper.to_string());
            boat.flags.extend((!flag.is_empty()).then(|| flag.to_string()));
            boat
        };
        let boats =
            [boat("Kittiwake", "maren", ""), boat("Dunlin", "olav", ""), boat("Auk", "", "sunk")];
        sink.put(Batch::Put(boats.to_vec()));
        sink.put(Batch::Complete);
        sink.done(Ok(()));
    }

    fn tabs(&self, _: &Item) -> Vec<Tab> {
        vec![Tab::new("log", "Log", "L")]
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        self.0.lock().unwrap().push(format!("preview {}", item.name));
        sink.put(Doc::of([Block::Title { text: item.name.clone() }]));
        sink.done(Ok(()));
    }

    fn actions(&self, _: &Item) -> Vec<Action> {
        vec![Action::new("sail", "Set sail", "S").rank(100)]
    }

    fn creators(&self, _: Option<&Item>) -> Vec<Action> {
        let number = Field::new("number", "Number", FieldKind::Text).takes(["number"]);
        let name = Field::new("name", "Name", FieldKind::Text).takes([Reading::NAME]);
        vec![
            Action::new("build", "Build", "").fields([name]),
            Action::new("charter", "Charter", "").fields([number]),
        ]
    }

    fn reads(&self, text: &str) -> Option<Reading> {
        text.parse::<u32>().ok().map(|_| Reading::new(Some("Number"), &["number"]))
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let name = item.map_or("", |item| &item.name);
        self.0.lock().unwrap().push(format!("{action} {name}"));
        sink.finish(Ok(Outcome::default()));
    }
}

fn open(product: &'static Product, plugins: Vec<Arc<dyn Plugin>>) -> Window {
    let world = Memory::new(|job| job()).of(product).with(Place::Config, FILE, "");
    Window::open(Host::start(Arc::new(world), plugins), size(px(1000.), px(640.)), |_| {})
}

fn rows(ui: &mut Window) -> Vec<String> {
    ui.with(|shell, _, cx| {
        let list = shell.list.read(cx);
        let rows = (0..list.lines.len()).filter_map(|at| match list.row(at) {
            Some(Row::Item(row)) => Some(list.catalog.entries[row.entry].item.name.clone()),
            _ => None,
        });
        rows.collect()
    })
}

// spec: docs/specs/engine.md#3
// spec: docs/specs/plugins.md#11
fn another_product_finds_shows_and_does_its_own() {
    let log = Log::default();
    let mut ui = open(&HARBOR, vec![Arc::new(Boats(Arc::clone(&log)))]);
    let mut all = rows(&mut ui);
    all.sort();
    assert_eq!(all, ["Dunlin", "Kittiwake"], "its defaults count, also its rules");
    ui.text("kitwa");
    assert_eq!(rows(&mut ui), ["Kittiwake"], "letters in order find a name");
    ui.keys("cmd-a");
    ui.text("olav");
    assert_eq!(rows(&mut ui), ["Dunlin"], "a fact can be a name too");
    ui.image();
    assert!(log.lock().unwrap().iter().any(|line| line == "preview Dunlin"));
    ui.keys("enter");
    assert_eq!(log.lock().unwrap().last().map(String::as_str), Some("sail Dunlin"));
}

// spec: docs/specs/engine.md#3
fn its_plugin_says_what_a_text_is() {
    let mut ui = open(&HARBOR, vec![Arc::new(Boats(Log::default()))]);
    ui.command(Command::Create);
    let mut chosen = |text: &str| {
        ui.keys("cmd-a");
        ui.text(text);
        ui.image();
        ui.with(|shell, _, _| match &shell.overlay {
            Some(Overlay::Form(form)) => form.job.action.id.clone(),
            _ => panic!("the sheet shows"),
        })
    };
    assert_eq!(chosen("Petrel"), "build");
    assert_eq!(chosen("42"), "charter");
}

// spec: docs/specs/engine.md#4
fn without_a_plugin_it_opens_and_says_where_to_look() {
    let mut ui = open(&Product::BARE, Vec::new());
    assert!(rows(&mut ui).is_empty() && ui.host.catalog().sources.is_empty());
    ui.image();
    ui.text("anything");
    ui.image();
    ui.keys("escape");
    ui.command(Command::Settings);
    ui.image();
    assert!(ui.with(|shell, _, _| matches!(shell.overlay, Some(Overlay::Settings(_)))));
}

fn main() {
    // First of all: no test may touch the screen, the clipboard or a program.
    platform::stay_offscreen();
    another_product_finds_shows_and_does_its_own();
    its_plugin_says_what_a_text_is();
    without_a_plugin_it_opens_and_says_where_to_look();
    println!("3 checks of the engine alone passed");
    // The offscreen platform keeps threads that never end.
    std::process::exit(0);
}
