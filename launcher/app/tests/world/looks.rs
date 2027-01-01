//! A plugin with every kind of preview.

use super::Handle;
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Node, Row, Span, Tone},
    item::{Icon, Item, ItemId, Site},
    plugin::{Action, Info, Load, Outcome, Plugin, Sink, Step, Tab, Values},
};
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
};

pub struct Looks(pub Handle);

const SHOT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="640" height="240" viewBox="0 0 640 240"><rect width="640" height="240" fill="#0b4f6c"/><path d="M0 150 Q80 90 160 150 T320 150 T480 150 T640 150 V240 H0Z" fill="#20bf9f"/><circle cx="520" cy="60" r="28" fill="#fbe5a2"/></svg>"##;

/// Of this run alone: the picture in the README, and the websites of the app.
pub fn folder() -> PathBuf {
    std::env::temp_dir().join(format!("navgator-looks-{}", std::process::id()))
}

fn picture() -> String {
    let path = folder().join("shot.svg");
    if !path.exists() {
        std::fs::create_dir_all(folder()).expect("a folder");
        std::fs::write(&path, SHOT).expect("writable");
    }
    path.to_string_lossy().into_owned()
}

/// A small website on this Mac.
pub fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut bytes = [0; 4096];
            let read = stream.read(&mut bytes).unwrap_or(0);
            let missing = bytes[..read].starts_with(b"GET /missing");
            let status = if missing { "404 Not Found" } else { "200 OK" };
            let body = "<title>tides</title><h1>Tides</h1><input autofocus>";
            // A page that went away hears nothing.
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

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
        let mut hands = self.0.lock();
        let site = |url: &Option<String>, trusted| {
            url.clone().map(|url| Block::Site(Site { url, trusted })).into_iter().collect()
        };
        let blocks = match tab {
            "all" => overview(),
            "readme" => vec![Block::Markdown {
                pictures: Some(folder().to_string_lossy().into_owned()),
                text: README.replace("PICTURE", &picture()),
                base: Some("https://github.com/acorn/tidepool/blob/main/README.md".into()),
            }],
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
            "picture" => vec![Block::Image { icon: Icon::File(picture()) }],
            "site" => site(&hands.site, true),
            "stranger" => site(&hands.stranger, false),
            "fail" => match hands.trouble.clone() {
                Some(trouble) => return sink.done(Err(trouble.try_again())),
                None => vec![Block::note("It works again")],
            },
            _ => return hands.loading.push(sink),
        };
        if !blocks.is_empty() {
            sink.put(Doc::of(blocks));
        }
        sink.done(Ok(()));
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let name = item.map_or("-", |item| &item.name);
        self.0.lock().ran.push(format!("{action} {name}"));
        sink.finish(Ok(Outcome::default()));
    }
}
