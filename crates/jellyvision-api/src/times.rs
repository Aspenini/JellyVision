//! The server writes times as text; here they are seconds since 1970.

use jiff::Timestamp;

pub fn moment(text: &str) -> Option<i64> {
    text.parse::<Timestamp>().ok().map(Timestamp::as_second)
}

pub fn stamp(seconds: i64) -> String {
    Timestamp::from_second(seconds).unwrap_or_default().to_string()
}

/// In milliseconds, for what has to happen at the same time in several places.
pub fn moment_ms(text: &str) -> Option<i64> {
    text.parse::<Timestamp>().ok().map(Timestamp::as_millisecond)
}

pub fn stamp_ms(ms: i64) -> String {
    Timestamp::from_millisecond(ms).unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_go_there_and_back() {
        assert_eq!(moment("2026-01-02T03:04:05.0000000Z"), Some(1_767_323_045));
        assert_eq!(moment("2026-01-02T04:04:05+01:00"), Some(1_767_323_045));
        assert_eq!(moment(&stamp(1_767_323_045)), Some(1_767_323_045));
        assert_eq!(moment("0001-01-01T00:00:00.0000000Z").map(|t| t < 0), Some(true));
        assert_eq!(moment("soon"), None);
    }
}
