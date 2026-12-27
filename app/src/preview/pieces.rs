//! A document as a list of pieces. Only the pieces on the screen are drawn, so
//! a file with thousands of lines is as quick as a note.

use gpui::SharedString;
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Node, Row, Span},
    item::Icon,
    problem::Problem,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// Where the item is, its tags and its note.
    Place,
    Problem(Problem),
    /// Nothing is known yet, and something is on its way.
    Loading,
    /// It loads once the user looks at it.
    Look,
    Title(SharedString),
    Note(SharedString),
    Facts(Vec<Fact>),
    Markdown {
        text: SharedString,
        base: Option<String>,
        pictures: Option<String>,
    },
    /// `first` and `last` round the corners of the block.
    Line {
        spans: Vec<Span>,
        first: bool,
        last: bool,
    },
    Heading(SharedString),
    Row(Row),
    Node(Branch),
    Image(Icon),
    /// Air after rows, which stand close together.
    Gap,
}

/// A line of a tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub name: SharedString,
    /// Names the line, also when two have the same name.
    pub key: String,
    pub depth: usize,
    pub folder: bool,
    /// `None` when there is nothing to fold.
    pub open: Option<bool>,
}

/// Which folders the user opened or closed, by their key.
pub type Folds = BTreeMap<String, bool>;

impl Piece {
    /// Enter does something here.
    pub fn is_link(&self) -> bool {
        match self {
            Self::Row(row) => row.to.is_some(),
            Self::Node(branch) => branch.open.is_some(),
            _ => false,
        }
    }

    pub fn link(&self) -> Option<&Link> {
        match self {
            Self::Row(row) => row.to.as_ref(),
            _ => None,
        }
    }
}

/// A website is no piece: it has the rest of the pane for itself.
pub fn pieces(doc: &Doc, folds: &Folds) -> Vec<Piece> {
    let mut pieces = Vec::new();
    for block in &doc.blocks {
        match block {
            Block::Title { text } => pieces.push(Piece::Title(text.clone().into())),
            Block::Note { text } => pieces.push(Piece::Note(text.clone().into())),
            Block::Markdown {
                text,
                base,
                pictures,
            } => pieces.push(Piece::Markdown {
                text: text.clone().into(),
                base: base.clone(),
                pictures: pictures.clone(),
            }),
            Block::Facts { facts } if facts.is_empty() => {}
            Block::Facts { facts } => pieces.push(Piece::Facts(facts.clone())),
            Block::Lines { lines } => {
                let last = lines.len().saturating_sub(1);
                pieces.extend(lines.iter().enumerate().map(|(at, spans)| Piece::Line {
                    spans: spans.clone(),
                    first: at == 0,
                    last: at == last,
                }));
            }
            Block::Rows { title, rows } => {
                pieces.extend(
                    title
                        .iter()
                        .map(|title| Piece::Heading(title.clone().into())),
                );
                pieces.extend(rows.iter().cloned().map(Piece::Row));
                pieces.push(Piece::Gap);
            }
            Block::Tree { nodes } => {
                branches(nodes, "", 0, folds, &mut pieces);
                pieces.push(Piece::Gap);
            }
            Block::Image { icon } => pieces.push(Piece::Image(icon.clone())),
            Block::Site(_) => {}
        }
    }
    pieces
}

fn branches(nodes: &[Node], above: &str, depth: usize, folds: &Folds, into: &mut Vec<Piece>) {
    for node in nodes {
        let key = format!("{above}/{}", node.name);
        // The first level shows what is inside; more would bury the rest.
        let inside = node.folder && !node.children.is_empty();
        let open = inside.then(|| folds.get(&key).copied().unwrap_or(false));
        into.push(Piece::Node(Branch {
            name: node.name.clone().into(),
            key: key.clone(),
            depth,
            folder: node.folder,
            open,
        }));
        if open == Some(true) {
            branches(&node.children, &key, depth + 1, folds, into);
        }
    }
}

