//! How well the words of a query fit an entry, and which of two entries comes
//! first.

// spec: docs/specs/search.md

use crate::{catalog::Entry, item::Tier};
use std::{cmp::Reverse, ops::Range};

/// One text term of a query.
#[derive(Clone, Copy, Debug)]
pub struct Word<'a> {
    pub text: &'a str,
    pub exact: bool,
}

/// How the letters of a word may stand in a text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// Side by side.
    Run,
    /// In order and close together, or each group of them starts a word. So
    /// `navg` does not find `nightly-average-log`.
    Close,
    /// In order.
    Loose,
    /// Side by side, but one or two of them are wrong.
    Typo,
}

/// A word in a text, or all words in an entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Match {
    pub score: i32,
    /// The bytes with the letters, in order. Of an entry, those of its name.
    pub hits: Vec<Range<usize>>,
    /// A word is in the item itself, not only in what is above it.
    pub own: bool,
    /// A word is nowhere but in what is inside of the item.
    pub inside: bool,
}

/// Score an entry. `None` when a word is nowhere in it. With `typos`, a word
/// may also be close to one of its names.
pub fn score<'a>(
    entry: &Entry,
    places: impl Iterator<Item = Place<'a>> + Clone,
    words: &[Word<'_>],
    typos: bool,
    now: i64,
) -> Option<Match> {
    let mut all = Match { own: words.is_empty(), ..Match::default() };
    for word in words {
        // Few texts need them, and this runs for thousands of entries.
        let mut letters = None;
        // The score and whether it is that of the inside.
        let mut best = None;
        let mut seen = false;
        for (at, place) in places.clone().enumerate() {
            if place.inside && (seen || word.text.len() < SHORTEST) {
                continue;
            }
            let fit = if word.exact { Fit::Run } else { place.fit };
            let typo = place.typo.filter(|_| typos && !word.exact);
            let ways = [Some((fit, place.worth)), typo.map(|worth| (Fit::Typo, worth))];
            for (fit, worth) in ways.into_iter().flatten() {
                let found = match place.letters {
                    Some(text) => {
                        let letters =
                            letters.get_or_insert_with(|| word.text.chars().collect::<Vec<_>>());
                        find_letters(letters, text, fit).map(|found| match at {
                            0 => in_bytes(found, place.text),
                            // Nobody shows where the others are.
                            _ => found,
                        })
                    }
                    None => find(word.text, place.text, fit),
                };
                let Some(found) = found else {
                    continue;
                };
                best = best.max(Some(found.score + worth));
                seen |= !place.inside;
                all.inside |= place.inside;
                all.own |= place.own;
                if at == 0 {
                    all.hits.extend(found.hits);
                }
            }
        }
        all.score += best?;
    }
    all.score += base(entry, now);
    all.hits = merged(all.hits);
    Some(all)
}

/// Every picture with a text in it has each letter, so a word needs so many
/// bytes to be looked for inside. The first letters also have to be fast.
const SHORTEST: usize = 3;

/// Everything that a word is looked for in, side by side in memory. The texts of
/// an item lie all over the place, and to collect those of thousands of them
/// took most of the time of a letter.
#[derive(Clone, Debug, Default)]
pub struct Index {
    text: String,
    /// The letters of the texts that are not only ASCII. One quote like ’ is
    /// enough, and to take a long text apart for each key is slow.
    letters: Vec<char>,
    spots: Vec<Spot>,
    /// Where the spots of each entry end.
    ends: Vec<usize>,
}

#[derive(Clone, Debug)]
struct Spot {
    text: Range<usize>,
    letters: Option<Range<usize>>,
    fit: Fit,
    worth: i32,
    typo: Option<i32>,
    own: bool,
    inside: bool,
}

impl Index {
    /// `names` are the facts that are names too.
    pub fn of(entries: &[Entry], names: &[String]) -> Self {
        let mut index = Self::default();
        for entry in entries {
            for Place { text, fit, worth, typo, own, inside, .. } in places(entry, names) {
                let letters = (!text.is_ascii()).then(|| {
                    let start = index.letters.len();
                    index.letters.extend(text.chars());
                    start..index.letters.len()
                });
                let start = index.text.len();
                index.text.push_str(text);
                let text = start..index.text.len();
                index.spots.push(Spot { text, letters, fit, worth, typo, own, inside });
            }
            index.ends.push(index.spots.len());
        }
        index
    }

