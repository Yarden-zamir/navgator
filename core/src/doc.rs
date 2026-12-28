//! What a preview shows. A plugin says what there is; the front end draws it.

use crate::{
    item::{Icon, ItemId, Site},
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
        Self {
            blocks: blocks.into_iter().collect(),
        }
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
        #[serde(default)]
        base: Option<String>,
        /// The folder on this disk whose files the text may show as pictures.
        /// Without one it shows no file at all, whatever it names.
        #[serde(default, skip_serializing_if = "Option::is_none")]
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
        #[serde(default)]
        title: Option<String>,
        rows: Vec<Row>,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fact {
    #[serde(default)]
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    #[serde(default)]
    pub icon: Option<Icon>,
    pub text: String,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub tone: Tone,
    #[serde(default)]
    pub to: Option<Link>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Link {
    Item(ItemId),
    Url(String),
    Action(Box<Action>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub name: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub folder: bool,
    #[serde(default)]
    pub children: Vec<Node>,
}
