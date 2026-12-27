//! Fuzzy matching, multi-word scoring, time decay and typo tolerance.
//!
//! Kept pure (no clocks, threads or I/O) so it runs identically on native and
//! wasm32. ASCII inputs take a zero-allocation byte fast path.

use crate::{catalog::Entry, item::Tier};
use std::ops::Range;

/// One positive text term from a query.
#[derive(Clone, Copy, Debug)]
pub struct Word<'a> {
    pub text: &'a str,
    pub exact: bool,
}

/// The result of matching one word against one field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub score: i32,
    pub hits: Vec<Range<usize>>,
}

/// The combined score of an entry against all query words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryScore {
    pub score: i32,
    /// Matched byte ranges in `entry.item.name`, sorted and merged.
    pub hits: Vec<Range<usize>>,
    /// A word is in the item itself, not only in what is above it.
    pub own: bool,
}

/// Case-insensitive fuzzy match with byte positions in `haystack`.
pub fn fuzzy(needle: &str, haystack: &str) -> Option<Match> {
    if needle.is_empty() {
        return Some(Match {
            score: 0,
            hits: Vec::new(),
        });
    }
    if haystack.is_empty() {
        return None;
    }
    if needle.is_ascii() && haystack.is_ascii() {
        fuzzy_ascii(needle.as_bytes(), haystack.as_bytes())
    } else {
        fuzzy_unicode(needle, haystack)
    }
}

/// Case-insensitive contiguous substring match (for `"quoted"` terms).
pub fn exact(needle: &str, haystack: &str) -> Option<Match> {
    if needle.is_empty() {
        return Some(Match {
            score: 0,
            hits: Vec::new(),
        });
    }
    if haystack.is_empty() {
        return None;
    }
    if needle.is_ascii() && haystack.is_ascii() {
        exact_ascii(needle.as_bytes(), haystack.as_bytes())
    } else {
        exact_unicode(needle, haystack)
    }
}

