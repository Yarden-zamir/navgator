//! Notes and snippets: folders of Markdown files. Each file is one, so any
//! editor and any sync works with them.

use super::{hands, paste, shelf, unknown};
use crate::paths;
use navgator_core::{
    item::{Icon, Item, ItemId, Tier},
    plugin::{
        self, typed, Action, Batch, Effect, Field, FieldKind, Info, Kind, Outcome, Plugin, Reading,
        Scan, Sink, Step, Values,
    },
    problem::Problem,
    sync::Held,
};
use navgator_product::flag;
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

/// What tells the two sorts apart.
struct Sort {
    id: &'static str,
    name: &'static str,
    about: &'static str,
    sign: &'static str,
    kind: &'static str,
    title: &'static str,
    /// Of a paste. A note is something to work on, and a snippet to paste.
    rank: i32,
    /// They have a shelf, and a first line that is their name.
    is_note: bool,
}

const NOTES: Sort = Sort {
    id: "notes",
    name: "Notes",
    about: "Your notes, one file each (*.md or *.txt). Your editor opens them",
    sign: "\u{f249}",
    kind: "note",
    title: "Note",
    rank: 500,
    is_note: true,
};

const SNIPPETS: Sort = Sort {
    id: "snippets",
    name: "Snippets",
    about: "Texts that you paste often, one file each (*.md or *.txt)",
    sign: "\u{f15c}",
    kind: "snippet",
    title: "Snippet",
    rank: 1000,
    is_note: false,
};

pub struct Texts {
    sort: Sort,
    /// Without a setting.
    usual: PathBuf,
    settings: Mutex<Settings>,
}

impl Texts {
    pub fn notes(config: &Path) -> Self {
        Self::of(NOTES, config)
    }

    pub fn snippets(config: &Path) -> Self {
        Self::of(SNIPPETS, config)
    }

    fn of(sort: Sort, config: &Path) -> Self {
        Self { usual: config.join(sort.id), sort, settings: Mutex::default() }
    }

    fn name_of(&self, path: &str) -> ItemId {
        ItemId::new(format!("{}:{path}", self.sort.kind))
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
        let text = paths::text(path, LARGEST).ok()?;
        let (head, body) = split(&text);
        let stem = path.file_stem()?.to_string_lossy();
        let own = head.lines().find_map(|line| line.strip_prefix("name:"));
        let own = own.map(|name| name.trim().trim_matches('"').to_string());
        let first = body.lines().map(|line| line.trim_start_matches('#').trim());
        let first = first
            .into_iter()
            .find(|line| !line.is_empty())
            .map(|line| line.chars().take(90).collect());
        let name = own.or(first.filter(|_| self.sort.is_note));
        let name = name.unwrap_or_else(|| stem.into_owned());
        let place = path.to_string_lossy().into_owned();
        let mut item = Item::new(self.name_of(&place), self.sort.kind, name);
        item.path = Some(place);
        item.flags.insert(flag::FILE.to_string());
        item.changed = Some(about.mtime());
        item.icon = Icon::glyph(self.sort.sign);
        let holds = body.chars().take(FINDABLE).collect::<String>();
        item.add_fact("holds", holds);
        if !self.sort.is_note {
            (item.aside, item.tier) = (true, Tier::Mine);
        }
        Some(item)
    }

