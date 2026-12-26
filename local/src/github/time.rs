//! Times of GitHub, such as `2026-12-20T10:00:00Z`.

/// Unix seconds.
pub fn parse(text: &str) -> Option<i64> {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    // Days since 1970, with years that start in March.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// How long ago, such as `3h` or `2mo`.
pub fn ago(then: i64, now: i64) -> String {
    let age = (now - then).max(0);
    match age {
        0..60 => "now".to_string(),
        60..3_600 => format!("{}m", age / 60),
        3_600..86_400 => format!("{}h", age / 3_600),
        86_400..2_592_000 => format!("{}d", age / 86_400),
        2_592_000..31_536_000 => format!("{}mo", age / 2_592_000),
        _ => format!("{}y", age / 31_536_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_and_show() {
        assert_eq!(parse("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse("2024-02-29T12:30:05Z"), Some(1_709_209_805));
        assert_eq!(parse("2026-12-26T15:46:40Z"), Some(1_798_300_000));
        assert_eq!(parse("soon"), None);
        let ages = [5, 120, 7_200, 200_000, 9_000_000, 70_000_000];
        let shown = ages.map(|age| ago(100_000_000 - age, 100_000_000));
        assert_eq!(shown, ["now", "2m", "2h", "2d", "3mo", "2y"]);
    }
}