    /// Those of one entry, its name first.
    pub fn places(&self, at: usize) -> impl Iterator<Item = Place<'_>> + Clone {
        let start = at.checked_sub(1).map_or(0, |before| self.ends[before]);
        self.spots[start..self.ends[at]].iter().map(|spot| {
            let Spot { fit, worth, typo, own, inside, .. } = *spot;
            let letters = spot.letters.clone().map(|range| &self.letters[range]);
            Place { text: &self.text[spot.text.clone()], letters, fit, worth, typo, own, inside }
        })
    }
}

/// So a word in a name always comes before the same one in a picture.
const INSIDE: i32 = -100;

/// A text of an entry where a word can be.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    text: &'a str,
    /// Its letters, when someone has them already and it is not all ASCII.
    letters: Option<&'a [char]>,
    fit: Fit,
    /// What a word in it counts, and what one with a typo does.
    worth: i32,
    typo: Option<i32>,
    own: bool,
    /// The last of an entry, because it only counts when no other one has it.
    inside: bool,
}

/// The name comes first. Names take letters in order. Prose and paths hold every
/// letter in any order, so they must have the word.
fn places<'a>(entry: &'a Entry, names: &'a [String]) -> impl Iterator<Item = Place<'a>> + Clone {
    let item = &entry.item;
    let name = |text, worth, typo| Place {
        text,
        letters: None,
        fit: Fit::Close,
        worth,
        typo,
        own: true,
        inside: false,
    };
    let prose = |text, worth, typo, own| Place {
        text,
        letters: None,
        fit: Fit::Run,
        worth,
        typo,
        own,
        inside: false,
    };
    let owner = item.prefix.iter().map(|prefix| prefix.trim_end_matches('/'));
    let about = item.about.iter().chain(&entry.note);
    // What is in it, such as the whole of a copied text.
    let about = about.map(String::as_str).chain(item.fact("holds"));
    std::iter::once(name(&item.name, 100, Some(60)))
        .chain(owner.map(move |owner| name(owner, 45, Some(25))))
        .chain(item.tags.iter().map(move |tag| name(tag, 35, Some(20))))
        .chain(
            names.iter().filter_map(|fact| item.fact(fact)).map(move |text| name(text, 30, None)),
        )
        .chain(about.map(move |text| prose(text, 0, None, true)))
        .chain(item.above.iter().map(move |above| prose(above, 25, Some(15), false)))
        .chain(item.path.iter().map(move |path| prose(path, 15, None, false)))
        .chain(
            item.inside.iter().map(move |inside| Place {
                inside: true,
                ..prose(inside.text(), INSIDE, None, true)
            }),
        )
}

/// What counts whatever the words are: when it was used, the rules, how near it
/// is, and whether it is hidden.
fn base(entry: &Entry, now: i64) -> i32 {
    let item = &entry.item;
    // Half as much after so many days.
    let recent = |time: Option<i64>, most: f32, half: f32| {
        let days = time.map(|time| now.saturating_sub(time).max(0) as f32 / 86_400.0);
        days.map_or(0, |days| (most * 0.5_f32.powf(days / half)).round() as i32)
    };
    // To open an item here counts more for a while than a change of its files.
    let used = recent(item.opened, 80.0, 3.0) + recent(item.changed, 40.0, 14.0);
    // Far above and below everything else, with room for the rest of the sum.
    const FAR: i32 = i32::MAX / 8;
    let boost = entry.boost.saturating_mul(40).clamp(-FAR, FAR);
    let near = match item.tier {
        Tier::Here => 60,
        Tier::Mine => 30,
        Tier::Ours => 10,
        Tier::Others => 0,
    };
    used + boost + near - if entry.hidden.is_some() { 120 } else { 0 }
}

