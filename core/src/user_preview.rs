//! The previews that the user makes: a website or the output of a program.

use crate::{
    ansi,
    config::{self, Config, UserPreview},
    doc::{Block, Doc, Span},
    item::{kind, Item, Site},
    plugin::{Action, Cancel, Field, FieldKind, Outlook, Suggestion, Values},
    problem::Problem,
    user::{self, fill, Yours},
    world::World,
};
use serde_json::json;

/// The action that adds one to the config.
pub const NEW_PREVIEW: &str = "new-preview";

const SITE: &str = "site";
const PROGRAM: &str = "run";

impl UserPreview {
    fn command(&self, item: &Item) -> Option<Vec<String>> {
        let parts = self.run.iter();
        parts
            .map(|part| fill(part, Some(item), &Values::new()))
            .collect()
    }

    /// The item has everything that the texts ask for.
    pub(crate) fn fits(&self, item: &Item) -> bool {
        match &self.site {
            Some(site) => fill(site, Some(item), &Values::new()).is_some(),
            None => !self.run.is_empty() && self.command(item).is_some(),
        }
    }

    pub(crate) fn look(
        &self,
        item: &Item,
        world: &dyn World,
        cancel: &Cancel,
    ) -> Result<Doc, Problem> {
        let missing = || Problem::new(format!("{} does not fit {}", self.title, item.name));
        if let Some(site) = &self.site {
            let url = fill(site, Some(item), &Values::new()).ok_or_else(missing)?;
            // The user wrote the address, so it may load by itself.
            return Ok(Doc::of([Block::Site(Site { url, trusted: true })]));
        }
        let command = self.command(item).ok_or_else(missing)?;
        let (program, args) = command.split_first().ok_or_else(missing)?;
        // A file has no inside; its program runs in the usual place.
        let folder = item.path.as_deref().filter(|_| item.kind != kind::FILE);
        world
            .output(program, args, folder, cancel)
            .map(|text| show(&text))
    }
}

/// Colors stay colors. A text that starts with a heading is Markdown, and
/// everything else keeps its lines and columns.
fn show(text: &str) -> Doc {
    let text = text.trim_end();
    if text.is_empty() {
        let text = "The program printed nothing".to_string();
        return Doc::of([Block::Note { text }]);
    }
    if let Some(lines) = ansi::lines(text) {
        return Doc::of([Block::Lines { lines }]);
    }
    let start = text.trim_start();
    if start.starts_with("# ") || start.starts_with("## ") {
        let text = text.to_string();
        return Doc::of([Block::Markdown {
            text,
            base: None,
            pictures: None,
        }]);
    }
    let lines = text.lines().map(|line| {
        vec![Span {
            text: line.to_string(),
            ..Span::default()
        }]
    });
    Doc::of([Block::Lines {
        lines: lines.collect(),
    }])
}

/// The form for a new preview, filled in for this item.
pub fn new_preview(item: &Item, program: bool) -> Action {
    let choice = |value: &str, label: &str| Suggestion {
        value: value.to_string(),
        label: label.to_string(),
        ..Suggestion::default()
    };
    let kind = if program { PROGRAM } else { SITE };
    let field = |id: &str, label: &str, hint: &str| Field {
        id: id.to_string(),
        label: label.to_string(),
        hint: hint.to_string(),
        required: true,
        ..Field::default()
    };
    let page = item.url.as_ref().map(|_| "{url}");
    Action {
        plugin: user::ID.to_string(),
        stay: true,
        fields: vec![
            Field {
                kind: FieldKind::Choice(vec![
                    choice(SITE, "A website"),
                    choice(PROGRAM, "What a program prints"),
                ]),
                value: kind.to_string(),
                ..field("kind", "Show", "")
            },
            field("title", "Title", "Such as Logs"),
            Field {
                value: page.unwrap_or_default().to_string(),
                only: Some(("kind".to_string(), SITE.to_string())),
                ..field(SITE, "Address", "Such as https://grafana.example/d/{name}")
            },
            Field {
                only: Some(("kind".to_string(), PROGRAM.to_string())),
                ..field(PROGRAM, "Program", "Such as git log --oneline -20")
            },
            Field {
                kind: FieldKind::Pick,
                value: format!("kind:{}", item.kind),
                required: false,
                ..field("when", "For", "A search. Empty shows it for everything.")
            },
        ],
        ..Action::new(NEW_PREVIEW, "Add a preview", "\u{f067}")
    }
}

