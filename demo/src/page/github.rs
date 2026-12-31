//! GitHub: repos that are not on this disk, their pages, and a live search
//! that takes a moment, as the real one does. And the websites of all repos.

use super::{
    data::{full_name, Made},
    play::{End, Play},
};
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Tone},
    item::Item,
    plugin::{Batch, Effect, Load, Outcome, Scan, Tab, Values},
    problem::Problem,
};
use navgator_product::flag;
use std::sync::Arc;

pub struct GitHub(pub Arc<Made>);

fn finds(item: &Item, text: &str) -> bool {
    let [prefix, about] =
        [&item.prefix, &item.about].map(|text| text.as_deref().unwrap_or_default());
    let all = format!("{prefix} {} {about}", item.name).to_lowercase();
    text.to_lowercase().split_whitespace().all(|word| all.contains(word))
}

impl Play for GitHub {
    fn scan(&self, scan: &Scan) -> Result<(u32, Vec<Batch>), Problem> {
        if let Some(text) = &scan.search {
            let found = self.0.far.iter().filter(|item| finds(item, text)).cloned().collect();
            return Ok((650, vec![Batch::Put(found)]));
        }
        let wanted = scan.options["show"].as_array();
        let mut items = self.0.github.items();
        items.retain(|item| {
            let (mine, starred) = (item.is(flag::MINE), item.is(flag::STARRED));
            let is = [("mine", mine), ("starred", starred), ("organizations", !mine && !starred)];
            let shows = |word: &str| wanted.is_none_or(|words| words.iter().any(|one| one == word));
            is.iter().any(|(word, is)| *is && shows(word))
        });
        // The list is there at once and grows, as over a network.
        let wait = if scan.changed.is_empty() { 900 } else { 0 };
        Ok((wait, vec![Batch::Put(items), Batch::Complete]))
    }

    fn preview(&self, item: &Item, tab: &str) -> Doc {
        let story = self.0.story(item);
        let name = full_name(item).unwrap_or_default();
        let row = |icon: &str, kind: &str, number: &str, title: &str| {
            let url = format!("https://github.com/{name}/{kind}/{number}");
            Row::new(icon, format!("#{number} {title}")).to(Link::url(url))
        };
        let open = |rows: Vec<Row>, none: &str| {
            Doc::of([if rows.is_empty() { Block::note(none) } else { Block::rows("Open", rows) }])
        };
        match tab {
            "pulls" => {
                let pulls = story.pulls.iter().map(|(number, title, branch, checks)| {
                    let (tone, went) = match checks.as_str() {
                        "good" => (Tone::Good, "checks passed"),
                        "bad" => (Tone::Bad, "a check failed"),
                        _ => (Tone::Wait, "checks run"),
                    };
                    let row = row("\u{f407}", "pull", number, title);
                    row.about(format!("{branch} · {went}")).tone(tone)
                });
                open(pulls.collect(), "No open pull requests")
            }
            "issues" => {
                let issues = story.issues.iter();
                let issues = issues.map(|(number, title)| {
                    row("\u{f41b}", "issues", number, title).tone(Tone::Good)
                });
                open(issues.collect(), "No open issues")
            }
            _ => {
                let known = [("\u{f41e}", "stars"), ("\u{f121}", "lang")].into_iter();
                let known = known.filter_map(|(icon, key)| Some(Fact::new(icon, item.fact(key)?)));
                let pulls = format!("{} pull requests", story.pulls.len());
                Doc::of([
                    Block::note(item.about.clone().unwrap_or_default()),
                    Block::facts(known.chain([Fact::new("\u{f407}", pulls)])),
                    Block::Markdown { text: story.readme, base: None, pictures: None },
                ])
            }
        }
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values) -> Result<End, Problem> {
        let item = item.ok_or_else(|| Problem::new("Select a repo first"))?;
        if action == "star" {
            let (made, id) = (Arc::clone(&self.0), item.id.clone());
            let say = if item.is(flag::STARRED) { "The star is gone" } else { "Starred" };
            return Ok(Box::new(move || {
                made.github.change(&id, |item| {
                    if !item.flags.remove(flag::STARRED) {
                        item.flags.insert(flag::STARRED.to_string());
                    }
                });
                Outcome::say(say).changed([id.to_string()])
            }));
        }
        let url = format!("https://github.com/{}", full_name(item).unwrap_or_default());
        Ok(Box::new(|| Outcome::default().then(Effect::OpenUrl(url))))
    }
}

/// The website of an item, live beside the list.
pub struct Web;

impl Play for Web {
    fn tab(&self, item: &Item, tab: Tab) -> Option<Tab> {
        let site = item.site.as_ref()?;
        let title = site.url.trim_start_matches("https://").to_string();
        let load = if site.trusted { Load::Auto } else { Load::OnConfirm };
        Some(Tab { title, load, ..tab })
    }

    fn preview(&self, item: &Item, _: &str) -> Doc {
        Doc::of(item.site.clone().map(Block::Site))
    }
}
