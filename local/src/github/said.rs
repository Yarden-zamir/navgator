//! Reads the parts of an answer. What is not there is empty.

use serde_json::Value;

pub trait Said {
    /// Without the spaces around it. An empty text says nothing.
    fn text(&self) -> Option<&str>;
    fn count(&self) -> u64;
    fn list(&self) -> &[Value];
    /// Unix seconds, from `2026-12-20T10:00:00Z`.
    fn time(&self) -> Option<i64>;
}

impl Said for Value {
    fn text(&self) -> Option<&str> {
        self.as_str().map(str::trim).filter(|text| !text.is_empty())
    }

    fn count(&self) -> u64 {
        self.as_u64().unwrap_or_default()
    }

    fn list(&self) -> &[Value] {
        self.as_array().map_or(&[], Vec::as_slice)
    }

    fn time(&self) -> Option<i64> {
        let time = self.as_str()?.parse::<jiff::Timestamp>().ok()?;
        Some(time.as_second())
    }
}

/// How long ago, such as `3h` or `2mo`.
pub fn ago(then: i64, now: i64) -> String {
    let age = (now - then).max(0);
    let (unit, name) = match age {
        0..60 => return "now".to_string(),
        60..3_600 => (60, "m"),
        3_600..86_400 => (3_600, "h"),
        86_400..2_592_000 => (86_400, "d"),
        2_592_000..31_536_000 => (2_592_000, "mo"),
        _ => (31_536_000, "y"),
    };
    format!("{}{name}", age / unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_and_show() {
        let parse = |text: &str| Value::from(text).time();
        assert_eq!(parse("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse("2024-02-29T12:30:05Z"), Some(1_709_209_805));
        assert_eq!(parse("2026-12-26T15:46:40Z"), Some(1_798_300_000));
        assert_eq!(parse("soon"), None);
        let ages = [5, 120, 7_200, 200_000, 9_000_000, 70_000_000];
        let shown = ages.map(|age| ago(100_000_000 - age, 100_000_000));
        assert_eq!(shown, ["now", "2m", "2h", "2d", "3mo", "2y"]);
    }
}
