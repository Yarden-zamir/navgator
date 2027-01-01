//! The website of an item, live in the preview.

pub mod address;
mod files;

use address::host;
use navgator_core::{
    doc::{Block, Doc},
    item::{Icon, Item, Site},
    plugin::{Action, Effect, Info, Load, Plugin, Sink, Step, Tab, Values},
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
        Info::new("web", "Websites", Icon::glyph(GLOBE))
            .about("The website of a project, live (WKWebView; the address is that of the repo, or from CNAME, package.json or Cargo.toml)")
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
        sink.finish(site.map(|site| Effect::OpenUrl(site.url.clone())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{runs, table};
    use navgator_core::{item::ItemId, memory::hear, plugin::Cancel};
    use std::fs;

    /// The website of a repo with these files, such as `CNAME=a.example.com`, when
    /// there is one. `!` is before one that waits for the user.
    fn site(flags: &str, files: &str) -> String {
        let folder = tempfile::tempdir().expect("a folder");
        let usual = ".git/refs/heads/main= & .git/HEAD=ref: refs/heads/main";
        for file in usual.split(" & ").chain(files.split(" & ").filter(|file| !file.is_empty())) {
            let (name, text) = file.split_once('=').expect("a name and a text");
            let file = folder.path().join(name);
            fs::create_dir_all(file.parent().expect("a folder")).expect("ours");
            match text {
                "(pipe)" => crate::git::fixture::pipe(&file),
                "(gone)" => fs::remove_file(file).expect("it was there"),
                text => fs::write(file, text.replace("\\n", "\n") + "\n").expect("writable"),
            }
        }
        let mut item = Item::new(ItemId::new("x"), kind::REPO, "tidepool");
        item.path = Some(folder.path().to_string_lossy().into_owned());
        item.flags = flags.split_whitespace().map(str::to_string).collect();
        assert!(Web::default().tabs(&item)[0].maybe);
        let heard = hear(&Cancel::default(), |sink| Web::default().preview(&item, SITE, sink));
        assert_eq!(heard.end(), &Ok(()));
        let blocks = heard.items.into_iter().flat_map(|doc| doc.blocks).map(|block| match block {
            Block::Site(Site { url, trusted }) => {
                format!("{}{url}", if trusted { "" } else { "!" })
            }
            other => panic!("a site: {other:?}"),
        });
        blocks.collect()
    }

    // spec: docs/specs/strangers.md#1
    #[test]
    fn a_file_can_name_the_site_and_that_of_a_stranger_waits_for_the_user() {
        // What is said of the repo, its files, and the site.
        for [flags, files, url] in table(
            r#"
            mine | CNAME=a.example.com | https://a.example.com
            mine | docs/CNAME= a.example.com/map  | https://a.example.com/map
            mine | package.json={"homepage": "HTTP://a.example.com"} | http://a.example.com
            mine | Cargo.toml=[package]\nhomepage = "https://a.example.com" | https://a.example.com
            mine | Cargo.toml=[package]\nhomepage.workspace = true\n[workspace.package]\nhomepage = "b.example.com" | https://b.example.com
            mine | HEAD=ref: refs/heads/trunk & trunk/CNAME=t.example.com & main/CNAME=m.example.com | !https://t.example.com
            mine | package.json={"homepage": "https://github.com/acorn/reef"} & CNAME=a.example.com | https://a.example.com
            mine | package.json={"homepage": "https://github.com/acorn/reef"} |
            mine | package.json={ & Cargo.toml=[ |
            mine | CNAME=(pipe) |
            mine | |
            | CNAME=a.example.com | !https://a.example.com
            mine fork | CNAME=a.example.com | !https://a.example.com
            mine | CNAME=a.example.com & .git/HEAD=ref: refs/heads/pr-7 | !https://a.example.com
            mine | CNAME=a.example.com & .git/HEAD=1f2e3d | !https://a.example.com
            mine | CNAME=a.example.com & .git/config=[branch "main"]\nremote = stranger\nmerge = refs/heads/main | !https://a.example.com
            mine | CNAME=a.example.com & .git/refs/heads/main=(gone) & .git/HEAD=ref: refs/heads/reef | !https://a.example.com
            "#,
        ) {
            assert_eq!(site(flags, files), url, "{files}");
        }
        for text in ". .. /app localhost:3000 http://10.0.0.1/admin https://user@example.com \
                     javascript:alert(1) file:///etc/passwd"
            .split(' ')
            .chain(["", "see example.com"])
        {
            assert_eq!(address::website(text), None, "{text}");
        }

        let mut item = Item::new(ItemId::new("x"), kind::WORKTREE, "tidepool");
        item.path = Some("/x".to_string());
        assert!(Web::default().tabs(&item).is_empty() && Web::default().actions(&item).is_empty());
        for (trusted, load) in [(true, Load::Auto), (false, Load::OnConfirm)] {
            let url = "https://tides.example.com/map".to_string();
            item.site = Some(Site { url: url.clone(), trusted });
            let [tab] = &Web::default().tabs(&item)[..] else { panic!("one tab") };
            assert_eq!((tab.title.as_str(), tab.load), ("tides.example.com", load));
            assert!(tab.promote && !tab.maybe && tab.rank < 0, "behind all others");
            assert_eq!(Web::default().actions(&item)[0].label, "Open tides.example.com");
            let done = runs(&Web::default(), Some(&item), OPEN).expect("it opens");
            assert_eq!(done.then, Some(Effect::OpenUrl(url)));
        }
    }
}