/// Find a word in a text, whatever the case.
pub fn find(word: &str, text: &str, fit: Fit) -> Option<Match> {
    if word.is_ascii() && text.is_ascii() {
        return find_letters(word.as_bytes(), text.as_bytes(), fit);
    }
    let letters = |text: &str| text.chars().collect::<Vec<_>>();
    Some(in_bytes(find_letters(&letters(word), &letters(text), fit)?, text))
}

/// The same with hits that count bytes and not letters.
fn in_bytes(mut found: Match, text: &str) -> Match {
    let bytes = text.char_indices().map(|(at, _)| at).chain([text.len()]).collect::<Vec<_>>();
    for hit in &mut found.hits {
        *hit = bytes[hit.start]..bytes[hit.end];
    }
    found
}

/// Most texts are ASCII, and their bytes need no copy.
trait Letter: Copy + PartialEq + Into<char> {
    fn low(self) -> Self;

    /// The next place with this letter, whatever the case.
    fn next(text: &[Self], letter: Self) -> Option<usize> {
        text.iter().position(|here| here.is(letter))
    }

    fn is(self, other: Self) -> bool {
        self.low() == other.low()
    }

    fn separates(self) -> bool {
        matches!(self.into(), '/' | '-' | '_' | '.' | ' ' | ':')
    }
}

impl Letter for u8 {
    fn low(self) -> Self {
        self.to_ascii_lowercase()
    }

    fn next(text: &[Self], letter: Self) -> Option<usize> {
        memchr::memchr2(letter.to_ascii_lowercase(), letter.to_ascii_uppercase(), text)
    }
}

impl Letter for char {
    /// One letter for each letter, so that places in the text stay right. Only
    /// the dot of `İ` gets lost, and `istanbul` finds it too.
    fn low(self) -> Self {
        match self.is_ascii() {
            true => self.to_ascii_lowercase(),
            false => self.to_lowercase().next().unwrap_or(self),
        }
    }

    fn next(text: &[Self], letter: Self) -> Option<usize> {
        let letter = letter.low();
        text.iter().position(|here| here.low() == letter)
    }
}

fn starts_word<L: Letter>(text: &[L], at: usize) -> bool {
    at.checked_sub(1).is_none_or(|before| {
        let before = text[before];
        before.separates() || before.into().is_lowercase() && text[at].into().is_uppercase()
    })
}

fn find_letters<L: Letter>(word: &[L], text: &[L], fit: Fit) -> Option<Match> {
    if fit == Fit::Typo {
        return Some(Match { score: typo(word, text)?, ..Match::default() });
    }
    let (score, hits) = match (run(word, text), fit) {
        // Nothing beats the start of the text.
        (Some((start, score)), Fit::Run) | (Some((start @ 0, score)), _) => {
            (score, std::iter::once(start..start + word.len()).collect())
        }
        // One letter alone has no gaps, so `align` would say the same.
        (Some((start, score)), _) if word.len() == 1 => {
            (score, std::iter::once(start..start + 1).collect())
        }
        (None, Fit::Run) => return None,
        _ => align(word, text)?,
    };
    let starts = |hit: &Range<usize>| starts_word(text, hit.start);
    let long = hits.last()?.end - hits[0].start;
    let close = long <= word.len()
        || long <= word.len() + word.len() / 2 && starts(&hits[0])
        || hits.iter().all(starts);
    (fit != Fit::Close || close).then_some(Match { score, hits, ..Match::default() })
}

/// The best place with all letters side by side, and its score.
///
/// Every letter that the user types looks through all copied texts and all
/// paths. So this jumps from one first letter to the next, and stops as soon as
/// nothing better can come.
fn run<L: Letter>(word: &[L], text: &[L]) -> Option<(usize, i32)> {
    let size = word.len() as i32;
    let spare = text.len().checked_sub(word.len())?;
    let first = *word.first()?;
    let basis = 36 * size - 20 - spare.min(40) as i32;
    let mut best = None::<(usize, i32)>;
    let mut start = 0;
    while let Some(more) = L::next(&text[start..=spare], first) {
        start += more;
        // The start of a word, in the same case, as far on as this or further.
        let most = basis + 2 * size + if start == 0 { 204 } else { 36 } - start.min(20) as i32;
        if best.is_some_and(|(_, score)| score >= most) {
            break;
        }
        let here = &text[start..start + word.len()];
        if here.iter().zip(word).all(|(here, letter)| here.is(*letter)) {
            let same_case = here.iter().zip(word).filter(|(here, letter)| here == letter).count();
            let place = match start {
                0 if spare == 0 => 204,
                0 => 84,
                _ if starts_word(text, start) => 36,
                _ => 0,
            };
            let score = basis + 2 * same_case as i32 + place - start.min(20) as i32;
            if best.is_none_or(|(_, best)| score > best) {
                best = Some((start, score));
            }
        }
        start += 1;
        if start > spare {
            break;
        }
    }
    best
}

