//! Ages in the least text that still says when.

/// `now`, `12m`, `3h`, `2d`, `5w`, `8mo` or `2y`.
pub fn age(now: i64, then: i64) -> String {
    const MINUTE: i64 = 60;
    const HOUR: i64 = 60 * MINUTE;
    const DAY: i64 = 24 * HOUR;
    let seconds = now.saturating_sub(then).max(0);
    let (unit, name) = match seconds {
        _ if seconds < MINUTE => return "now".to_string(),
        _ if seconds < HOUR => (MINUTE, "m"),
        _ if seconds < DAY => (HOUR, "h"),
        _ if seconds < 14 * DAY => (DAY, "d"),
        _ if seconds < 60 * DAY => (7 * DAY, "w"),
        _ if seconds < 365 * DAY => (30 * DAY, "mo"),
        _ => (365 * DAY, "y"),
    };
    format!("{}{name}", seconds / unit)
}

#[cfg(test)]
mod tests {
    use super::age;

    #[test]
    fn ages_are_short() {
        let day = 86_400;
        for (seconds, text) in [
            (-5, "now"),
            (59, "now"),
            (61, "1m"),
            (3 * 3_600, "3h"),
            (day, "1d"),
            (13 * day, "13d"),
            (20 * day, "2w"),
            (90 * day, "3mo"),
            (800 * day, "2y"),
        ] {
            assert_eq!(age(1_000_000_000, 1_000_000_000 - seconds), text);
        }
        assert!(age(100 * day, i64::MIN).ends_with('y'), "a plugin can send any number");
    }
}