/// Searches that find this item, from narrow to wide.
pub(crate) fn places(item: &Item) -> Vec<Suggestion> {
    let place = |value: String, about: &str| Suggestion {
        value,
        about: about.to_string(),
        ..Suggestion::default()
    };
    let mut places = vec![
        place(format!("\"{}\" kind:{}", item.name, item.kind), "This one"),
        place(format!("kind:{}", item.kind), "All of its kind"),
    ];
    if let Some(lang) = item.facts.get("lang") {
        places.push(place(
            format!("lang:{}", lang.to_lowercase()),
            "Its language",
        ));
    }
    let tags = item.tags.iter();
    places.extend(tags.map(|tag| place(format!("#{tag}"), "Its tag")));
    places
}

fn read(values: &Values) -> UserPreview {
    let get = |id: &str| values.get(id).map(|text| text.trim()).unwrap_or_default();
    let site = get("kind") != PROGRAM;
    UserPreview {
        title: get("title").to_string(),
        when: get("when").to_string(),
        site: site.then(|| get(SITE).to_string()),
        run: if site {
            Vec::new()
        } else {
            words(get(PROGRAM))
        },
        ..UserPreview::default()
    }
}

pub(crate) fn outlook(item: Option<&Item>, values: &Values) -> Outlook {
    let preview = read(values);
    let mut outlook = Outlook::default();
    let (field, parts) = match &preview.site {
        Some(site) => (SITE, vec![site.clone()]),
        None => (PROGRAM, preview.run.clone()),
    };
    let filled = parts
        .iter()
        .map(|part| fill(part, item, &Values::new()))
        .collect::<Option<Vec<_>>>();
    match filled {
        Some(filled) => outlook.result = filled.join(" "),
        None => {
            let name = item.map_or("The item", |item| item.name.as_str());
            let wrong = format!("{name} does not have one of the values in braces");
            outlook.wrong.push((field.to_string(), wrong));
        }
    }
    let address = &outlook.result;
    let is_web = address.starts_with("http://") || address.starts_with("https://");
    if preview.site.is_some() && !address.is_empty() && !is_web {
        let wrong = "It starts with http:// or https://".to_string();
        outlook.wrong.push((SITE.to_string(), wrong));
    }
    if item.is_some_and(|item| !config::when(&preview.when).matches(item, Default::default())) {
        let wrong = "This search does not find the selected item".to_string();
        outlook.wrong.push(("when".to_string(), wrong));
    }
    outlook
}

/// The words of a command line. Quotes keep words together.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = None::<String>;
    let mut quote = None;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some(open), ch) if ch == open => quote = None,
            (None, '\'' | '"') => {
                quote = Some(ch);
                word.get_or_insert_default();
            }
            (None | Some('"'), '\\') => {
                word.get_or_insert_default().extend(chars.next());
            }
            (None, ch) if ch.is_whitespace() => words.extend(word.take()),
            (_, ch) => word.get_or_insert_default().push(ch),
        }
    }
    words.extend(word);
    words
}