/// The best places for the letters in order, and their score. Letters side by
/// side count most, then those that start a word. A gap costs.
fn align<L: Letter>(word: &[L], text: &[L]) -> Option<(i32, Vec<Range<usize>>)> {
    // Most texts do not have all letters, and that has to be fast.
    let mut rest = text.iter();
    if !word.iter().all(|letter| rest.any(|here| here.is(*letter))) {
        return None;
    }
    // For each letter, all places where it can stand: the place, the best score
    // up to there, and the one of the letter before that leads to it.
    let mut rows = Vec::<Vec<(usize, i32, usize)>>::new();
    for letter in word {
        let before = rows.last();
        // The best way that leaves a gap, as if the gap went to the start, and
        // how many places are in it. So each place is looked at once.
        let (mut far, mut seen) = (None, 0);
        let places = text.iter().enumerate().filter(|(_, here)| here.is(*letter));
        let row = places.filter_map(|(at, here)| {
            let starts = i32::from(starts_word(text, at));
            let (score, from) = match before {
                None => (if at == 0 { 24 } else { 12 * starts } - at.min(20) as i32, 0),
                Some(before) => {
                    while let Some((last, score, _)) = before.get(seen).filter(|one| one.0 < at) {
                        // Of equal ones, the nearest.
                        far = far.max(Some((score + *last as i32, seen)));
                        seen += 1;
                    }
                    let near = seen.checked_sub(1).filter(|near| before[*near].0 + 1 == at);
                    let near = near.map(|near| (before[near].1 + 26, near));
                    near.max(far.map(|(score, from)| (score - 4 - at as i32, from)))?
                }
            };
            Some((at, score + 16 + 24 * starts + 2 * i32::from(here == letter), from))
        });
        let row = row.collect();
        rows.push(row);
    }
    let ends = rows.last()?.iter().enumerate();
    let (mut from, (_, score, _)) = ends.min_by_key(|(_, (_, score, _))| Reverse(*score))?;
    let mut hits = Vec::new();
    for row in rows.iter().rev() {
        let (at, _, before) = row[from];
        hits.push(at..at + 1);
        from = before;
    }
    Some((score - (text.len() - word.len()).min(40) as i32, merged(hits)))
}

/// In order, and one range where they touch.
fn merged(mut hits: Vec<Range<usize>>) -> Vec<Range<usize>> {
    hits.sort_unstable_by_key(|hit| (hit.start, hit.end));
    let mut all = Vec::<Range<usize>>::new();
    for hit in hits {
        match all.last_mut() {
            Some(last) if hit.start <= last.end => last.end = last.end.max(hit.end),
            _ => all.push(hit),
        }
    }
    all
}

/// The score when the text, the start of it or a word in it is this word with
/// one wrong letter, or with two in a long word.
fn typo<L: Letter>(word: &[L], text: &[L]) -> Option<i32> {
    let size = word.len();
    let most = match size {
        0..3 => return None,
        3..7 => 1,
        _ => 2,
    };
    let starts = [size - 1, size, size + 1].into_iter().filter_map(|size| text.get(..size));
    let words = text.split(|letter| letter.separates());
    let parts = std::iter::once((text, 90));
    let parts = parts.chain(starts.map(|part| (part, 75))).chain(words.map(|part| (part, 65)));
    let scores = parts.filter_map(|(part, worth)| {
        let edits = edits(word, part, most).filter(|edits| *edits > 0)?;
        Some(worth - 30 * edits as i32 - 4 * part.len().abs_diff(size) as i32)
    });
    scores.max()
}

