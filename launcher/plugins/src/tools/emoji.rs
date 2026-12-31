//! Emoji by their names.

use super::{asked, found, hands, item, paste, plain, unknown};
use navgator_core::{
    item::{Icon, Item, Tier},
    plugin::{Action, Batch, Info, Kind, Plugin, Scan, Sink, Step, Values},
};

const ID: &str = "emoji";
const FEW: usize = 6;
const MANY: usize = 300;

#[derive(Default)]
pub struct Emoji;

/// Every word starts a word of the name or of a short code.
fn search(text: &str) -> Vec<Item> {
    let (words, only) = asked(text, ID);
    let words = words.to_lowercase();
    let words = words.split_whitespace().collect::<Vec<_>>();
    if words.is_empty() && !only {
        return Vec::new();
    }
    let names = |emoji: &emojis::Emoji| {
        let codes = emoji.shortcodes().map(|code| code.replace('_', " "));
        std::iter::once(emoji.name().to_lowercase()).chain(codes).collect::<Vec<_>>().join(" ")
    };
    let fits = |emoji: &&emojis::Emoji| {
        let names = names(emoji);
        let mut parts = words.iter();
        parts.all(|word| names.split([' ', '-']).any(|part| part.starts_with(word)))
    };
    let mut all = emojis::iter().filter(fits).collect::<Vec<_>>();
    // A whole name first, then a short one. The order of Unicode comes last.
    let whole = words.join(" ");
    all.sort_by_key(|emoji| {
        (
            emoji.name() != whole,
            !emoji.name().starts_with(&whole),
            words.is_empty() || emoji.name().len() > 24,
        )
    });
    let all = all.into_iter().take(if only { MANY } else { FEW }).map(|emoji| {
        let mut item = item(format!("emoji:{emoji}"), ID, emoji.name(), emoji.as_str());
        item.about = emoji.shortcode().map(|code| format!(":{code}:"));
        item.facts.insert("holds".to_string(), format!("{} {text}", names(emoji)));
        item.tier = if only { Tier::Here } else { Tier::Others };
        item
    });
    all.collect()
}

impl Plugin for Emoji {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Emoji".to_string(),
            about: "Paste an emoji by its name (the Unicode list, built in)".to_string(),
            icon: Icon::glyph("\u{f118}"),
            source: plain(),
            kinds: vec![Kind::new(ID, "Emoji", "")],
            near: true,
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        found(scan.search.as_deref().map(search).unwrap_or_default(), &sink);
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.kind == ID {
            hands(1000).to_vec()
        } else {
            Vec::new()
        }
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let emoji = item.and_then(|item| item.id.as_str().strip_prefix("emoji:"));
        sink.finish(emoji.map(|emoji| paste(emoji, action == "paste")).ok_or_else(unknown));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_finds_its_emoji() {
        let first = |text: &str| search(text).first().map(|item| item.id.to_string());
        assert_eq!(first("rocket").as_deref(), Some("emoji:🚀"));
        assert_eq!(first("thumbs up").as_deref(), Some("emoji:👍"));
        assert!(search("moon").len() <= FEW && search("in:emoji").len() == MANY);
        assert!(search("qwxz").is_empty());
    }
}
