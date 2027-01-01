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
        const DAY: i64 = 86_400;
        for (seconds, text) in [
            (-5, "now"),
            (59, "now"),
            (60, "1m"),
            (3_600, "1h"),
            (DAY, "1d"),
            (14 * DAY, "2w"),
            (60 * DAY, "2mo"),
            (365 * DAY, "1y"),
            (800 * DAY, "2y"),
        ] {
            assert_eq!(age(DAY, DAY - seconds), text);
        }
        assert!(age(DAY, i64::MIN).ends_with('y'), "a plugin can send any number");
    }
}
