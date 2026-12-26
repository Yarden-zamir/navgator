//! The website of an item, live in the preview.

pub mod address;
mod files;

use address::host;
use navgator_core::{
    doc::{Block, Doc},
    item::{flag, kind, Icon, Item, Site},
    plugin::{Action, Effect, Info, Load, Outcome, Plugin, Sink, Step, Tab, Values},
    problem::Problem,
};
use std::path::Path;

const GLOBE: &str = "\u{f484}";
const SITE: &str = "site";
const OPEN: &str = "open";

#[derive(Default)]
pub struct Web {}

/// A folder can name a website in one of its files. A worktree is about work on
/// a branch, so only the repo itself shows the website.
fn may_name_one(item: &Item) -> bool {
    item.path.is_some() && matches!(item.kind.as_str(), kind::REPO | kind::FOLDER)
}

impl Plugin for Web {
    fn info(&self) -> Info {
        Info {
            id: "web".to_string(),
            name: "Websites".to_string(),
            about: "The website of a project, live".to_string(),
            icon: Some(Icon::Glyph(GLOBE.to_string())),
            ..Info::default()
        }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let tab = |title: &str| Tab {
            id: SITE.to_string(),
            title: title.to_string(),
            icon: Some(Icon::Glyph(GLOBE.to_string())),
            // Behind all others while it loads. It moves up when it is ready.
            rank: -10,
            promote: true,
            ..Tab::default()
        };
        match &item.site {
            Some(site) => vec![Tab {
                load: match site.trusted {
                    true => Load::Auto,
                    false => Load::OnConfirm,
                },
                ..tab(host(&site.url))
            }],
            // Looking into the files takes time, so `preview` does it.
            None if may_name_one(item) => vec![Tab {
                maybe: true,
                ..tab("Website")
            }],
            None => Vec::new(),
        }
    }

    fn preview(&self, item: &Item, _tab: &str, sink: Sink<Doc>) {
        let site = item.site.clone().or_else(|| {
            let path = item.path.as_deref().filter(|_| may_name_one(item))?;
            let (url, checkout) = files::website(Path::new(path))?;
            Some(Site {
                url,
                // The files of a stranger or of a fork can name any site, and
                // so can the branch of a pull request.
                trusted: item.is(flag::MINE)
                    && !item.is(flag::FORK)
                    && files::on_default_branch(&checkout),
            })
        });
        if let Some(site) = site {
            sink.put(Doc::of([Block::Site(site)]));
        }
        sink.done(Ok(()));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let site = item.site.iter();
        let actions = site.map(|site| Action {
            rank: 4,
            ..Action::new(OPEN, &format!("Open {}", host(&site.url)), GLOBE)
        });
        actions.collect()
    }

    fn run(&self, item: Option<&Item>, _action: &str, _values: &Values, sink: Sink<Step>) {
        let Some(site) = item.and_then(|item| item.site.as_ref()) else {
            return sink.done(Err(Problem::new("This item has no website")));
        };
        sink.put(Step::Finished(Outcome {
            then: Some(Effect::OpenUrl(site.url.clone())),
            ..Outcome::default()
        }));
        sink.done(Ok(()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{
        item::ItemId,
        plugin::{Cancel, Event},
    };
    use std::{
        fs,
        sync::{Arc, Mutex},
    };

    fn docs(item: &Item) -> Vec<Doc> {
        let docs = Arc::new(Mutex::new(Vec::new()));
        let put = Arc::clone(&docs);
        let sink = Sink::new(Cancel::default(), move |event| match event {
            Event::Item(doc) => put.lock().expect("the lock is fine").push(doc),
            Event::Done(end) => assert_eq!(end, Ok(())),
        });
        Web::default().preview(item, SITE, sink);
        let docs = docs.lock().expect("the lock is fine").clone();
        docs
    }

    fn item(kind: &str) -> Item {
        Item::new(ItemId::new("x"), kind, "tidepool")
    }

    #[test]
    fn a_strangers_site_waits_for_the_user() {
        let mut item = item(kind::REPO);
        assert!(Web::default().tabs(&item).is_empty());
        for (trusted, load) in [(true, Load::Auto), (false, Load::OnConfirm)] {
            let url = "https://tides.example.com/map".to_string();
            item.site = Some(Site { url, trusted });
            let tab = Web::default().tabs(&item).remove(0);
            assert_eq!((tab.title.as_str(), tab.load), ("tides.example.com", load));
            assert!(tab.promote && !tab.maybe);
            assert!(tab.rank < Tab::default().rank, "behind all others");
        }
        assert_eq!(docs(&item).len(), 1);
    }

    #[test]
    fn a_file_can_name_the_site() {
        let folder = tempfile::tempdir().expect("a folder");
        let mut item = item(kind::REPO);
        item.path = Some(folder.path().to_string_lossy().into_owned());
        assert!(Web::default().tabs(&item)[0].maybe);
        assert!(docs(&item).is_empty(), "nothing to see");
        fs::write(folder.path().join("CNAME"), "tides.example.com\n").expect("writable");
        let git = folder.path().join(".git");
        fs::create_dir_all(git.join("refs/heads")).expect("a folder");
        fs::write(git.join("refs/heads/main"), "").expect("writable");
        let on = |branch: &str| {
            let head = format!("ref: refs/heads/{branch}\n");
            fs::write(git.join("HEAD"), head).expect("writable");
        };
        on("main");
        let trusted = |item: &Item| match docs(item).remove(0).blocks.remove(0) {
            Block::Site(site) => site.trusted,
            other => panic!("a site: {other:?}"),
        };
        assert!(!trusted(&item));
        item.flags.insert(flag::MINE.to_string());
        assert!(trusted(&item));
        on("pr-7");
        assert!(!trusted(&item), "a stranger can have written this branch");
        fs::write(git.join("HEAD"), "1f2e3d\n").expect("writable");
        assert!(!trusted(&item), "or this commit");
        fs::remove_file(git.join("refs/heads/main")).expect("removed");
        on("develop");
        assert!(!trusted(&item), "nobody says that this is the default");
        let config = "[branch \"main\"]\nremote = stranger\nmerge = refs/heads/main\n";
        fs::write(git.join("config"), config).expect("writable");
        on("main");
        assert!(!trusted(&item), "it follows someone else");
        fs::write(git.join("config"), "").expect("writable");
        on("main");
        assert!(trusted(&item));
        item.flags.insert(flag::FORK.to_string());
        assert!(!trusted(&item));
        item.kind = kind::WORKTREE.to_string();
        assert!(Web::default().tabs(&item).is_empty());
    }
}