    fn make(&self, values: &Values) -> Result<Outcome, Problem> {
        let name = typed(values, "name");
        let no = || Problem::new(format!("Cannot make the {}", self.sort.kind));
        if name.is_empty() || name.contains('/') || name.starts_with('.') {
            return Err(no().because("It needs a name without / that does not start with a dot"));
        }
        let folder = self.folder();
        fs::create_dir_all(&folder).map_err(|error| no().because(error))?;
        let path = folder.join(format!("{name}.md"));
        let file = OpenOptions::new().write(true).create_new(true).open(&path);
        let mut file = file.map_err(|error| no().because(error))?;
        let text = values.get("text").map_or("", String::as_str);
        let start = if self.sort.is_note { format!("# {name}\n\n") } else { String::new() };
        write!(file, "{start}{text}").map_err(|error| no().because(error))?;
        let path = path.to_string_lossy().into_owned();
        Ok(Outcome::say(format!("Made {name}")).select(self.name_of(&path)).changed([path]))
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
        let Sort { id, name, about, sign, kind, title, .. } = self.sort;
        let mut settings = json!(schemars::schema_for!(Settings));
        settings["properties"]["folder"]["description"] = format!(
            "The folder with the files (*.md and *.txt below 1 MiB). Without one, it is {}",
            paths::show(&self.usual)
        )
        .into();
        let info = Info::new(id, name, Icon::glyph(sign)).about(about);
        let info = info.brings([Kind::new(kind, title, "")]).private();
        Info { settings: Some(settings), ..info }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        *self.settings.held() = plugin::settings(self.sort.id, settings)?;
        Ok(())
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        sink.list(self.items().map(|items| {
            if !self.sort.is_note {
                return items;
            }
            let about = format!("In {}", paths::show(&self.folder()));
            shelf("notes:all", self.sort.name, Icon::glyph(self.sort.sign), about, items)
        }));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.kind != self.sort.kind {
            return Vec::new();
        }
        hands(self.sort.rank).to_vec()
    }

    fn creators(&self, _: Option<&Item>) -> Vec<Action> {
        let label = format!("New {}", self.sort.kind);
        let name = Field::new("name", "Name", FieldKind::Text).required().takes([Reading::NAME]);
        let text = Field::new("text", "Text", FieldKind::Text);
        vec![Action::new("new", &label, "\u{f249}").rank(-30).stay().fields([name, text])]
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        if action == "new" {
            return sink.finish(self.make(values));
        }
        let path = item.and_then(|item| item.path.as_deref());
        let text = path.ok_or_else(unknown).and_then(|path| {
            paths::text(path.as_ref(), LARGEST)
                .map_err(|error| Problem::new("The file is gone").because(error))
        });
        sink.finish(text.map(|text| match action {
            "open" => Effect::launch("/usr/bin/open", [path.unwrap_or_default()]),
            _ => paste(split(&text).1.trim_end(), action == "paste"),
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{acts, brings, runs};

    #[test]
    fn a_file_is_a_note_or_a_snippet() {
        let folder = tempfile::tempdir().expect("a folder");
        let (notes, snippets) = (Texts::notes(folder.path()), Texts::snippets(folder.path()));
        assert_eq!(brings(&snippets, None), [], "no folder is no mistake");
        let make = |name: &str| {
            let text = [("name", name), ("text", "high at noon")];
            notes.make(&plugin::values(text))
        };
        make("Tides").expect("made");
        for name in ["Tides", "../x", ".x", ""] {
            assert!(make(name).is_err(), "it never writes over one or elsewhere: {name:?}");
        }
        let [shelf, note] = &brings(&notes, None)[..] else { panic!("a shelf and a note") };
        assert_eq!((note.name.as_str(), note.parent.as_ref()), ("Tides", Some(&shelf.id)));
        assert!(note.is_file(), "its preview is the text");
        assert!(note.fact("holds").expect("a text").contains("noon"));

        // The head of a snippet is not pasted.
        fs::create_dir(folder.path().join("snippets")).expect("a folder");
        for (file, text, name, body) in [
            (
                "x.md",
                "---\nname: \"Greeting\"\non: 1\n---\nAhoy\nthere\n",
                "Greeting",
                "Ahoy\nthere",
            ),
            ("x.md", "Ahoy --- there", "x", "Ahoy --- there"),
        ] {
            fs::write(folder.path().join("snippets").join(file), text).expect("written");
            let [item] = &brings(&snippets, None)[..] else { panic!("a snippet") };
            assert_eq!(
                (item.name.as_str(), item.aside, &*acts(&snippets, item)),
                (name, true, "paste copy")
            );
            let done = runs(&snippets, Some(item), "paste").expect("it works");
            assert_eq!(done, paste(body, true).into());
        }
    }
}
