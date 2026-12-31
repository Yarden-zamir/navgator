//! Notes and snippets: folders of Markdown files. Each file is one, so any
//! editor and any sync works with them.

use super::{hands, paste, plain, unknown};
use crate::paths;
use navgator_core::{
    item::{Icon, Item, ItemId, Tier},
    plugin::{
        Action, Batch, Effect, Field, FieldKind, Info, Kind, Outcome, Plugin, Reading, Scan, Sink,
        Step, Values,
    },
    problem::Problem,
    sync::Held,
};
use navgator_product::{flag, kind};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Nobody writes a longer one by hand.
const LARGEST: u64 = 1 << 20;
const FINDABLE: usize = 4_000;

#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    /// The folder with the files, such as ~/Documents/Notes
    folder: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Notes,
    Snippets,
}

pub struct Texts {
    sort: Sort,
    /// Without a setting.
    usual: PathBuf,
    settings: Mutex<Settings>,
}

impl Texts {
    pub fn notes(config: &Path) -> Self {
        Self { sort: Sort::Notes, usual: config.join("notes"), settings: Mutex::default() }
    }

    pub fn snippets(config: &Path) -> Self {
        Self { sort: Sort::Snippets, usual: config.join("snippets"), settings: Mutex::default() }
    }

    fn id(&self) -> &'static str {
        if self.sort == Sort::Notes {
            "notes"
        } else {
            "snippets"
        }
    }

    fn kind(&self) -> &'static str {
        if self.sort == Sort::Notes {
            "note"
        } else {
            "snippet"
        }
    }

    fn folder(&self) -> PathBuf {
        let own = self.settings.held().folder.as_deref().and_then(paths::full);
        own.unwrap_or_else(|| self.usual.clone())
    }

    fn items(&self) -> Result<Vec<Item>, Problem> {
        let folder = self.folder();
        let entries = paths::entries(&folder).map_err(|error| {
            Problem::new(format!("Cannot read {}", paths::show(&folder))).because(error)
        })?;
        let files = entries.into_iter().map(|entry| entry.path());
        let files =
            files.filter(|path| path.extension().is_some_and(|end| end == "md" || end == "txt"));
        Ok(files.filter_map(|path| self.item(&path)).collect())
    }

    fn item(&self, path: &Path) -> Option<Item> {
        let about =
            fs::metadata(path).ok().filter(|about| about.is_file() && about.len() < LARGEST)?;
        let text = fs::read_to_string(path).ok()?;
        let (head, body) = split(&text);
        let stem = path.file_stem()?.to_string_lossy();
        let own = head.lines().find_map(|line| line.strip_prefix("name:"));
        let own = own.map(|name| name.trim().trim_matches('"').to_string());
        let first = body.lines().map(|line| line.trim_start_matches('#').trim());
        let first = first
            .into_iter()
            .find(|line| !line.is_empty())
            .map(|line| line.chars().take(90).collect());
        let name = own.or(first.filter(|_| self.sort == Sort::Notes));
        let mut item = Item::new(
            ItemId::new(format!("{}:{}", self.kind(), path.display())),
            self.kind(),
            name.unwrap_or_else(|| stem.into_owned()),
        );
        item.path = Some(path.to_string_lossy().into_owned());
        item.flags.insert(flag::FILE.to_string());
        item.changed = Some(about.mtime());
        let sign = if self.sort == Sort::Notes { "\u{f249}" } else { "\u{f15c}" };
        item.icon = Icon::glyph(sign);
        let holds = body.chars().take(FINDABLE).collect::<String>();
        item.facts.insert("holds".to_string(), holds);
        match self.sort {
            Sort::Notes => item.parent = Some(ItemId::new("notes:all")),
            Sort::Snippets => (item.aside, item.tier) = (true, Tier::Mine),
        }
        Some(item)
    }

    fn make(&self, values: &Values) -> Result<Outcome, Problem> {
        let name = values.get("name").map_or("", |name| name.trim());
        let no = || Problem::new(format!("Cannot make the {}", self.kind()));
        if name.is_empty() || name.contains('/') || name.starts_with('.') {
            return Err(no().because("It needs a name without / that does not start with a dot"));
        }
        let folder = self.folder();
        fs::create_dir_all(&folder).map_err(|error| no().because(error))?;
        let path = folder.join(format!("{name}.md"));
        let file = OpenOptions::new().write(true).create_new(true).open(&path);
        let mut file = file.map_err(|error| no().because(error))?;
        let text = values.get("text").map_or("", String::as_str);
        let start = if self.sort == Sort::Notes { format!("# {name}\n\n") } else { String::new() };
        write!(file, "{start}{text}").map_err(|error| no().because(error))?;
        let path = path.to_string_lossy().into_owned();
        let id = ItemId::new(format!("{}:{path}", self.kind()));
        Ok(Outcome::say(format!("Made {name}")).select(id).changed([path]))
    }
}