/// Score a single entry against all positive text words in a query.
/// Returns `None` if any word fails to match all searchable fields.
pub fn score_entry(entry: &Entry, words: &[Word<'_>], now: i64) -> Option<EntryScore> {
    let mut total = 0_i32;
    let mut hits = Vec::new();
    let item = &entry.item;
    let mut own = false;
    let owner = item.prefix.as_deref().unwrap_or_default();
    let owner = owner.trim_end_matches('/');
    let branch = item.facts.get("branch").map(String::as_str);

    for &word in words {
        let mut best: Option<i32> = None;

        // 1. Name (highest priority, contributes highlight ranges).
        let name_hit = if word.exact {
            exact(word.text, &item.name)
        } else {
            close(word.text, &item.name)
        };
        if let Some(found) = name_hit {
            best = Some(found.score + 100);
            hits.extend(found.hits);
            own = true;
        }

        let mut better = |score: Option<i32>, bonus: i32| {
            best = best.max(score.map(|score| score + bonus));
            score.is_some()
        };

        // 2. What the item says about itself, the nearest to a name first.
        own |= better(match_score(word, owner), 45);
        for tag in &item.tags {
            own |= better(match_score(word, tag), 35);
        }
        own |= better(branch.and_then(|branch| match_score(word, branch)), 30);
        for text in [item.about.as_deref(), entry.note.as_deref()] {
            own |= better(text.and_then(|text| contains(word, text)), 0);
        }

        // 3. Where it is.
        for above in &entry.above {
            better(contains(word, above), 25);
        }
        better(
            item.path.as_deref().and_then(|path| contains(word, path)),
            15,
        );

        total += best?;
    }

    merge_hits(&mut hits);
    total += base_signals(entry, now);
    Some(EntryScore {
        score: total,
        hits,
        own,
    })
}

/// Typo-tolerant fallback score when the primary fuzzy pass finds zero items.
/// Requires every word to match either normally or within Damerau-Levenshtein
/// distance <= 1 (length 3..=6) or <= 2 (length >= 7) on name, prefix, tags or
/// ancestors.
pub fn score_entry_typo(entry: &Entry, words: &[Word<'_>], now: i64) -> Option<i32> {
    if words.is_empty() {
        return None;
    }
    let has_typo_candidate = words.iter().any(|word| !word.exact && word.text.len() >= 3);
    if !has_typo_candidate {
        return None;
    }

    let item = &entry.item;
    let mut total = 0_i32;

    for &word in words {
        let mut best = None;

        // First try normal match on high-signal fields.
        if let Some(score) = match_score(word, &item.name) {
            best = Some(score + 100);
        }
        if !word.exact {
            if let Some(score) = typo(word.text, &item.name) {
                best = Some(best.map_or(score + 60, |prev| prev.max(score + 60)));
            }
            if let Some(prefix) = item.prefix.as_deref() {
                if let Some(score) = typo(word.text, prefix.trim_end_matches('/')) {
                    best = Some(best.map_or(score + 25, |prev| prev.max(score + 25)));
                }
            }
            for tag in &item.tags {
                if let Some(score) = typo(word.text, tag) {
                    best = Some(best.map_or(score + 20, |prev| prev.max(score + 20)));
                }
            }
            for above in &entry.above {
                if let Some(score) = typo(word.text, above) {
                    best = Some(best.map_or(score + 15, |prev| prev.max(score + 15)));
                }
            }
        }

        total += best?;
    }

    total += base_signals(entry, now);
    Some(total)
}

/// Secondary ranking signals shared by primary and typo passes: frecency,
/// configured boost, locality tier and hidden penalty.
pub fn base_signals(entry: &Entry, now: i64) -> i32 {
    let item = &entry.item;
    let recency = frecency(item.opened, item.changed, now);
    // Far above and below everything else, with room for the rest of the sum.
    const FAR: i32 = i32::MAX / 8;
    let boost = entry.boost.saturating_mul(40).clamp(-FAR, FAR);
    let tier = match item.tier {
        Tier::Here => 60,
        Tier::Mine => 30,
        Tier::Ours => 10,
        Tier::Others => 0,
    };
    let hidden = if entry.hidden { -120 } else { 0 };
    recency + boost + tier + hidden
}

/// Exponentially decayed recency score from `opened` and `changed` timestamps.
pub fn frecency(opened: Option<i64>, changed: Option<i64>, now: i64) -> i32 {
    let decay = |time: Option<i64>, max_score: f32, half_life_days: f32| -> i32 {
        let Some(time) = time else { return 0 };
        let age_days = ((now - time).max(0) as f32) / 86_400.0;
        let factor = 0.5_f32.powf(age_days / half_life_days);
        (max_score * factor).round() as i32
    };
    // Opening an item here carries a stronger short-term boost than git mtime.
    decay(opened, 80.0, 3.0) + decay(changed, 40.0, 14.0)
}

/// Typo-tolerant match using Damerau-Levenshtein distance against the whole
/// haystack, its prefix of matching length, and its word segments.
pub fn typo(needle: &str, haystack: &str) -> Option<i32> {
    if needle.is_ascii() && haystack.is_ascii() {
        return typo_ascii(needle.as_bytes(), haystack.as_bytes());
    }
    let needle_chars: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    let nlen = needle_chars.len();
    if nlen < 3 {
        return None;
    }
    let max_dist = if nlen >= 7 { 2 } else { 1 };
    let hay_chars: Vec<char> = haystack.chars().flat_map(char::to_lowercase).collect();
    if hay_chars.is_empty() {
        return None;
    }

    let mut best_score: Option<i32> = None;
    let mut consider = |candidate: &[char], bonus: i32| {
        if candidate.is_empty() {
            return;
        }
        let len_diff = candidate.len().abs_diff(nlen);
        if len_diff > max_dist {
            return;
        }
        if let Some(dist) = damerau_levenshtein(&needle_chars, candidate, max_dist) {
            if dist > 0 {
                let score = bonus - (dist as i32) * 30 - (len_diff as i32) * 4;
                best_score = Some(best_score.map_or(score, |prev| prev.max(score)));
            }
        }
    };

    // 1. Whole haystack.
    consider(&hay_chars, 90);

    // 2. Prefix of haystack (so `tdie` matches `tidepool`).
    for delta in [0_isize, -1, 1] {
        let plen = (nlen as isize + delta).max(1) as usize;
        if plen < hay_chars.len() {
            consider(&hay_chars[..plen], 75);
        }
    }

    // 3. Individual word segments separated by delimiters.
    let mut start = 0;
    for (idx, &ch) in hay_chars.iter().enumerate() {
        if is_sep_char(ch) {
            if idx > start {
                consider(&hay_chars[start..idx], 65);
            }
            start = idx + 1;
        }
    }
    if start > 0 && start < hay_chars.len() {
        consider(&hay_chars[start..], 65);
    }

    best_score
}

/// Zero-allocation ASCII fast path for [`typo`].
fn typo_ascii(needle: &[u8], haystack: &[u8]) -> Option<i32> {
    let nlen = needle.len();
    if !(3..=64).contains(&nlen) || haystack.is_empty() {
        return None;
    }
    let max_dist = if nlen >= 7 { 2 } else { 1 };
    let mut nbuf = [0u8; 64];
    for (dst, &src) in nbuf.iter_mut().zip(needle) {
        *dst = src.to_ascii_lowercase();
    }
    let nslice = &nbuf[..nlen];

    let mut best_score: Option<i32> = None;
    let mut consider = |candidate: &[u8], bonus: i32| {
        if candidate.is_empty() || candidate.len() > 68 {
            return;
        }
        let len_diff = candidate.len().abs_diff(nlen);
        if len_diff > max_dist {
            return;
        }
        if let Some(dist) = damerau_levenshtein_ascii(nslice, candidate, max_dist) {
            if dist > 0 {
                let score = bonus - (dist as i32) * 30 - (len_diff as i32) * 4;
                best_score = Some(best_score.map_or(score, |prev| prev.max(score)));
            }
        }
    };

    consider(haystack, 90);
    for delta in [0_isize, -1, 1] {
        let plen = (nlen as isize + delta).max(1) as usize;
        if plen < haystack.len() {
            consider(&haystack[..plen], 75);
        }
    }

    let mut start = 0;
    for (idx, &byte) in haystack.iter().enumerate() {
        if is_sep_byte(byte) {
            if idx > start {
                consider(&haystack[start..idx], 65);
            }
            start = idx + 1;
        }
    }
    if start > 0 && start < haystack.len() {
        consider(&haystack[start..], 65);
    }

    best_score
}

/// Stack-allocated Damerau-Levenshtein on ASCII bytes (`a` is already lowercase).
fn damerau_levenshtein_ascii(a: &[u8], b: &[u8], max_dist: usize) -> Option<usize> {
    let m = a.len();
    let n = b.len();
    if m.abs_diff(n) > max_dist || n > 68 {
        return None;
    }
    let mut b_low = [0u8; 68];
    for (dst, &src) in b_low.iter_mut().zip(b) {
        *dst = src.to_ascii_lowercase();
    }
    let mut prev2 = [0u8; 69];
    let mut prev1 = [0u8; 69];
    let mut curr = [0u8; 69];
    for (j, slot) in prev1.iter_mut().enumerate().take(n + 1) {
        *slot = j as u8;
    }
    let max_u8 = max_dist as u8;

    for i in 1..=m {
        curr[0] = i as u8;
        let mut row_min = curr[0];
        let ai = a[i - 1];
        for j in 1..=n {
            let bj = b_low[j - 1];
            let cost = u8::from(ai != bj);
            let mut val = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && ai == b_low[j - 2] && a[i - 2] == bj {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
            if val < row_min {
                row_min = val;
            }
        }
        if row_min > max_u8 {
            return None;
        }
        prev2[..=n].copy_from_slice(&prev1[..=n]);
        prev1[..=n].copy_from_slice(&curr[..=n]);
    }

    let dist = prev1[n] as usize;
    (dist <= max_dist).then_some(dist)
}

/// Optimal string alignment (Damerau-Levenshtein) distance, returning `None`
/// early when the distance exceeds `max_dist`.
fn damerau_levenshtein(a: &[char], b: &[char], max_dist: usize) -> Option<usize> {
    let m = a.len();
    let n = b.len();
    if m.abs_diff(n) > max_dist {
        return None;
    }
    let mut prev2 = vec![0usize; n + 1];
    let mut prev1: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];

    for i in 1..=m {
        curr[0] = i;
        let mut row_min = curr[0];
        for j in 1..=n {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut val = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
            if val < row_min {
                row_min = val;
            }
        }
        if row_min > max_dist {
            return None;
        }
        std::mem::swap(&mut prev2, &mut prev1);
        std::mem::swap(&mut prev1, &mut curr);
    }

    let dist = prev1[n];
    (dist <= max_dist).then_some(dist)
}

/// Sort and coalesce overlapping or adjacent byte ranges.
pub fn merge_hits(hits: &mut Vec<Range<usize>>) {
    if hits.len() <= 1 {
        return;
    }
    hits.sort_unstable_by_key(|range| (range.start, range.end));
    let mut write = 0;
    for read in 1..hits.len() {
        if hits[read].start <= hits[write].end {
            hits[write].end = hits[write].end.max(hits[read].end);
        } else {
            write += 1;
            hits[write] = hits[read].clone();
        }
    }
    hits.truncate(write + 1);
}

/// A name, tag or branch: the letters in order are enough when they are close.
fn match_score(word: Word<'_>, field: &str) -> Option<i32> {
    if word.exact {
        contains(word, field)
    } else {
        close(word.text, field).map(|found| found.score)
    }
}

/// Prose and paths hold every letter in any order, so they must have the word.
fn contains(word: Word<'_>, field: &str) -> Option<i32> {
    // Without the positions, which only a name shows.
    if word.text.is_ascii() && field.is_ascii() {
        return best_exact_ascii_pos(word.text.as_bytes(), field.as_bytes())
            .map(|(_, score)| score);
    }
    exact(word.text, field).map(|found| found.score)
}

/// Like [`fuzzy`], but `navg` must not find `nightly-average-log`: the letters
/// stand close together, or each group of them starts a word.
fn close(needle: &str, haystack: &str) -> Option<Match> {
    let found = fuzzy(needle, haystack)?;
    let (first, last) = (found.hits.first()?, found.hits.last()?);
    let starts = |hit: &Range<usize>| {
        let before = haystack[..hit.start].chars().next_back();
        let here = haystack[hit.start..].chars().next();
        before.is_none_or(is_sep_char)
            || before.is_some_and(char::is_lowercase) && here.is_some_and(char::is_uppercase)
    };
    let long = last.end - first.start;
    let near = long <= needle.len()
        || long <= needle.len() + needle.len() / 2 && found.hits.first().is_some_and(starts);
    (near || found.hits.iter().all(starts)).then_some(found)
}

fn is_subseq_ascii(needle: &[u8], haystack: &[u8]) -> bool {
    if needle.len() > haystack.len() {
        return false;
    }
    let mut ni = 0;
    let mut target = needle[0].to_ascii_lowercase();
    for &byte in haystack {
        if byte.to_ascii_lowercase() == target {
            ni += 1;
            if ni == needle.len() {
                return true;
            }
            target = needle[ni].to_ascii_lowercase();
        }
    }
    false
}

fn is_sep_byte(byte: u8) -> bool {
    matches!(byte, b'/' | b'-' | b'_' | b'.' | b' ' | b':')
}

fn is_sep_char(ch: char) -> bool {
    matches!(ch, '/' | '-' | '_' | '.' | ' ' | ':')
}

fn is_boundary_ascii(haystack: &[u8], index: usize) -> bool {
    if index == 0 {
        return true;
    }
    let prev = haystack[index - 1];
    let curr = haystack[index];
    is_sep_byte(prev) || (prev.is_ascii_lowercase() && curr.is_ascii_uppercase())
}

fn best_exact_ascii_pos(needle: &[u8], haystack: &[u8]) -> Option<(usize, i32)> {
    let nlen = needle.len();
    let hlen = haystack.len();
    if nlen > hlen {
        return None;
    }
    let first = needle[0].to_ascii_lowercase();
    let mut best: Option<(usize, i32)> = None;

    for start in 0..=(hlen - nlen) {
        if haystack[start].to_ascii_lowercase() != first {
            continue;
        }
        let mut exact_case = 0_i32;
        let mut all_match = true;
        for offset in 0..nlen {
            let hb = haystack[start + offset];
            let nb = needle[offset];
            if hb == nb {
                exact_case += 2;
            } else if !hb.eq_ignore_ascii_case(&nb) {
                all_match = false;
                break;
            }
        }
        if !all_match {
            continue;
        }
        let mut score = (nlen as i32) * 16 + ((nlen.saturating_sub(1)) as i32) * 20 + exact_case;
        if start == 0 {
            score += 48 + 24 + 12;
            if nlen == hlen {
                score += 120;
            }
        } else if is_boundary_ascii(haystack, start) {
            score += 24 + 12;
        }
        score -= (start as i32).min(20);
        score -= ((hlen - nlen) as i32).min(40);
        if best.is_none_or(|(_, prev)| score > prev) {
            best = Some((start, score));
            if start == 0 {
                // Start-of-string match cannot be beaten by a later occurrence.
                break;
            }
        }
    }
    best
}

fn one_hit(start: usize, end: usize) -> Vec<Range<usize>> {
    std::iter::once(start..end).collect()
}

fn exact_ascii(needle: &[u8], haystack: &[u8]) -> Option<Match> {
    let (start, score) = best_exact_ascii_pos(needle, haystack)?;
    Some(Match {
        score,
        hits: one_hit(start, start + needle.len()),
    })
}

fn fuzzy_ascii(needle: &[u8], haystack: &[u8]) -> Option<Match> {
    if !is_subseq_ascii(needle, haystack) {
        return None;
    }
    fuzzy_ascii_matched(needle, haystack, true)
}

/// Caller guarantees `is_subseq_ascii(needle, haystack)` is true.
fn fuzzy_ascii_matched(needle: &[u8], haystack: &[u8], want_hits: bool) -> Option<Match> {
    let nlen = needle.len();
    let hlen = haystack.len();

    // Fast path: exact full match or prefix match is always optimal.
    if let Some((start, score)) = best_exact_ascii_pos(needle, haystack) {
        if start == 0 || !want_hits {
            return Some(Match {
                score,
                hits: if want_hits {
                    one_hit(start, start + nlen)
                } else {
                    Vec::new()
                },
            });
        }
        // Even if contiguous match exists later in the string, a boundary
        // subsequence (e.g. `mp` in `moon-phase` vs `mp` inside `example`) could
        // beat it if nlen is small; fall through to DP when small.
        if nlen > 64 || hlen > 256 {
            return Some(Match {
                score,
                hits: one_hit(start, start + nlen),
            });
        }
    }

    // For very long strings (e.g. long descriptions), use greedy alignment.
    if nlen > 64 || hlen > 256 {
        return Some(greedy_ascii(needle, haystack, want_hits));
    }

    // Compact DP over (i in 0..nlen, j in 0..hlen).
    // `matched[i][j]` = best score matching needle[0..=i] with needle[i] at haystack[j].
    // `best[i][j]` = max over k <= j of matched[i][k] minus gap penalty to j.
    const NEG_INF: i32 = i32::MIN / 4;
    let stride = hlen;
    let mut matched = vec![NEG_INF; nlen * stride];
    let mut prev_pos = vec![u16::MAX; nlen * stride];

    // Precompute boundary bonuses once.
    let mut boundary = [false; 256];
    for (j, slot) in boundary.iter_mut().enumerate().take(hlen) {
        *slot = is_boundary_ascii(haystack, j);
    }

    // Row 0.
    let n0 = needle[0];
    let n0_low = n0.to_ascii_lowercase();
    for j in 0..hlen {
        if haystack[j].to_ascii_lowercase() == n0_low {
            let mut s = 16;
            if j == 0 {
                // Start-of-string is a strong boundary, without giving a full
                // prefix bonus to scattered matches.
                s += 24 + 12 + 12;
            } else if boundary[j] {
                s += 24 + 12;
            }
            if haystack[j] == n0 {
                s += 2;
            }
            s -= (j as i32).min(20);
            matched[j] = s;
        }
    }

    // Rows 1..nlen.
    for (i, &ni) in needle.iter().enumerate().skip(1) {
        let ni_low = ni.to_ascii_lowercase();
        let prev_row = (i - 1) * stride;
        let curr_row = i * stride;

        // Track best non-adjacent predecessor `(score - gap_open - gap_extend * dist, k)`.
        let mut best_gap = NEG_INF;
        let mut best_gap_k = u16::MAX;

        for j in i..hlen {
            // Update `best_gap` with `k = j - 1` (for use at j + 1 and beyond,
            // wait: if k = j - 1, then at j it is adjacent, not a gap).
            // So first advance existing `best_gap` by 1 gap-extend step, then
            // consider `k = j - 2` entering the gap pool.
            if best_gap > NEG_INF {
                best_gap -= 1;
            }
            if j >= 2 {
                let k = j - 2;
                let prev_score = matched[prev_row + k];
                if prev_score > NEG_INF {
                    let candidate = prev_score - 6; // gap_open (5) + 1 skipped char
                    if candidate > best_gap {
                        best_gap = candidate;
                        best_gap_k = k as u16;
                    }
                }
            }

            if haystack[j].to_ascii_lowercase() != ni_low {
                continue;
            }

            let adj_score = matched[prev_row + j - 1];
            let adj_total = if adj_score > NEG_INF {
                adj_score + 26 // consecutive bonus beats jumping across separators
            } else {
                NEG_INF
            };

            let (mut score, from) = if adj_total >= best_gap {
                (adj_total, (j - 1) as u16)
            } else {
                (best_gap, best_gap_k)
            };
            if score <= NEG_INF {
                continue;
            }

            score += 16;
            if boundary[j] {
                score += 24;
            }
            if haystack[j] == ni {
                score += 2;
            }
            matched[curr_row + j] = score;
            prev_pos[curr_row + j] = from;
        }
    }

    // Find best end position in last row.
    let last_row = (nlen - 1) * stride;
    let mut best_end = None;
    let mut best_score = NEG_INF;
    for j in (nlen - 1)..hlen {
        let s = matched[last_row + j];
        if s > best_score {
            best_score = s;
            best_end = Some(j);
        }
    }
    let end = best_end?;
    let mut final_score = best_score - ((hlen - nlen) as i32).min(40);
    if nlen == hlen {
        final_score += 120;
    }

    if !want_hits {
        return Some(Match {
            score: final_score,
            hits: Vec::new(),
        });
    }

    // Reconstruct matched byte positions and coalesce into contiguous ranges.
    let mut positions = Vec::with_capacity(nlen);
    let mut col = end;
    for i in (0..nlen).rev() {
        positions.push(col);
        if i > 0 {
            col = prev_pos[i * stride + col] as usize;
        }
    }
    positions.reverse();

    let mut hits = Vec::new();
    for pos in positions {
        match hits.last_mut() {
            Some(Range { end, .. }) if *end == pos => *end = pos + 1,
            _ => hits.push(pos..pos + 1),
        }
    }

    Some(Match {
        score: final_score,
        hits,
    })
}

fn greedy_ascii(needle: &[u8], haystack: &[u8], want_hits: bool) -> Match {
    let mut hits = Vec::new();
    let mut ni = 0;
    let mut score = 0_i32;
    let mut prev: Option<usize> = None;

    for (j, &byte) in haystack.iter().enumerate() {
        if byte.eq_ignore_ascii_case(&needle[ni]) {
            score += 16;
            if is_boundary_ascii(haystack, j) {
                score += 24;
            }
            if prev == Some(j.saturating_sub(1)) && j > 0 {
                score += 18;
            } else if let Some(p) = prev {
                score -= 5 + ((j - p - 1) as i32).min(15);
            }
            if want_hits {
                match hits.last_mut() {
                    Some(Range { end, .. }) if *end == j => *end = j + 1,
                    _ => hits.push(j..j + 1),
                }
            }
            prev = Some(j);
            ni += 1;
            if ni == needle.len() {
                break;
            }
        }
    }

    score -= ((haystack.len() - needle.len()) as i32).min(40);
    Match { score, hits }
}

/// One letter for each letter, so that places in the name stay right. Only the
/// dot of `İ` gets lost, and `istanbul` finds it too.
fn low(ch: char) -> char {
    ch.to_lowercase().next().unwrap_or(ch)
}

fn exact_unicode(needle: &str, haystack: &str) -> Option<Match> {
    let needle_low: Vec<char> = needle.chars().map(low).collect();
    let hay_chars: Vec<(usize, usize, char)> = haystack
        .char_indices()
        .map(|(start, ch)| (start, start + ch.len_utf8(), ch))
        .collect();
    let hay_low: Vec<char> = hay_chars.iter().map(|&(_, _, ch)| low(ch)).collect();
    let nlen = needle_low.len();
    let hlen = hay_low.len();
    if nlen > hlen {
        return None;
    }
    for start in 0..=(hlen - nlen) {
        if hay_low[start..start + nlen] == needle_low[..] {
            let byte_start = hay_chars[start].0;
            let byte_end = hay_chars[start + nlen - 1].1;
            let mut score = (nlen as i32) * 32;
            if start == 0 {
                score += 48 + 24;
                if nlen == hlen {
                    score += 120;
                }
            }
            return Some(Match {
                score,
                hits: one_hit(byte_start, byte_end),
            });
        }
    }
    None
}

fn fuzzy_unicode(needle: &str, haystack: &str) -> Option<Match> {
    if let Some(exact_hit) = exact_unicode(needle, haystack) {
        return Some(exact_hit);
    }
    let needle_low: Vec<char> = needle.chars().map(low).collect();
    let mut hits = Vec::new();
    let mut ni = 0;
    let mut score = 0_i32;
    let mut prev_char: Option<char> = None;

    for (byte_idx, ch) in haystack.char_indices() {
        if low(ch) == needle_low[ni] {
            score += 16;
            if prev_char.is_none_or(is_sep_char) {
                score += 24;
            }
            let end = byte_idx + ch.len_utf8();
            match hits.last_mut() {
                Some(Range { end: prev_end, .. }) if *prev_end == byte_idx => *prev_end = end,
                _ => hits.push(byte_idx..end),
            }
            ni += 1;
            if ni == needle_low.len() {
                return Some(Match { score, hits });
            }
        }
        prev_char = Some(ch);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{Item, ItemId};

    #[test]
    fn fuzzy_ranks_exact_over_prefix_over_boundary_over_scattered() {
        let exact_m = fuzzy("tide", "tide").expect("exact");
        let prefix_m = fuzzy("tide", "tidepool").expect("prefix");
        let boundary_m = fuzzy("tide", "my-tide-app").expect("boundary");
        let scattered_m = fuzzy("tide", "t_i_d_e_x").expect("scattered");

        assert!(exact_m.score > prefix_m.score);
        assert!(prefix_m.score > boundary_m.score);
        assert!(boundary_m.score > scattered_m.score);
        assert_eq!(prefix_m.hits, vec![0..4]);
    }

    #[test]
    fn fuzzy_prefers_word_boundaries_and_returns_valid_ranges() {
        let found = fuzzy("mp", "moon-phase").expect("matches");
        assert_eq!(found.hits, vec![0..1, 5..6]);

        let camel = fuzzy("tp", "tidePool").expect("camelCase");
        assert_eq!(camel.hits, vec![0..1, 4..5]);
    }

    #[test]
    fn scattered_letters_are_no_match() {
        for (needle, name) in [
            ("navg", "navgator"),
            ("navgtr", "navigator"),
            ("prj", "my-project"),
            ("fbo", "feat-branch-one"),
            ("dK", "demoKit"),
        ] {
            assert!(close(needle, name).is_some(), "{needle} in {name}");
        }
        for name in ["nightly-average-log", "engine-daily-average-graph"] {
            assert!(fuzzy("navg", name).is_some());
            assert!(close("navg", name).is_none(), "{name}");
        }
        for name in ["native-app", "openapi-v1", "allow-inactive"] {
            assert!(close("nav", name).is_none(), "{name}");
        }
        let prose = "A new app that serves images";
        let word = |text| Word { text, exact: false };
        assert_eq!(contains(word("navg"), prose), None);
        assert!(contains(word("serves"), prose).is_some());
    }

    #[test]
    fn exact_requires_contiguous_substring() {
        assert!(exact("tide", "tidepool").is_some());
        assert!(exact("tp", "tidepool").is_none());
        let found = exact("pool", "tidepool").expect("substring");
        assert_eq!(found.hits, vec![4..8]);
    }

    #[test]
    fn typo_catches_transpositions_and_single_edits() {
        assert!(typo("tdie", "tidepool").is_some());
        assert!(typo("tidepol", "tidepool").is_some());
        assert!(typo("kithsn", "kitshn").is_some());
        assert!(typo("ab", "abc").is_none(), "too short for typo fallback");
        assert!(typo("zzzzz", "tidepool").is_none());
    }

    #[test]
    fn frecency_decays_smoothly_over_time() {
        let now = 1_800_000_000;
        let just_now = frecency(Some(now), None, now);
        let yesterday = frecency(Some(now - 86_400), None, now);
        let last_month = frecency(Some(now - 30 * 86_400), None, now);
        let never = frecency(None, None, now);

        assert!(just_now > yesterday);
        assert!(yesterday > last_month);
        assert!(last_month >= never);
    }

    #[test]
    fn multi_word_scores_across_fields_and_merges_name_hits() {
        let mut item = Item::new(ItemId::path("/code/acorn/tidepool"), "repo", "tidepool");
        item.prefix = Some("acorn/".to_string());
        item.about = Some("Realtime tide charts".to_string());
        item.tags = vec!["maps".to_string()];
        let entry = Entry {
            item,
            sources: vec!["code".to_string()],
            hidden: false,
            boost: 0,
            note: None,
            above: vec!["acorn".to_string()],
            parent: None,
            children: Vec::new(),
        };

        let found = score_entry(
            &entry,
            &[
                Word {
                    text: "acorn",
                    exact: false,
                },
                Word {
                    text: "tide",
                    exact: false,
                },
                Word {
                    text: "pool",
                    exact: false,
                },
            ],
            1_800_000_000,
        )
        .expect("all words match");
        // "tide" (0..4) and "pool" (4..8) merge into 0..8.
        assert_eq!(found.hits, vec![0..8]);
    }

    #[test]
    fn a_huge_boost_stays_a_boost() {
        let entry = |boost| {
            let item = Item::new(ItemId::new("x:reef"), "repo", "reef");
            let mut catalog = crate::catalog::build([("x", &item)], &Default::default(), &[], 0);
            let mut entry = catalog.entries.remove(0);
            entry.boost = boost;
            entry.item.opened = Some(0);
            entry
        };
        let word = [Word {
            text: "reef",
            exact: false,
        }];
        let score = |boost| score_entry(&entry(boost), &word, 0).expect("it fits").score;
        assert!(score(i32::MAX) > score(9));
        assert!(score(i32::MIN) < score(-9));
    }

    #[test]
    fn a_dotted_capital_i_is_an_i() {
        for needle in ["\u{130}", "\u{130}st", "\u{130}stanbul", "istanbul", "ist"] {
            for find in [fuzzy, exact] {
                let found = find(needle, "\u{130}stanbul").expect(needle);
                assert_eq!(found.hits[0].start, 0, "{needle}");
            }
        }
        assert!(fuzzy("\u{130}bul", "\u{130}stanbul").is_some());
    }
}
