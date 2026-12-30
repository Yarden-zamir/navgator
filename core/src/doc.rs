//! What a preview shows. A plugin says what there is; the front end draws it.

use crate::{
    item::{Icon, Item, ItemId, Site},
    plugin::Action,
};
use serde::{Deserialize, Serialize};

/// A preview. Each version replaces the one before, so a plugin can send what
/// it has first and the slow parts later.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub blocks: Vec<Block>,
}

impl Doc {
    pub fn of(blocks: impl IntoIterator<Item = Block>) -> Self {
        Self { blocks: blocks.into_iter().collect() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "block", rename_all = "kebab-case")]
pub enum Block {
    Title {
        text: String,
    },
    Note {
        text: String,
    },
    /// `base` completes relative links and pictures.
    Markdown {
        text: String,
        base: Option<String>,
        /// The folder on this disk whose files the text may show as pictures.
        /// Without one it shows no file at all, whatever it names.
        #[serde(skip_serializing_if = "Option::is_none")]
        pictures: Option<String>,
    },
    /// Short pairs in one line, such as language and stars.
    Facts {
        facts: Vec<Fact>,
    },
    /// Text in columns, such as a log.
    Lines {
        lines: Vec<Vec<Span>>,
    },
    /// Rows that lead somewhere.
    Rows {
        title: Option<String>,
        rows: Vec<Row>,
    },
    /// Real items, with all that can be done with them. The list knows them
    /// from then on.
    Items {
        title: Option<String>,
        items: Vec<Item>,
    },
    /// A folder tree; children come with it or stay out.
    Tree {
        nodes: Vec<Node>,
    },
    /// The website itself, live. It fills the preview.
    Site(Site),
    Image {
        icon: Icon,
    },
}

impl Block {
    pub fn title(text: impl Into<String>) -> Self {
        Self::Title { text: text.into() }
    }

    pub fn note(text: impl Into<String>) -> Self {
        Self::Note { text: text.into() }
    }

    pub fn facts(facts: impl IntoIterator<Item = Fact>) -> Self {
        Self::Facts { facts: facts.into_iter().collect() }
    }

    pub fn items(title: &str, items: impl IntoIterator<Item = Item>) -> Self {
        let title = Some(title.to_string()).filter(|title| !title.is_empty());
        Self::Items { title, items: items.into_iter().collect() }
    }

    /// Without a title when it is empty.
    pub fn rows(title: &str, rows: impl IntoIterator<Item = Row>) -> Self {
        let title = Some(title.to_string()).filter(|title| !title.is_empty());
        Self::Rows { title, rows: rows.into_iter().collect() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    pub icon: Option<Icon>,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    #[serde(default)]
    pub tone: Tone,
    #[serde(default)]
    pub bold: bool,
}

impl Fact {
    /// An empty `icon` is none.
    pub fn new(icon: &str, text: impl Into<String>) -> Self {
        Self { icon: Icon::glyph(icon), text: text.into() }
    }
}

impl Span {
    pub fn new(text: impl Into<String>, tone: Tone) -> Self {
        Self { text: text.into(), tone, bold: false }
    }

    pub fn bold(self) -> Self {
        Self { bold: true, ..self }
    }
}

/// Colors by meaning, so that each theme picks its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tone {
    #[default]
    Plain,
    Quiet,
    Accent,
    Good,
    Wait,
    Bad,
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Purple,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub icon: Option<Icon>,
    pub text: String,
    pub about: Option<String>,
    #[serde(default)]
    pub tone: Tone,
    pub to: Option<Link>,
}

impl Row {
    /// An empty `icon` is none.
    pub fn new(icon: &str, text: impl Into<String>) -> Self {
        Self { icon: Icon::glyph(icon), text: text.into(), ..Self::default() }
    }

    /// An empty text says nothing.
    pub fn about(self, about: impl Into<String>) -> Self {
        Self { about: Some(about.into()).filter(|about| !about.is_empty()), ..self }
    }

    pub fn tone(self, tone: Tone) -> Self {
        Self { tone, ..self }
    }

    pub fn to(self, to: impl Into<Option<Link>>) -> Self {
        Self { to: to.into(), ..self }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Link {
    Item(ItemId),
    Url(String),
    Action(Box<Action>),
}

impl Link {
    pub fn url(url: impl Into<String>) -> Self {
        Self::Url(url.into())
    }

    pub fn action(action: Action) -> Self {
        Self::Action(Box::new(action))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub name: String,
    pub path: Option<String>,
    #[serde(default)]
    pub folder: bool,
    #[serde(default)]
    pub children: Vec<Node>,
}