/// What stands between two lines of `---` at the start, and the rest.
fn split(text: &str) -> (&str, &str) {
    let inside = text.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---"));
    inside.map_or(("", text), |(head, body)| {
        (head, body.trim_start_matches('-').trim_start_matches('\n'))
    })
}

impl Plugin for Texts {
    fn info(&self) -> Info {
        let notes = self.sort == Sort::Notes;
        let (name, about, sign) = match notes {
            true => (
                "Notes",
                "Your notes, one file each (*.md or *.txt). Your editor opens them",
                "\u{f249}",
            ),
            false => (
                "Snippets",
                "Texts that you paste often, one file each (*.md or *.txt)",
                "\u{f15c}",
            ),
        };
        let mut settings = json!(schemars::schema_for!(Settings));
        settings["properties"]["folder"]["description"] = format!(
            "The folder with the files (*.md and *.txt below 1 MiB). Without one, it is {}",
            paths::show(&self.usual)
        )
        .into();
        Info {
            id: self.id().to_string(),
            name: name.to_string(),
            about: about.to_string(),
            icon: Icon::glyph(sign),
            source: plain(),
            settings: Some(settings),
            kinds: vec![Kind::new(self.kind(), if notes { "Note" } else { "Snippet" }, "")],
            private: true,
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let name = format!("[plugins.{}] is wrong", self.id());
        let settings = serde_json::from_value::<Option<Settings>>(settings.clone())
            .map_err(|error| Problem::new(name).because(error))?;
        *self.settings.held() = settings.unwrap_or_default();
        Ok(())
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        sink.done(self.items().map(|mut items| {
            if self.sort == Sort::Notes {
                let mut shelf = Item::new(ItemId::new("notes:all"), kind::SHELF, "Notes");
                shelf.icon = Icon::glyph("\u{f249}");
                shelf.about = Some(format!("In {}", paths::show(&self.folder())));
                items.insert(0, shelf);
            }
            sink.put(Batch::Put(items));
            sink.put(Batch::Complete);
        }));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.kind != self.kind() {
            return Vec::new();
        }
        // A note is something to work on, and a snippet something to paste.
        hands(if self.sort == Sort::Notes { 500 } else { 1000 }).to_vec()
    }

    fn creators(&self, _: Option<&Item>) -> Vec<Action> {
        let label = if self.sort == Sort::Notes { "New note" } else { "New snippet" };
        let name = Field::new("name", "Name", FieldKind::Text).required().takes([Reading::NAME]);
        let text = Field::new("text", "Text", FieldKind::Text);
        vec![Action::new("new", label, "\u{f249}").rank(-30).stay().fields([name, text])]
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        if action == "new" {
            return sink.finish(self.make(values));
        }
        let path = item.and_then(|item| item.path.as_deref());
        let text = path.ok_or_else(unknown).and_then(|path| {
            fs::read_to_string(path)
                .map_err(|error| Problem::new("The file is gone").because(error))
        });
        sink.finish(text.map(|text| match action {
            "open" => Outcome::default().then(Effect::Launch {
                program: "/usr/bin/open".to_string(),
                args: vec![path.unwrap_or_default().to_string()],
                folder: None,
            }),
            _ => paste(split(&text).1.trim_end(), action == "paste"),
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_a_note_with_its_first_line() {
        let folder = tempfile::tempdir().expect("a folder");
        let notes = Texts::notes(folder.path());
        assert_eq!(notes.items(), Ok(Vec::new()), "no folder is no mistake");
        let value = |name: &str, text: &str| {
            Values::from([
                ("name".to_string(), name.to_string()),
                ("text".to_string(), text.to_string()),
            ])
        };
        notes.make(&value("Tides", "high at noon")).expect("made");
        assert!(notes.make(&value("Tides", "")).is_err(), "it never writes over one");
        assert!(notes.make(&value("../x", "")).is_err());
        let items = notes.items().expect("readable");
        assert_eq!((items.len(), items[0].name.as_str()), (1, "Tides"));
        assert!(items[0].is_file(), "its preview is the text");
        assert!(items[0].fact("holds").expect("a text").contains("noon"));
    }

    #[test]
    fn the_head_of_a_snippet_is_not_pasted() {
        let folder = tempfile::tempdir().expect("a folder");
        let snippets = Texts::snippets(folder.path());
        let path = folder.path().join("snippets");
        fs::create_dir_all(&path).expect("a folder");
        fs::write(path.join("x.md"), "---\nname: \"Greeting\"\nenabled: true\n---\nAhoy\nthere\n")
            .expect("written");
        let item = snippets.items().expect("readable").remove(0);
        assert_eq!(item.name, "Greeting");
        assert!(item.aside);
        assert_eq!(split("---\nname: a\n---\nAhoy\n").1, "Ahoy\n");
        assert_eq!(split("Ahoy --- there"), ("", "Ahoy --- there"));
    }
}
