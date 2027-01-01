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
            let Way { fit, worth, typo, own, inside } = place.way;
            if inside && (seen || word.text.len() < SHORTEST) {
                continue;
            }
            let fit = if word.exact { Fit::Run } else { fit };
            let typo = typo.filter(|_| typos && !word.exact);
            let ways = [Some((fit, worth)), typo.map(|worth| (Fit::Typo, worth))];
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
                seen |= !inside;
                all.inside |= inside;
                all.own |= own;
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
    way: Way,
}

impl Index {
    /// `names` are the facts that are names too.
    pub fn of(entries: &[Entry], names: &[String]) -> Self {
        let mut index = Self::default();
        for entry in entries {
            for (text, way) in places(entry, names) {
                let letters = (!text.is_ascii()).then(|| {
                    let start = index.letters.len();
                    index.letters.extend(text.chars());
                    start..index.letters.len()
                });
                let start = index.text.len();
                index.text.push_str(text);
                let text = start..index.text.len();
                index.spots.push(Spot { text, letters, way });
            }
            index.ends.push(index.spots.len());
        }
        index
    }

    /// Those of one entry, its name first.
    pub fn places(&self, at: usize) -> impl Iterator<Item = Place<'_>> + Clone {
        let start = at.checked_sub(1).map_or(0, |before| self.ends[before]);
        self.spots[start..self.ends[at]].iter().map(|spot| {
            let letters = spot.letters.clone().map(|range| &self.letters[range]);
            Place { text: &self.text[spot.text.clone()], letters, way: spot.way }
        })
    }
}

/// So a word in a name always comes before the same one in a picture.
const INSIDE: i32 = -100;

/// A text of an entry where a word can be.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    text: &'a str,
    /// Its letters, when it is not all ASCII.
    letters: Option<&'a [char]>,
    way: Way,
}

