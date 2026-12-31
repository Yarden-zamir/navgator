//! The website of an item, live in the preview.

pub mod address;
mod files;

use address::host;
use navgator_core::{
    doc::{Block, Doc},
    item::{Icon, Item, Site},
    plugin::{Action, Effect, Info, Load, Outcome, Plugin, Sink, Step, Tab, Values},
    problem::Problem,
};
use navgator_product::{flag, kind};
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
            about: "The website of a project, live (WKWebView; the address is that of the repo, or from CNAME, package.json or Cargo.toml)".to_string(),
            icon: Icon::glyph(GLOBE),
            ..Info::default()
        }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        // Behind all others while it loads. It moves up when it is ready.
        let tab = |title: &str| Tab { promote: true, ..Tab::new(SITE, title, GLOBE).rank(-10) };
        match &item.site {
            Some(site) if site.trusted => vec![tab(host(&site.url))],
            Some(site) => vec![tab(host(&site.url)).load(Load::OnConfirm)],
            // Looking into the files takes time, so `preview` does it.
            None if may_name_one(item) => vec![tab("Website").maybe()],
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
        let open = item.site.as_ref().map(|site| format!("Open {}", host(&site.url)));
        open.iter().map(|label| Action::new(OPEN, label, GLOBE).rank(4)).collect()
    }

    fn run(&self, item: Option<&Item>, _action: &str, _values: &Values, sink: Sink<Step>) {
        let site = item.and_then(|item| item.site.as_ref());
        let site = site.ok_or_else(|| Problem::new("This item has no website"));
        sink.finish(site.map(|site| Outcome::default().then(Effect::OpenUrl(site.url.clone()))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{item::ItemId, memory::hear, plugin::Cancel};
    use std::fs;

    fn item(kind: &str) -> Item {
        Item::new(ItemId::new("x"), kind, "tidepool")
    }

    /// The website in the preview, when there is one.
    fn site(item: &Item) -> Option<Site> {
        let heard = hear(&Cancel::default(), |sink| Web::default().preview(item, SITE, sink));
        assert_eq!(heard.end(), &Ok(()));
        let mut blocks = heard.items.into_iter().flat_map(|doc| doc.blocks);
        blocks.next().map(|block| match block {
            Block::Site(site) => site,
            other => panic!("a site: {other:?}"),
        })
    }

    // spec: docs/specs/strangers.md#1
    #[test]
    fn a_strangers_site_waits_for_the_user() {
        let mut item = item(kind::REPO);
        assert!(Web::default().tabs(&item).is_empty());
        for (trusted, load) in [(true, Load::Auto), (false, Load::OnConfirm)] {
            item.site = Some(Site { url: "https://tides.example.com/map".to_string(), trusted });
            let tab = Web::default().tabs(&item).remove(0);
            assert_eq!((tab.title.as_str(), tab.load), ("tides.example.com", load));
            assert!(tab.promote && !tab.maybe);
            assert!(tab.rank < Tab::default().rank, "behind all others");
            assert_eq!(site(&item), item.site);
        }
    }

    #[test]
    fn a_file_can_name_the_site() {
        let folder = tempfile::tempdir().expect("a folder");
        let put = |name: &str, text: &str| {
            fs::write(folder.path().join(name), text).expect("writable");
        };
        let mut item = item(kind::REPO);
        item.path = Some(folder.path().to_string_lossy().into_owned());
        assert!(Web::default().tabs(&item)[0].maybe);
        assert_eq!(site(&item), None, "nothing to see");
        put("CNAME", "tides.example.com\n");
        fs::create_dir_all(folder.path().join(".git/refs/heads")).expect("a folder");
        put(".git/refs/heads/main", "");
        put(".git/HEAD", "ref: refs/heads/main\n");
        let trusted = |item: &Item| site(item).expect("a site").trusted;
        assert!(!trusted(&item), "it is not of the user");
        item.flags.insert(flag::MINE.to_string());
        assert!(trusted(&item));
        for (file, text, usual, why) in [
            (".git/HEAD", "ref: refs/heads/pr-7\n", "ref: refs/heads/main\n", "a branch of anyone"),
            (".git/HEAD", "1f2e3d\n", "ref: refs/heads/main\n", "a commit of anyone"),
            (
                ".git/config",
                "[branch \"main\"]\nremote = stranger\nmerge = refs/heads/main\n",
                "",
                "it follows someone else",
            ),
        ] {
            put(file, text);
            assert!(!trusted(&item), "{why}");
            put(file, usual);
            assert!(trusted(&item), "without {why}");
        }
        item.flags.insert(flag::FORK.to_string());
        assert!(!trusted(&item));
        item.flags.remove(flag::FORK);
        fs::remove_file(folder.path().join(".git/refs/heads/main")).expect("removed");
        put(".git/HEAD", "ref: refs/heads/develop\n");
        assert!(!trusted(&item), "nobody says that this is the default");
        item.kind = kind::WORKTREE.to_string();
        assert!(Web::default().tabs(&item).is_empty());
    }
}