/// Where a click on a link in a text goes: web and mail addresses as they are,
/// a path to its page in the repo, anything else nowhere. A text must not open
/// files or apps of this Mac.
pub fn target(link: &str, base: Option<&str>, page: Option<&str>) -> Option<String> {
    let link = link.trim();
    if link.is_empty() || link.starts_with('#') || link.starts_with("//") {
        return None;
    }
    let scheme = link
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase())
        .filter(|scheme| !scheme.contains(['/', '#', '?']));
    if let Some(scheme) = scheme {
        let known = matches!(scheme.as_str(), "http" | "https" | "mailto");
        return known.then(|| link.to_string());
    }
    let web = base.filter(|base| base.starts_with("https://") || base.starts_with("http://"));
    if let Some(full) = web.and_then(|base| url::Url::parse(base).ok()?.join(link).ok()) {
        return Some(full.to_string());
    }
    let path = link.trim_start_matches("./").trim_start_matches('/');
    Some(format!("{}/blob/HEAD/{path}", page?.trim_end_matches('/')))
}

/// The address of a picture in a text. Whether the text may show a file is up
/// to who loads it, because a link can lead anywhere.
pub fn picture(address: &str, base: Option<&str>) -> String {
    let is_whole = address.contains("://") || address.starts_with("data:");
    match base {
        Some(base) if !is_whole && base.starts_with('/') => {
            let path = address.trim_start_matches("./").trim_start_matches('/');
            format!("{}/{path}", base.trim_end_matches('/'))
        }
        _ => address.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_folds() {
        let file = |name: &str| Node {
            name: name.to_string(),
            path: None,
            folder: false,
            children: Vec::new(),
        };
        let folder = |name: &str, children| Node {
            folder: true,
            children,
            ..file(name)
        };
        let nodes = vec![
            folder(
                "src",
                vec![folder("tide", vec![file("a.rs")]), file("lib.rs")],
            ),
            folder("empty", Vec::new()),
            file("README.md"),
        ];
        let doc = Doc::of([Block::Tree { nodes }]);
        let show = |folds: &Folds| {
            let pieces = pieces(&doc, folds).into_iter();
            let lines = pieces.map(|piece| match piece {
                Piece::Node(branch) => format!("{}{}", "-".repeat(branch.depth), branch.name),
                Piece::Gap => "end".to_string(),
                other => panic!("a tree: {other:?}"),
            });
            lines.collect::<Vec<_>>().join(" ")
        };
        let mut folds = Folds::new();
        assert_eq!(show(&folds), "src empty README.md end");
        folds.insert("/src".to_string(), true);
        folds.insert("/src/tide".to_string(), true);
        assert_eq!(show(&folds), "src -tide --a.rs -lib.rs empty README.md end");
        let all = pieces(&doc, &folds);
        assert!(
            all[0].is_link() && !all[4].is_link(),
            "an empty folder stays"
        );
    }

    #[test]
    fn links_stay_on_the_web() {
        let page = Some("https://github.com/acorn/ferry");
        let folder = Some("/code/ferry/");
        let go = |link: &str| target(link, folder, page);
        assert_eq!(go("https://x.dev").as_deref(), Some("https://x.dev"));
        assert_eq!(
            go("./docs/a.md#b").as_deref(),
            Some("https://github.com/acorn/ferry/blob/HEAD/docs/a.md#b")
        );
        for link in [
            "file:///etc/passwd",
            "ssh://host",
            "x-apple:y",
            "#top",
            "//x.dev",
            "",
        ] {
            assert_eq!(go(link), None, "{link}");
        }
        assert_eq!(target("docs/a.md", None, None), None);
        let base = Some("https://github.com/acorn/ferry/blob/main/docs/README.md");
        assert_eq!(
            target("../a.md", base, page).as_deref(),
            Some("https://github.com/acorn/ferry/blob/main/a.md")
        );
    }

    #[test]
    fn a_picture_of_a_local_text_is_a_file() {
        assert_eq!(picture("./a.png", Some("/x/")), "/x/a.png");
        assert_eq!(picture("https://x/a.png", Some("/x/")), "https://x/a.png");
        assert_eq!(picture("a.png", None), "a.png");
    }
}
