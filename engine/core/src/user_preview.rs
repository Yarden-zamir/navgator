//! The previews that the user makes: a website or the output of a program.

use crate::{
    ansi,
    config::{Config, UserPreview},
    doc::{Block, Doc, Span, Tone},
    host::Host,
    item::{Item, Site},
    plugin::{Action, Cancel, Field, FieldKind, Outcome, Outlook, Suggestion, Values},
    problem::Problem,
    user::{self, fill, fill_all},
    world::World,
};
use serde_json::json;
use std::sync::Arc;

/// The action that adds one to the config.
pub const NEW_PREVIEW: &str = "new-preview";

const SITE: &str = "site";
const PROGRAM: &str = "run";

impl UserPreview {
    /// The address, or the program and its arguments. `None` when the item does
    /// not have everything that they ask for.
    fn filled(&self, item: Option<&Item>) -> Option<Vec<String>> {
        match &self.site {
            Some(site) => Some(vec![fill(site, item, &Values::new())?]),
            None => fill_all(&self.run, item),
        }
    }

    pub(crate) fn fits(&self, item: &Item) -> bool {
        self.filled(Some(item)).is_some_and(|parts| !parts.is_empty())
    }

    pub(crate) fn look(
        &self,
        item: &Item,
        world: &dyn World,
        cancel: &Cancel,
    ) -> Result<Doc, Problem> {
        let parts = self.filled(Some(item)).unwrap_or_default();
        let Some((first, args)) = parts.split_first() else {
            return Err(Problem::new(format!("{} does not fit {}", self.title, item.name)));
        };
        if self.site.is_some() {
            // The user wrote the address, so it may load by itself.
            return Ok(Doc::of([Block::Site(Site { url: first.clone(), trusted: true })]));
        }
        // A file has no inside; its program runs in the usual place.
        let folder = item.path.as_deref().filter(|_| !item.is_file());
        world.output(first, args, folder, cancel).map(|text| Doc::of([show(&text)]))
    }
}

/// Colors stay colors. A text that starts with a heading is Markdown, and
/// everything else keeps its lines and columns.
fn show(text: &str) -> Block {
    let text = text.trim_end();
    if text.is_empty() {
        return Block::note("The program printed nothing");
    }
    if let Some(lines) = ansi::lines(text) {
        return Block::Lines { lines };
    }
    if text.trim_start().starts_with("# ") || text.trim_start().starts_with("## ") {
        return Block::Markdown { text: text.to_string(), base: None, pictures: None };
    }
    let lines = text.lines().map(|line| vec![Span::new(line, Tone::Plain)]);
    Block::Lines { lines: lines.collect() }
}

/// The form for a new preview, filled in for this item.
pub fn new_preview(item: &Item, program: bool) -> Action {
    let kinds = vec![
        Suggestion::new(SITE).label("A website"),
        Suggestion::new(PROGRAM).label("What a program prints"),
    ];
    let page = item.url.as_ref().map_or("", |_| "{url}");
    Action::new(NEW_PREVIEW, "Add a preview", "\u{f067}").of(user::ID).stay().fields([
        Field::new("kind", "Show", FieldKind::Choice(kinds))
            .value(if program { PROGRAM } else { SITE })
            .required(),
        Field::new("title", "Title", FieldKind::Text).hint("Such as Logs").required(),
        Field::new(SITE, "Address", FieldKind::Text)
            .hint("Such as https://grafana.example/d/{name}")
            .value(page)
            .only("kind", SITE)
            .required(),
        Field::new(PROGRAM, "Program", FieldKind::Text)
            .hint("Such as tail -20 notes.txt")
            .only("kind", PROGRAM)
            .required(),
        Field::new("when", "For", FieldKind::Pick)
            .hint("A search. Empty shows it for everything.")
            .value(format!("kind:{}", item.kind)),
    ])
}

/// Searches that find this item, from narrow to wide.
pub(crate) fn places(item: &Item) -> Vec<Suggestion> {
    let kind = format!("kind:{}", item.kind);
    let own = Suggestion::new(format!("\"{}\" {kind}", item.name)).about("This one");
    let mut places = vec![own, Suggestion::new(kind).about("All of its kind")];
    let lang = item.fact("lang").map(|lang| format!("lang:{}", lang.to_lowercase()));
    places.extend(lang.map(|lang| Suggestion::new(lang).about("Its language")));
    let tags = item.tags.iter();
    places.extend(tags.map(|tag| Suggestion::new(format!("#{tag}")).about("Its tag")));
    places
}

fn read(values: &Values) -> UserPreview {
    let get = |id: &str| values.get(id).map(|text| text.trim()).unwrap_or_default();
    let site = get("kind") != PROGRAM;
    UserPreview {
        title: get("title").to_string(),
        when: get("when").into(),
        site: site.then(|| get(SITE).to_string()),
        run: if site { Vec::new() } else { words(get(PROGRAM)) },
        ..UserPreview::default()
    }
}

