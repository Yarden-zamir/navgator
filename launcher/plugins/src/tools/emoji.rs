//! Emoji by their names.

use super::{asked, hands, item, paste, unknown};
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
    let words = words.join(" ").to_lowercase();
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
        item.add_fact("holds", format!("{} {text}", names(emoji)));
        item.tier = if only { Tier::Here } else { Tier::Others };
        item
    });
    all.collect()
}

impl Plugin for Emoji {
    fn info(&self) -> Info {
        Info::new(ID, "Emoji", Icon::glyph("\u{f118}"))
            .about("Paste an emoji by its name (the Unicode list, built in)")
            .brings([Kind::new(ID, "Emoji", "")])
            .near()
    }

    fn search(&self, _: &Scan, text: &str, sink: Sink<Batch>) {
        sink.end(Ok(Batch::Put(search(text))));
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
    use crate::tests::{brings, runs};

    #[test]
    fn a_name_finds_its_emoji() {
        let find = |text: &str| brings(&super::Emoji, Some(text));
        for (text, emoji) in [("rocket", "🚀"), ("thumbs up", "👍")] {
            let done = runs(&super::Emoji, find(text).first(), "paste").expect("it works");
            assert_eq!(done, super::paste(emoji, true).into());
        }
        assert!(find("moon").len() <= super::FEW && find("in:emoji").len() == super::MANY);
        assert!(find("qwxz").is_empty());
    }
}