impl Yours {
    /// Write a new entry at the end of `[[previews]]`.
    pub(crate) fn add_preview(&self, values: &Values) -> Result<String, Problem> {
        let mut preview = read(values);
        if preview.title.is_empty() {
            return Err(Problem::new("The preview needs a title"));
        }
        let name = preview.title.to_lowercase();
        let name = name
            .split(|ch: char| !ch.is_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        self.host()?.edit_config(&mut |text| {
            // From the file: another program can have added one.
            let mut previews = Config::parse(text)?.previews;
            let taken = |id: &str| previews.iter().any(|preview| preview.id == id);
            let mut ids = (1..).map(|number| match number {
                1 => name.clone(),
                number => format!("{name}-{number}"),
            });
            preview.id = ids.find(|id| !taken(id)).unwrap_or_default();
            previews.push(preview.clone());
            crate::edit::set_path(text, "previews", &json!(previews))
        })?;
        Ok(format!("Added {}", preview.title))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        host::Host,
        item::ItemId,
        plugin::Event,
        world::{Job, Place},
    };
    use std::sync::{Arc, Mutex};

    /// Runs jobs at once and answers with the command.
    #[derive(Default)]
    struct Echo(Mutex<String>);

    impl World for Echo {
        fn now(&self) -> i64 {
            0
        }
        fn spawn(&self, _: bool, job: Job) {
            job();
        }
        fn read(&self, place: Place, _: &str) -> Result<Option<String>, Problem> {
            let text = self.0.lock().expect("the lock is fine").clone();
            Ok((place == Place::Config).then_some(text))
        }
        fn write(&self, place: Place, _: &str, text: &str) -> Result<(), Problem> {
            if place == Place::Config {
                *self.0.lock().expect("the lock is fine") = text.to_string();
            }
            Ok(())
        }
        fn output(
            &self,
            program: &str,
            args: &[String],
            folder: Option<&str>,
            _: &Cancel,
        ) -> Result<String, Problem> {
            Ok(format!("{program} {args:?} in {folder:?}"))
        }
    }

    fn tidepool() -> Item {
        let mut item = Item::new(ItemId::path("/code/tidepool"), "repo", "tidepool");
        item.path = Some("/code/tidepool".to_string());
        item
    }

    #[test]
    fn a_new_preview_goes_into_the_config_and_shows() {
        let start = "# mine\nsources = []\n";
        let world = Arc::new(Echo(Mutex::new(start.to_string())));
        let host = Host::start(Arc::clone(&world) as _, Vec::new());
        let item = tidepool();
        let action = new_preview(&item, true);
        let values = [("title", "Last work"), ("run", "git log '{name} x'")]
            .map(|(id, value)| (id.to_string(), value.to_string()));
        let mut all = action
            .fields
            .iter()
            .map(|field| (field.id.clone(), field.value.clone()))
            .collect::<Values>();
        all.extend(values);
        assert!(host.outlook(Some(&item), &action, &all).wrong.is_empty());
        for _ in 0..2 {
            host.run(Some(&item), &action, &all, |event| {
                if let Event::Done(result) = event {
                    result.expect("it is saved");
                }
            });
        }
        assert!(world.0.lock().expect("fine").starts_with("# mine\n"));
        let tabs = host.tabs(&item);
        let keys = tabs.iter().map(|tab| tab.key()).collect::<Vec<_>>();
        assert_eq!(keys, ["yours/last-work", "yours/last-work-2"]);
        let doc = Arc::new(Mutex::new(None));
        let put = Arc::clone(&doc);
        host.preview(&item, &tabs[0], move |answer| {
            if let crate::host::Preview::Doc { doc, .. } = answer {
                *put.lock().expect("fine") = Some(doc);
            }
        });
        let doc = doc.lock().expect("fine").clone().expect("a doc");
        let Block::Lines { lines } = &doc.blocks[0] else {
            panic!("lines: {doc:?}");
        };
        let said = "git [\"log\", \"tidepool x\"] in Some(\"/code/tidepool\")";
        assert_eq!(lines[0][0].text, said);
    }

    #[test]
    fn the_form_says_what_is_wrong() {
        let item = tidepool();
        let wrong = |id: &str, text: &str, kind: &str| {
            let values =
                [("kind", kind), (id, text)].map(|(id, value)| (id.to_string(), value.to_string()));
            let outlook = outlook(Some(&item), &values.into());
            outlook.wrong.into_iter().map(|(id, _)| id).next()
        };
        assert_eq!(wrong("site", "https://x.example/{name}", "site"), None);
        assert_eq!(wrong("site", "{url}", "site").as_deref(), Some("site"));
        assert_eq!(wrong("site", "x.example", "site").as_deref(), Some("site"));
        assert_eq!(wrong("run", "ssh {host}", "run").as_deref(), Some("run"));
        assert_eq!(wrong("when", "lang:rust", "run").as_deref(), Some("when"));
        assert!(places(&item)
            .iter()
            .all(|place| config::when(&place.value).matches(&item, Default::default())));
    }

    #[test]
    fn output_keeps_its_shape() {
        assert!(
            matches!(show("a  b\nc").blocks[0], Block::Lines { ref lines } if lines.len() == 2)
        );
        assert!(matches!(
            show("\n# Title\ntext").blocks[0],
            Block::Markdown { .. }
        ));
        assert!(matches!(show(" \n").blocks[0], Block::Note { .. }));
        assert_eq!(
            words(r#"a 'b c' "d \" e"f \g ''"#),
            ["a", "b c", "d \" ef", "g", ""]
        );
    }
}
