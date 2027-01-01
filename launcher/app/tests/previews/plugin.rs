//! A plugin with every kind of preview.

use navgator_core::{
    doc::{Block, Doc, Fact, Link, Node, Row, Span, Tone},
    item::{Icon, Item, ItemId, Site},
    plugin::{Action, Info, Load, Outcome, Plugin, Sink, Step, Tab, Values},
    problem::Problem,
};
use std::sync::{Arc, Mutex};

/// What the checks steer and look at.
#[derive(Clone, Default)]
pub struct Handle {
    /// The website of the tab that wants to come to the front.
    pub site: Arc<Mutex<Option<String>>>,
    /// A website of a stranger.
    pub stranger: Arc<Mutex<Option<String>>>,
    pub fails: Arc<Mutex<bool>>,
    pub ran: Arc<Mutex<Vec<String>>>,
    pub picture: Arc<Mutex<String>>,
    /// Previews that wait for the check to answer.
    pub waiting: Arc<Mutex<Vec<Sink<Doc>>>>,
}

pub struct Looks(pub Handle);

/// Where a row of the overview leads.
pub const PAGE: &str = "https://github.com/acorn/tidepool/pull/12";

fn node(name: &str, children: Option<Vec<Node>>) -> Node {
    Node {
        name: name.to_string(),
        path: None,
        folder: children.is_some(),
        children: children.unwrap_or_default(),
    }
}

const README: &str = r##"<p align="center"><img src="PICTURE" width="320"></p>

# Tidepool

Realtime **tide charts** for *small harbours*. See [the map](https://example.com/map)
or [the guide](docs/guide.md), or run `tide --help`.

![tracker](https://tracker.example/pixel.png)

## Install

```sh
brew install tidepool   # one line
tide watch --port 4000
```

1. Pick a harbour
2. Wait for the water
   - high
   - low

> The sea does not wait.

| Harbour | High | Low |
| --- | ---: | ---: |
| North | 04:12 | 10:31 |
| South | 04:40 | 11:02 |

- [x] charts
- [ ] storms
"##;

impl Handle {
    /// Answer the preview that waited last.
    pub fn answer(&self, doc: Option<Doc>) {
        let sink = self.waiting.lock().unwrap().pop().expect("it waits");
        if let Some(doc) = doc {
            sink.put(doc);
        }
        sink.done(Ok(()));
    }
}

fn overview() -> Vec<Block> {
    let item = Link::Item(ItemId::path("/code/acorn/tidepool/moon-phase"));
    let action = Link::action(Action::new("worktree", "New worktree", ""));
    let long = "a long line that has to go on in the next row because no pane is wide enough for it, however wide the screen of the user may be, and then some more words";
    let lines = vec![
        vec![
            Span::new("M ", Tone::Yellow),
            Span::new("src/tides.rs   ", Tone::Plain),
            Span::new("+12 ", Tone::Good),
            Span::new("-3", Tone::Bad),
        ],
        vec![Span::new("? ", Tone::Quiet), Span::new("notes.md", Tone::Cyan)],
        vec![Span { bold: true, ..Span::new(long, Tone::Purple) }],
    ];
    let nodes = vec![
        node("src", Some(vec![node("main.rs", None), node("tides.rs", None)])),
        node("web", Some(vec![node("index.ts", None)])),
        node("Cargo.toml", None),
        node("README.md", None),
    ];
    vec![
        Block::title("Everything at once"),
        Block::facts([
            Fact::new("\u{e7a8}", "Rust"),
            Fact::new("\u{f005}", "1.8k"),
            Fact::new("\u{f126}", "main"),
        ]),
        Block::note("Two changes are not committed, and the branch is one behind."),
        Block::Lines { lines },
        Block::rows(
            "Worktrees",
            [
                Row::new("\u{e725}", "moon-phase").about("2 hours ago").to(item),
                Row::new("\u{f407}", "#12 Show the moon")
                    .about("ready to merge")
                    .tone(Tone::Good)
                    .to(Link::url(PAGE)),
                Row::new("\u{f00d}", "tests on macOS").about("failed").tone(Tone::Bad),
                Row::new("\u{f067}", "New worktree").tone(Tone::Accent).to(action),
            ],
        ),
        Block::Tree { nodes },
    ]
}

impl Plugin for Looks {
    fn info(&self) -> Info {
        Info { id: "looks".to_string(), name: "Looks".to_string(), ..Info::default() }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let tab =
            |id: &str, title: &str, sign: &str, rank: i32| Tab::new(id, title, sign).rank(rank);
        match item.name.as_str() {
            "tidepool" => vec![
                tab("all", "Overview", "\u{f05a}", 90),
                tab("readme", "README", "\u{f48a}", 80),
                tab("code", "Code", "\u{f121}", 70),
                tab("picture", "Picture", "\u{f03e}", 60),
                Tab { promote: true, ..tab("site", "Website", "\u{f0ac}", 50).maybe() },
                Tab {
                    promote: true,
                    ..tab("stranger", "Stranger", "\u{f0ac}", 40).load(Load::OnConfirm)
                },
                tab("fail", "Broken", "\u{f0ad}", 30).load(Load::OnOpen),
                tab("wait", "Slow", "\u{f252}", 20).load(Load::OnOpen),
            ],
            // The first one, so it is on the screen without a choice.
            "kettle" => vec![tab("wait", "Servers", "", 5).load(Load::OnOpen)],
            _ => Vec::new(),
        }
    }

    fn preview(&self, _: &Item, tab: &str, sink: Sink<Doc>) {
        let handle = &self.0;
        let site = |url: &Mutex<Option<String>>, trusted| {
            let url = url.lock().unwrap().clone();
            url.map(|url| Block::Site(Site { url, trusted }))
        };
        let blocks = match tab {
            "all" => overview(),
            "readme" => {
                let picture = handle.picture.lock().unwrap().clone();
                let folder = picture.rsplit_once('/').map(|(folder, _)| folder.to_string());
                vec![Block::Markdown {
                    pictures: folder,
                    text: README.replace("PICTURE", &picture),
                    base: Some("https://github.com/acorn/tidepool/blob/main/README.md".into()),
                }]
            }
            "code" => {
                let line = |n: usize| {
                    vec![
                        Span::new(format!("{n:>4}  "), Tone::Quiet),
                        Span::new("let ", Tone::Purple),
                        Span::new(format!("tide_{n} = {n};"), Tone::Plain),
                    ]
                };
                vec![Block::Lines { lines: (1..=3000).map(line).collect() }]
            }
            "picture" => {
                vec![Block::Image { icon: Icon::File(handle.picture.lock().unwrap().clone()) }]
            }
            "site" => site(&handle.site, true).into_iter().collect(),
            "stranger" => site(&handle.stranger, false).into_iter().collect(),
            "fail" if *handle.fails.lock().unwrap() => {
                let problem = Problem::new("No issues").because("GitHub does not answer");
                return sink.done(Err(problem.try_again()));
            }
            "wait" => return handle.waiting.lock().unwrap().push(sink),
            _ => vec![Block::note("It works again")],
        };
        if !blocks.is_empty() {
            sink.put(Doc::of(blocks));
        }
        sink.done(Ok(()));
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let name = item.map_or("-", |item| &item.name);
        self.0.ran.lock().unwrap().push(format!("{action} {name}"));
        sink.finish(Ok(Outcome::default()));
    }
}