/// How many letters to add, drop, replace or swap with the next one until both
/// are the same. `None` when it takes more than `most`.
fn edits<L: Letter>(left: &[L], right: &[L], most: usize) -> Option<usize> {
    if left.len().abs_diff(right.len()) > most {
        return None;
    }
    let same = left.iter().zip(right).take_while(|(left, right)| left.is(**right)).count();
    let (left, right) = (&left[same..], &right[same..]);
    if left.is_empty() || right.is_empty() {
        return Some(left.len().max(right.len()));
    }
    let most = most.checked_sub(1)?;
    let swapped = left.len() > 1 && right.len() > 1 && left[0].is(right[1]) && left[1].is(right[0]);
    let ways = [(1, 0), (0, 1), (1, 1)].into_iter().chain(swapped.then_some((2, 2)));
    ways.filter_map(|(drop, add)| edits(&left[drop..], &right[add..], most))
        .min()
        .map(|rest| rest + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::{build, Hidden},
        item::{Item, ItemId},
    };

    fn worth(word: &str, text: &str, fit: Fit) -> Option<i32> {
        find(word, text, fit).map(|found| found.score)
    }

    /// The same, one place after the other.
    fn plain<L: Letter>(word: &[L], text: &[L]) -> Option<(usize, i32)> {
        let size = word.len() as i32;
        let spare = text.len().checked_sub(word.len())?;
        let first = word.first()?.low();
        let runs = text.windows(word.len()).enumerate().filter(|(_, here)| {
            // Most places end at the first letter, and that has to be fast.
            here[0].low() == first && here.iter().zip(word).all(|(here, letter)| here.is(*letter))
        });
        let scores = runs.map(|(start, here)| {
            let same_case = here.iter().zip(word).filter(|(here, letter)| here == letter).count();
            let place = match start {
                0 if spare == 0 => 204,
                0 => 84,
                _ if starts_word(text, start) => 36,
                _ => 0,
            };
            let away = start.min(20) + spare.min(40);
            (start, 36 * size - 20 + 2 * same_case as i32 + place - away as i32)
        });
        scores.min_by_key(|(_, score)| Reverse(*score))
    }

    #[test]
    fn the_fast_way_finds_the_same_place() {
        let mut seed = 7_u32;
        let mut next = |most: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % most
        };
        for _ in 0..60_000 {
            let mut text =
                |size: usize| (0..size).map(|_| b"aAbBt- /."[next(9)]).collect::<Vec<_>>();
            let word = text(3);
            let (word, text) = (&word[..1 + text(1)[0] as usize % 3], text(70));
            let text = &text[..text.len() - usize::from(text[0]) % 68];
            assert_eq!(run(word, text), plain(word, text), "{word:?} in {text:?}");
            let chars = |text: &[u8]| text.iter().map(|b| char::from(*b)).collect::<Vec<_>>();
            assert_eq!(run(&chars(word), &chars(text)), plain(word, text));
            // At the start of the text, `run` is the one that counts.
            if let Some((start @ 1.., score)) = run(&word[..1], text) {
                let hits = std::iter::once(start..start + 1).collect::<Vec<_>>();
                assert_eq!(align(&word[..1], text), Some((score, hits)), "{word:?} in {text:?}");
            }
        }
    }

    // spec: docs/specs/search.md#4
    #[test]
    fn the_better_a_word_stands_the_more_it_counts() {
        let texts = ["tide", "tidepool", "my-tide-app", "app-my-tide", "t_i_d_e_x", "reef"];
        let worth = texts.map(|text| worth("tide", text, Fit::Loose));
        assert!(worth.is_sorted_by(|better, worse| better > worse), "{worth:?}");
        let run = |text| self::worth("tide", text, Fit::Run);
        assert!(run("my-tide-abc") > run("my-abc-tide"));
        assert!(run("my tide") > run("mytide "));
        for (word, text, hits) in [
            ("tide", "tidepool", "tide"),
            ("mp", "example-moon-phase", "m p"),
            ("tp", "tidePool", "t P"),
        ] {
            let found = find(word, text, Fit::Loose).expect(text).hits;
            let found = found.into_iter().map(|hit| &text[hit]).collect::<Vec<_>>();
            assert_eq!(found.join(" "), hits);
        }
    }

    // spec: docs/specs/search.md#4
    #[test]
    fn each_fit_finds_its_own() {
        for (word, text, fit, fits) in [
            ("navg", "navgator", Fit::Close, true),
            ("navgtr", "navigator", Fit::Close, true),
            ("prj", "my-project", Fit::Close, true),
            ("fbo", "feat-branch-one", Fit::Close, true),
            ("dK", "demoKit", Fit::Close, true),
            ("navg", "nightly-average-log", Fit::Close, false),
            ("navg", "nightly-average-log", Fit::Loose, true),
            ("navg", "engine-daily-average-graph", Fit::Close, false),
            ("nav", "native-app", Fit::Close, false),
            ("nav", "openapi-v1", Fit::Close, false),
            ("nav", "allow-inactive", Fit::Close, false),
            ("pool", "tidepool", Fit::Run, true),
            ("tp", "tidepool", Fit::Run, false),
            ("tdie", "tidepool", Fit::Typo, true),
            ("tidepol", "tidepool", Fit::Typo, true),
            ("kithsn", "kitshn", Fit::Typo, true),
            ("ab", "abc", Fit::Typo, false),
            ("reaf", "reef", Fit::Typo, true),
            ("raaf", "reef", Fit::Typo, false),
        ] {
            assert_eq!(find(word, text, fit).is_some(), fits, "{word} in {text}, {fit:?}");
        }
    }

    // spec: docs/specs/search.md#15
    #[test]
    fn what_is_inside_counts_less_than_any_name() {
        let of = |name: &str, inside: Option<&str>| {
            let mut item = Item::new(ItemId::new("x"), "picture", name);
            item.inside = inside.map(|text| crate::item::Inside::new(text, "In the picture"));
            build([("x", &item)], &Default::default(), &[], 0).entries.remove(0)
        };
        let find = |entry: &Entry, text| {
            let words = [Word { text, exact: false }];
            super::score(entry, places(entry, &[]), &words, false, 0)
        };
        let inside = find(&of("reef", Some("the lantern of tide")), "lantern").expect("inside");
        assert!(inside.inside && inside.own && inside.hits.is_empty());
        let both = find(&of("lantern", Some("a lantern")), "lantern").expect("the name");
        assert!(!both.inside, "the name says it already");
        let weak = find(&of("my-old-lantern-and-more-of-it", None), "lantern").expect("a name");
        let best = find(&of("reef", Some("lantern")), "lantern").expect("inside");
        assert!(both.score > best.score && weak.score > best.score);
        assert!(find(&of("reef", Some("la")), "la").is_none(), "two letters are everywhere");
    }

    /// How long this thread worked, in nanoseconds. The wait for a busy Mac is
    /// not in it.
    fn worked() -> u64 {
        extern "C" {
            fn clock_gettime_nsec_np(clock: u32) -> u64;
        }
        const THREAD: u32 = 16;
        // SAFETY: it only reads a clock.
        unsafe { clock_gettime_nsec_np(THREAD) }
    }

    // spec: docs/specs/search.md#14
    #[test]
    fn a_long_text_takes_no_longer_than_its_length() {
        let word = "a".repeat(100);
        // The best of a few tries: a busy Mac is slower, also while it works.
        let time = |pairs: usize| {
            let text = format!("x{}", "ab".repeat(pairs));
            let tries = (0..7).map(|_| {
                let start = worked();
                assert!(worth(&word, &text, Fit::Loose).is_some());
                worked() - start
            });
            tries.min().expect("a few tries")
        };
        // Four times the text. With its square it would be sixteen times.
        let (short, long) = (time(1_000), time(4_000));
        assert!(long < short * 10, "{short:?}, then {long:?}");
    }

    #[test]
    fn a_dotted_capital_i_is_an_i() {
        for word in ["\u{130}", "\u{130}st", "\u{130}stanbul", "istanbul", "ist", "\u{130}bul"] {
            let found = find(word, "\u{130}stanbul", Fit::Loose).expect(word);
            assert_eq!(found.hits[0].start, 0, "{word}");
        }
        let found = find("bul", "\u{130}stanbul", Fit::Run).expect("the end of it");
        assert_eq!(found.hits[0], 6..9, "bytes, not letters");
    }

    /// A plugin can send any number.
    #[test]
    fn a_time_at_the_end_of_all_numbers_is_very_old_or_new() {
        let score = |changed| {
            let mut item = Item::new(ItemId::new("x:reef"), "repo", "tidepool");
            item.changed = changed;
            base(&Entry { item, ..Entry::default() }, 1_000_000)
        };
        assert_eq!(score(Some(i64::MIN)), score(None));
        assert_eq!(score(Some(i64::MAX)), score(Some(1_000_000)));
    }

    // spec: docs/specs/search.md#5
    #[test]
    fn an_entry_counts_for_its_words_its_use_and_its_rules() {
        const DAY: i64 = 86_400;
        let score = |change: &dyn Fn(&mut Entry)| {
            let mut item = Item::new(ItemId::new("x:reef"), "repo", "tidepool");
            item.prefix = Some("acorn/".to_string());
            item.about = Some("Realtime tide charts".to_string());
            let mut entry = build([("x", &item)], &Default::default(), &[], 0).entries.remove(0);
            change(&mut entry);
            let words = ["acorn", "tide", "pool"].map(|text| Word { text, exact: false });
            let found = score(
                &entry,
                super::places(&entry, &["branch".to_string()]),
                &words,
                false,
                90 * DAY,
            )
            .expect("all words fit");
            assert_eq!(
                found.hits[..],
                *std::slice::from_ref(&(0..8)),
                "two words side by side are one hit"
            );
            found.score
        };
        let opened = |day: i64| score(&|entry| entry.item.opened = Some(day * DAY));
        let boost = |boost: i32| score(&|entry| entry.boost = boost);
        let order = [
            boost(i32::MAX),
            boost(9),
            opened(90),
            opened(89),
            opened(60),
            score(&|entry| entry.item.tier = Tier::Mine),
            score(&|entry| entry.hidden = Some(Hidden::ByUser)),
            boost(-9),
            boost(i32::MIN),
        ];
        assert!(order.is_sorted_by(|better, worse| better > worse), "{order:?}");
        let word = [Word { text: "tides", exact: false }];
        let entry = Item::new(ItemId::new("x:reef"), "repo", "reef");
        let catalog = build([("x", &entry)], &Default::default(), &[], 0);
        assert_eq!(
            super::score(
                &catalog.entries[0],
                super::places(&catalog.entries[0], &[]),
                &word,
                false,
                0
            ),
            None
        );
    }

    /// The texts side by side give what the texts of the items give.
    #[test]
    fn the_index_changes_no_match() {
        let texts = ["reef’s tide", "Tide pool", "שלום tide", "İstanbul", "tide", "t-i-d-e’"];
        let items = texts.iter().enumerate().map(|(at, text)| {
            let mut item = Item::new(ItemId::new(format!("x:{at}")), "clip", *text);
            item.about = Some(texts[(at + 1) % texts.len()].to_string());
            item.path = Some(format!("/c/{}", texts[(at + 2) % texts.len()]));
            item.facts.insert("holds".to_string(), texts.join(" ’ "));
            item
        });
        let items = items.collect::<Vec<_>>();
        let catalog = build(items.iter().map(|item| ("x", item)), &Default::default(), &[], 0);
        let index = catalog.index();
        for word in ["tide", "TIDE", "t", "ist", "reef", "שלום", "tdie", "’", "td", "none"] {
            for (typos, exact) in [(false, false), (true, false), (false, true)] {
                let words = [Word { text: word, exact }];
                for (at, entry) in catalog.entries.iter().enumerate() {
                    let plain = score(entry, places(entry, &[]), &words, typos, 0);
                    assert_eq!(score(entry, index.places(at), &words, typos, 0), plain, "{word}");
                }
            }
        }
    }
}
