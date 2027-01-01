//! The previews that the user makes: a website or the output of a program.

use crate::{
    ansi,
    config::UserPreview,
    doc::{Block, Doc, Span, Tone},
    host::Host,
    item::{Item, Site},
    plugin::{Action, Cancel, Field, FieldKind, Outcome, Outlook, Suggestion, Values},
    problem::Problem,
    user::{self, fill, fill_all},
    words::split_words,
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
pub(crate) fn show(text: &str) -> Block {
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
        run: if site { Vec::new() } else { split_words(get(PROGRAM)) },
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

/// Write a new entry at the end of `[[previews]]`.
pub(crate) fn add(host: &Arc<Host>, values: &Values) -> Result<Outcome, Problem> {
    let mut preview = read(values);
    if preview.title.is_empty() {
        return Err(Problem::new("The preview needs a title"));
    }
    host.change(&format!("Add {}", preview.title), |now| {
        preview.id = now.config.free_id(&preview.title);
        now.list("previews")?.push(json!(preview));
        Ok(())
    })?;
    Ok(Outcome::say(format!("Added {}", preview.title)))
}