pub(crate) fn outlook(item: Option<&Item>, values: &Values, now: i64) -> Outlook {
    let preview = read(values);
    let filled = preview.filled(item);
    let result = filled.as_ref().map(|parts| parts.join(" ")).unwrap_or_default();
    let is_web = result.starts_with("http://") || result.starts_with("https://");
    let is_site = preview.site.is_some();
    let mut wrong = Vec::new();
    if filled.is_none() {
        let name = item.map_or("The item", |item| item.name.as_str());
        let missing = format!("{name} does not have one of the values in braces");
        wrong.push((if is_site { SITE } else { PROGRAM }.to_string(), missing));
    }
    if is_site && !result.is_empty() && !is_web {
        wrong.push((SITE.to_string(), "It starts with http:// or https://".to_string()));
    }
    if item.is_some_and(|item| !preview.when.matches(item, now)) {
        let missing = "This search does not find the selected item";
        wrong.push(("when".to_string(), missing.to_string()));
    }
    Outlook { result, wrong }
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

/// Write a new entry at the end of `[[previews]]`.
pub(crate) fn add(host: &Arc<Host>, values: &Values) -> Result<Outcome, Problem> {
    let mut preview = read(values);
    if preview.title.is_empty() {
        return Err(Problem::new("The preview needs a title"));
    }
    let name = preview.title.to_lowercase();
    let parts = name.split(|ch: char| !ch.is_alphanumeric()).filter(|part| !part.is_empty());
    let name = parts.collect::<Vec<_>>().join("-");
    host.edit_config(&mut |text| {
        // From the file: another program can have added one.
        let mut previews = Config::parse(text, host.world().product())?.previews;
        preview.id = crate::free_name(&name, |id| previews.iter().any(|preview| preview.id == id));
        previews.push(preview.clone());
        crate::edit::set_path(text, "previews", &json!(previews))
    })?;
    Ok(Outcome::say(format!("Added {}", preview.title)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::kind;
    use crate::{
        config::FILE,
        host::Preview,
        item::ItemId,
        memory::Memory,
        plugin::{values, Event},
        query::Filter,
        sync::Held,
        world::{Job, Place},
    };
    use std::sync::Mutex;

    /// Its programs print how they were called.
    struct Echo(Memory);

    impl World for Echo {
        fn inner(&self) -> Option<&dyn World> {
            Some(&self.0)
        }
        fn now(&self) -> i64 {
            0
        }
        fn spawn(&self, _: bool, job: Job) {
            job();
        }
        fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem> {
            self.0.read(place, name)
        }
        fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem> {
            self.0.write(place, name, text)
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
        let mut item = Item::new(ItemId::new("x"), "repo", "tidepool");
        item.path = Some("/code/tidepool".to_string());
        item
    }

    // spec: docs/specs/previews.md#11
    #[test]
    fn a_new_preview_goes_into_the_config_and_shows() {
        let start = "# mine\nsources = []\n";
        let world = Arc::new(Echo(Memory::new(|job| job()).with(Place::Config, FILE, start)));
        let host = Host::start(Arc::clone(&world) as _, Vec::new());
        let item = tidepool();
        let action = new_preview(&item, true);
        let fields = action.fields.iter().map(|field| (field.id.clone(), field.value.clone()));
        let mut all = fields.collect::<Values>();
        all.extend(values([("title", "Last work"), ("run", "git log '{name} x'")]));
        assert!(host.outlook(Some(&item), &action, &all).wrong.is_empty());
        for _ in 0..2 {
            host.run(Some(&item), &action, &all, |event| {
                if let Event::Done(result) = event {
                    result.expect("it is saved");
                }
            });
        }
        let config = world.read(Place::Config, FILE).expect("it reads").expect("a config");
        assert!(config.starts_with("# mine\n"));
        let tabs = host.tabs(&item);
        assert!(tabs.iter().map(|tab| tab.key()).eq(["yours/last-work", "yours/last-work-2"]));
        let shown = Arc::new(Mutex::new(Vec::new()));
        let put = Arc::clone(&shown);
        host.preview(&item, &tabs[0], move |answer| {
            if let Preview::Doc { doc, .. } = answer {
                put.held().extend(doc.blocks.clone());
            }
        });
        let said = "git [\"log\", \"tidepool x\"] in Some(\"/code/tidepool\")";
        assert_eq!(shown.held()[..], [show(said)]);
        let site = read(&values([("site", "https://x.example/{name}")]));
        let doc = site.look(&item, &*world, &Cancel::default()).expect("it fits");
        let Block::Site(site) = &doc.blocks[0] else { panic!("no site") };
        assert_eq!((site.url.as_str(), site.trusted), ("https://x.example/tidepool", true));
        let file = Item { kind: kind::FILE.to_string(), ..item };
        let program = UserPreview { run: vec!["cat".to_string()], ..UserPreview::default() };
        let doc = program.look(&file, &*world, &Cancel::default()).expect("it fits");
        assert_eq!(doc.blocks, [show("cat [] in None")], "a file has no inside");
    }

    #[test]
    fn the_form_says_what_is_wrong() {
        const DAY: i64 = 86_400;
        let item = Item { changed: Some(60 * DAY), ..tidepool() };
        for (id, text, kind, wrong) in [
            ("site", "https://x.example/{name}", "site", None),
            ("site", "{url}", "site", Some("site")),
            ("site", "x.example", "site", Some("site")),
            ("run", "ssh {host}", "run", Some("run")),
            ("when", "lang:rust", "run", Some("when")),
            ("when", "changed:>30d", "site", None),
            ("when", "changed:<7d", "run", Some("when")),
        ] {
            let outlook = outlook(Some(&item), &values([("kind", kind), (id, text)]), 100 * DAY);
            assert_eq!(outlook.wrong.first().map(|(id, _)| id.as_str()), wrong, "{text}");
        }
        let finds = |place: &Suggestion| Filter::from(&place.value).matches(&item, 0);
        assert!(places(&item).iter().all(finds));
    }

    // spec: docs/specs/previews.md#11
    #[test]
    fn output_keeps_its_shape() {
        assert!(matches!(show("a  b\nc"), Block::Lines { ref lines } if lines.len() == 2));
        assert!(matches!(show("\n# Title\ntext"), Block::Markdown { .. }));
        assert!(matches!(show(" \n"), Block::Note { .. }));
        assert_eq!(words(r#"a 'b c' "d \" e"f \g ''"#), ["a", "b c", "d \" ef", "g", ""]);
    }
}
