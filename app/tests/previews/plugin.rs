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

fn glyph(sign: &str) -> Option<Icon> {
    Some(Icon::Glyph(sign.to_string()))
}

fn span(text: &str, tone: Tone) -> Span {
    Span {
        text: text.to_string(),
        tone,
        bold: false,
    }
}

fn row(sign: &str, text: &str, about: &str, tone: Tone, to: Option<Link>) -> Row {
    Row {
        icon: glyph(sign),
        text: text.to_string(),
        about: Some(about.to_string()),
        tone,
        to,
    }
}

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
    fn blocks(&self) -> Vec<Block> {
        let action = Action {
            id: "worktree".to_string(),
            label: "New worktree".to_string(),
            ..Action::default()
        };
        let item = Link::Item(ItemId::path("/code/acorn/tidepool/moon-phase"));
        let page = Link::Url("https://github.com/acorn/tidepool/pull/12".to_string());
        vec![
            Block::Title {
                text: "Everything at once".to_string(),
            },
            Block::Facts {
                facts: [("\u{e7a8}", "Rust"), ("\u{f005}", "1.8k"), ("\u{f126}", "main")]
                    .map(|(sign, text)| Fact {
                        icon: glyph(sign),
                        text: text.to_string(),
                    })
                    .to_vec(),
            },
            Block::Note {
                text: "Two changes are not committed, and the branch is one behind.".to_string(),
            },
            Block::Lines {
                lines: vec![
                    vec![
                        span("M ", Tone::Yellow),
                        span("src/tides.rs   ", Tone::Plain),
                        span("+12 ", Tone::Good),
                        span("-3", Tone::Bad),
                    ],
                    vec![span("? ", Tone::Quiet), span("notes.md", Tone::Cyan)],
                    vec![Span {
                        bold: true,
                        ..span("a long line that has to go on in the next row because no pane is wide enough for it, however wide the screen of the user may be, and then some more words", Tone::Purple)
                    }],
                ],
            },
            Block::Rows {
                title: Some("Worktrees".to_string()),
                rows: vec![
                    row("\u{e725}", "moon-phase", "2 hours ago", Tone::Plain, Some(item)),
                    row("\u{f407}", "#12 Show the moon", "ready to merge", Tone::Good, Some(page)),
                    row("\u{f00d}", "tests on macOS", "failed", Tone::Bad, None),
                    row(
                        "\u{f067}",
                        "New worktree",
                        "",
                        Tone::Accent,
                        Some(Link::Action(Box::new(action))),
                    ),
                ],
            },
            Block::Tree {
                nodes: vec![
                    node(
                        "src",
                        Some(vec![node("main.rs", None), node("tides.rs", None)]),
                    ),
                    node("web", Some(vec![node("index.ts", None)])),
                    node("Cargo.toml", None),
                    node("README.md", None),
                ],
            },
        ]
    }
}

impl Plugin for Looks {
    fn info(&self) -> Info {
        Info {
            id: "looks".to_string(),
            name: "Looks".to_string(),
            ..Info::default()
        }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        if item.name == "kettle" {
            // The first one, so it is on the screen without a choice.
            return vec![Tab {
                id: "wait".to_string(),
                title: "Servers".to_string(),
                rank: 5,
                load: Load::OnOpen,
                ..Tab::default()
            }];
        }
        if item.name != "tidepool" {
            return Vec::new();
        }
        let tab = |id: &str, title: &str, sign: &str, rank: i32| Tab {
            id: id.to_string(),
            title: title.to_string(),
            icon: glyph(sign),
            rank,
            ..Tab::default()
        };
        vec![
            tab("all", "Overview", "\u{f05a}", 90),
            tab("readme", "README", "\u{f48a}", 80),
            tab("code", "Code", "\u{f121}", 70),
            tab("picture", "Picture", "\u{f03e}", 60),
            Tab {
                promote: true,
                maybe: true,
                ..tab("site", "Website", "\u{f0ac}", 50)
            },
            Tab {
                load: Load::OnConfirm,
                promote: true,
                ..tab("stranger", "Stranger", "\u{f0ac}", 40)
            },
            Tab {
                load: Load::OnOpen,
                ..tab("fail", "Broken", "\u{f0ad}", 30)
            },
            Tab {
                load: Load::OnOpen,
                ..tab("wait", "Slow", "\u{f252}", 20)
            },
        ]
    }

    fn preview(&self, _: &Item, tab: &str, sink: Sink<Doc>) {
        let handle = &self.0;
        let site = |url: &Mutex<Option<String>>, trusted| {
            let url = url.lock().unwrap().clone();
            url.map(|url| Block::Site(Site { url, trusted }))
        };
        let blocks = match tab {
            "all" => handle.blocks(),
            "readme" => {
                let picture = handle.picture.lock().unwrap().clone();
                let folder = picture
                    .rsplit_once('/')
                    .map(|(folder, _)| folder.to_string());
                vec![Block::Markdown {
                    pictures: folder,
                    text: README.replace("PICTURE", &picture),
                    base: Some("https://github.com/acorn/tidepool/blob/main/README.md".into()),
                }]
            }
            "code" => {
                let line = |n: usize| {
                    vec![
                        span(&format!("{n:>4}  "), Tone::Quiet),
                        span("let ", Tone::Purple),
                        span(&format!("tide_{n} = {n};"), Tone::Plain),
                    ]
                };
                vec![Block::Lines {
                    lines: (1..=3000).map(line).collect(),
                }]
            }
            "picture" => vec![Block::Image {
                icon: Icon::File(handle.picture.lock().unwrap().clone()),
            }],
            "site" => site(&handle.site, true).into_iter().collect(),
            "stranger" => site(&handle.stranger, false).into_iter().collect(),
            "fail" if *handle.fails.lock().unwrap() => {
                let problem = Problem::new("No issues").because("GitHub does not answer");
                return sink.done(Err(problem.try_again()));
            }
            "wait" => return handle.waiting.lock().unwrap().push(sink),
            _ => vec![Block::Note {
                text: "It works again".to_string(),
            }],
        };
        if !blocks.is_empty() {
            sink.put(Doc::of(blocks));
        }
        sink.done(Ok(()));
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let name = item.map_or("-", |item| &item.name);
        let ran = format!("{action} {name}");
        self.0.ran.lock().unwrap().push(ran);
        sink.put(Step::Finished(Outcome::default()));
        sink.done(Ok(()));
    }
}
