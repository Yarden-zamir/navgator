//! What Spotlight remembers about a file, for every plugin that shows some.

use crate::run;
use navgator_core::plugin::Cancel;
use std::path::PathBuf;

/// `2026-12-28 14:51:47 +0000` or `2026-12-28T14:51:47Z` as Unix seconds.
/// Spotlight and GitHub always say it in UTC.
pub(crate) fn time(text: &str) -> Option<i64> {
    let mut parts = text
        .split(|sign: char| !sign.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<i64>().ok());
    let mut next = || parts.next().flatten();
    let (year, month, day) = (next()?, next()?, next()?);
    let (hour, minute, second) = (next()?, next()?, next()?);
    if !(1..=12).contains(&month) {
        return None;
    }
    // Days since 1970, with a year that begins in March.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// When the user last opened each of these, as Spotlight remembers it.
pub(crate) fn last_used(paths: &[PathBuf], cancel: &Cancel) -> Vec<Option<i64>> {
    let mut args = ["-name", "kMDItemLastUsedDate", "-raw"].map(str::to_string).to_vec();
    args.extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
    let said = match paths.is_empty() {
        true => String::new(),
        // Without it, the list only has a worse order.
        false => run::output("/usr/bin/mdls", &args, None, cancel).unwrap_or_default(),
    };
    let mut times = said.split('\0').map(time).collect::<Vec<_>>();
    times.resize(paths.len(), None);
    times
}

#[cfg(test)]
mod tests {
    #[test]
    fn times_of_spotlight() {
        for (text, time) in [
            ("1970-01-01 00:00:00 +0000", Some(0)),
            ("2024-02-29 12:00:01 +0000", Some(1_709_208_001)),
            ("2026-12-28T14:51:47Z", Some(1_798_469_507)),
            ("(null)", None),
        ] {
            assert_eq!(super::time(text), time);
        }
    }
}