/// How a word is looked for in a text.
#[derive(Clone, Copy, Debug)]
struct Way {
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
fn places<'a>(entry: &'a Entry, names: &'a [String]) -> impl Iterator<Item = (&'a str, Way)> {
    let item = &entry.item;
    let name = |worth, typo| Way { fit: Fit::Close, worth, typo, own: true, inside: false };
    let prose = move |worth, typo, own| Way { fit: Fit::Run, own, ..name(worth, typo) };
    let owner = item.prefix.iter().map(|prefix| prefix.trim_end_matches('/'));
    let about = item.about.iter().chain(&entry.note).map(String::as_str);
    let all = |texts: &'a [String], way| texts.iter().map(move |text| (text.as_str(), way));
    std::iter::once((item.name.as_str(), name(100, Some(60))))
        .chain(owner.map(move |owner| (owner, name(45, Some(25)))))
        .chain(all(&item.tags, name(35, Some(20))))
        .chain(names.iter().filter_map(move |fact| Some((item.fact(fact)?, name(30, None)))))
        // What is in it, such as the whole of a copied text.
        .chain(about.chain(item.fact("holds")).map(move |text| (text, prose(0, None, true))))
        .chain(all(&item.above, prose(25, Some(15), false)))
        .chain(item.path.iter().map(move |path| (path.as_str(), prose(15, None, false))))
        .chain(
            item.inside.iter().map(move |inside| {
                (inside.text(), Way { inside: true, ..prose(INSIDE, None, true) })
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

/// What the word counts when all its letters stand here, side by side.
fn worth<L: Letter>(word: &[L], text: &[L], start: usize) -> Option<i32> {
    let (here, spare) = (&text[start..start + word.len()], text.len() - word.len());
    if !here.iter().zip(word).all(|(here, letter)| here.is(*letter)) {
        return None;
    }
    let same_case = here.iter().zip(word).filter(|(here, letter)| here == letter).count();
    let place = match start {
        0 if spare == 0 => 204,
        0 => 84,
        _ if starts_word(text, start) => 36,
        _ => 0,
    };
    let away = start.min(20) + spare.min(40);
    Some(36 * word.len() as i32 - 20 + 2 * same_case as i32 + place - away as i32)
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
        if let Some(score) = worth(word, text, start) {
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
        catalog::{build, Marks},
        config::Rule,
        dice::cases,
        item::{Inside, Item, ItemId},
        list::{Ask, Row, View},
        tests::items,
    };

    // spec: docs/specs/search.md#4
    #[test]
    fn a_word_is_found_where_its_letters_are() {
        cases(5_000, |dice| {
            let letters = *dice.pick(&["aAbBt- /.", "iI\u{130}éÉß漢a-"]);
            let (word, text) = (dice.text(letters, 4), dice.text(letters, 70));
            let [small, all] = [&word, &text].map(|text| text.chars().map(Letter::low).collect());
            let (small, all): (Vec<char>, Vec<char>) = (small, all);
            let why = || format!("{word:?} in {text:?}");
            let [run, close, loose] =
                [Fit::Run, Fit::Close, Fit::Loose].map(|fit| find(&word, &text, fit));
            let mut rest = all.iter();
            let in_order = small.iter().all(|letter| rest.any(|here| here == letter));
            let together = all.windows(small.len().max(1)).any(|here| *here == small);
            let has = (run.is_some(), loose.is_some());
            assert_eq!(has, (together, in_order && !small.is_empty()), "{}", why());
            for found in [&run, &close, &loose].into_iter().flatten() {
                let hits = found.hits.iter().flat_map(|hit| text[hit.clone()].chars());
                assert!(hits.map(Letter::low).eq(small.iter().copied()), "{}", why());
            }
            // The quick way jumps over places, and finds the best of all.
            let [word, text] = [&word, &text].map(|text| text.chars().collect::<Vec<_>>());
            let places = (0..=text.len().saturating_sub(word.len())).filter(|_| together);
            let best = places.filter_map(|at| Some((at, worth(&word, &text, at)?)));
            let best = best.min_by_key(|(_, score)| Reverse(*score));
            assert_eq!(super::run(&word, &text), best, "{}", why());
            assert!(loose.map(|found| found.score) >= run.map(|found| found.score), "{}", why());
        });
    }

    // spec: docs/specs/search.md#4,6
    #[test]
    fn each_fit_finds_its_own() {
        for (word, text, fit, fits) in [
            ("navg", "navgator", Fit::Close, true),
            ("navgtr", "navigator", Fit::Close, true),
            ("fbo", "feat-branch-one", Fit::Close, true),
            ("tidpol", "my-tidepool", Fit::Close, true),
            ("dK", "demoKit", Fit::Close, true),
            ("navg", "nightly-average-log", Fit::Close, false),
            ("nav", "native-app", Fit::Close, false),
            ("nav", "openapi-v1", Fit::Close, false),
            ("nav", "allow-inactive", Fit::Close, false),
            // A turned, a wrong, a missing and a new letter.
            ("tdie", "tidepool", Fit::Typo, true),
            ("reaf", "reef", Fit::Typo, true),
            ("tidepol", "tidepool", Fit::Typo, true),
            ("tidepol", "my-tidepool", Fit::Typo, true),
            ("kitshhn", "kitshn", Fit::Typo, true),
            ("kithsn", "kitshn", Fit::Typo, true),
            ("lantrn", "lantern", Fit::Typo, true),
            ("tidpeol", "tidepool", Fit::Typo, true),
            ("raaf", "reef", Fit::Typo, false),
            ("ab", "abc", Fit::Typo, false),
        ] {
            assert_eq!(find(word, text, fit).is_some(), fits, "{word} in {text}, {fit:?}");
        }
    }

    // spec: docs/specs/search.md#4
    #[test]
    fn the_better_a_word_stands_the_more_it_counts() {
        let texts = ["tide", "tidepool", "my-tide-app", "app-my-tide", "t_i_d_e_x", "stilde"];
        let scores = texts.map(|text| find("tide", text, Fit::Loose).map(|found| found.score));
        assert!(scores.is_sorted_by(|better, worse| better > worse), "{scores:?}");
        let scores =
            ["tide", "my-tide", "mytide", "tide-of-it"].map(|text| find("te", text, Fit::Loose));
        assert_eq!(scores.map(|found| found.map(|found| found.score)), [75, 57, 23, 69].map(Some));
        let scores = ["te", "team", "my-te"].map(|text| find("te", text, Fit::Run));
        assert_eq!(scores.map(|found| found.map(|found| found.score)), [260, 138, 86].map(Some));
        let typos = ["tdie", "tdiepool", "my-tdie"];
        let scores = typos.map(|text| find("tide", text, Fit::Typo).map(|found| found.score));
        assert!(scores.is_sorted_by(|better, worse| better > worse), "{scores:?}");
    }

    /// The items stand in the order in which a search has to give them. Their
    /// names say the opposite.
    fn in_order(items: &[Item], rules: &[Rule], now: i64) {
        let mut catalog = build(items.iter().map(|item| ("x", item)), &Marks::new(), rules, now);
        catalog.names_in = vec!["branch".to_string()];
        let view = View::of(&catalog, &Ask { text: "tide".to_string(), now, ..Ask::default() });
        let rows = view.rows.iter().map(|row| match row {
            Row::Item(row) => {
                // Only what is in the name shows, and that it is inside only without a name.
                let (name, inside) = (&catalog.entries[row.entry].item.name, row.inside);
                assert!(row.hits.is_empty() == (name != "tide") && (!inside || name == "c"));
                row.entry
            }
            other => panic!("{other:?}"),
        });
        assert!(rows.clone().eq(0..items.len()), "{:?}", rows.collect::<Vec<_>>());
    }

    // spec: docs/specs/search.md#4,15
    #[test]
    fn a_name_counts_more_than_what_is_around_it() {
        let mut items = items(
            r#"
repo tide
repo i prefix=tide/
repo h tags=["tide"]
repo g facts={"branch":"tide"}
repo f path=tide
repo d about=tide
repo e facts={"holds":"tide"}
repo c
"#,
        );
        for at in [0, 7] {
            items[at].inside = Some(Inside::new("tide", "In the picture"));
        }
        in_order(&items, &[], 0);
        let catalog = build([("x", &items[0])], &Marks::new(), &[], 0);
        let view = View::of(&catalog, &Ask { text: "de ti".to_string(), ..Ask::default() });
        assert!(
            matches!(&view.rows[0], Row::Item(row) if row.hits.len() == 1 && row.hits[0] == (0..4)),
            "one hit"
        );
        let catalog = build([("x", &items[7])], &Marks::new(), &[], 0);
        for (text, found) in [("tid", true), ("ti", false), ("tdie", false)] {
            let view = View::of(&catalog, &Ask { text: text.to_string(), ..Ask::default() });
            assert_eq!(view.found == 1, found, "{text}");
            assert!(view.rows.iter().all(|row| matches!(row, Row::Item(row) if row.inside)));
        }
    }

    // spec: docs/specs/search.md#5
    #[test]
    fn what_was_used_last_and_is_near_comes_first() {
        const DAY: i64 = 86_400;
        let item = |change: &dyn Fn(&mut Item)| {
            let mut item = Item { about: Some("tide".to_string()), ..Item::default() };
            change(&mut item);
            item
        };
        let tag = |tag: &str| item(&|item| item.tags = vec![tag.to_string()]);
        let opened = |day: i64| item(&|item| item.opened = Some(day * DAY));
        let changed = |time: i64| item(&|item| item.changed = Some(time));
        let tier = |tier| item(&|item| item.tier = tier);
        let mut all = [
            tag("most"),
            tag("more"),
            opened(90),
            opened(89),
            changed(i64::MAX),
            changed(90 * DAY),
            opened(84),
            changed(62 * DAY),
            item(&|_| {}),
            changed(i64::MIN),
            tier(Tier::Mine),
            tier(Tier::Ours),
            tier(Tier::Others),
            tag("hide"),
            tag("less"),
            tag("least"),
        ];
        for (at, item) in all.iter_mut().enumerate() {
            item.id = ItemId::new(at.to_string());
            item.name = format!("{}", char::from(b'z' - at as u8));
        }
        let boost =
            |tag: &str, boost| Rule { when: tag.into(), boost: Some(boost), ..Rule::default() };
        let rules = [
            boost("#most", i32::MAX),
            boost("#more", 3),
            boost("#less", -9),
            boost("#least", i32::MIN),
            Rule { when: "#hide".into(), hide: Some(true), ..Rule::default() },
        ];
        in_order(&all, &rules, 90 * DAY);
    }

    // spec: docs/specs/search.md#14
    #[test]
    fn a_long_text_takes_no_longer_than_its_length() {
        let start = std::time::Instant::now();
        assert!(find(&"a".repeat(200), &"ab".repeat(20_000), Fit::Loose).is_some());
        // That is less than a second on a busy Mac. With the square of the
        // length it would be minutes.
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }
}
