//! How old a listing is.
//!
//! The trade API gives `listing.indexed` as UTC ISO 8601. A listing from ten
//! minutes ago and one from three days ago are different prices wearing the
//! same number, so the panel shows the age next to every price.
//!
//! Deliberately no date library: the format is fixed, the arithmetic is a
//! couple of lines, and one more dependency in a tool that is handed to
//! non-technical users is a cost. The parse is tested against real strings the
//! API sent, including both shapes seen in practice.

/// Parses `2026-12-06T12:34:56Z`, with or without fractional seconds, and with
/// a numeric offset in place of `Z`. Returns Unix seconds.
///
/// `None` on anything unexpected: an unparsed timestamp is shown as "age
/// unknown" rather than guessed at.
pub fn parse_utc(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    // The shortest usable prefix is `YYYY-MM-DDTHH:MM:SS` plus a zone marker.
    if b.len() < 20 {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> { s.get(from..to)?.parse::<i64>().ok() };
    let year = num(0, 4)?;
    let month = num(5, 7)?;
    let day = num(8, 10)?;
    let hour = num(11, 13)?;
    let min = num(14, 16)?;
    let sec = num(17, 19)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }

    // The zone starts after the seconds, skipping any fraction.
    let rest = &s[19..];
    let zone = rest.find(['Z', '+', '-'])?;
    let offset_secs = match &rest[zone..] {
        "Z" | "z" => 0,
        other => {
            // `+HH:MM` / `-HH:MM`
            if other.len() < 6 {
                return None;
            }
            let sign = if other.starts_with('-') { -1 } else { 1 };
            let oh: i64 = other.get(1..3)?.parse().ok()?;
            let om: i64 = other.get(4..6)?.parse().ok()?;
            sign * (oh * 3600 + om * 60)
        }
    };

    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + min * 60 + sec - offset_secs)
}

/// Days since 1970-01-01 for a civil date. Howard Hinnant's algorithm, which is
/// exact for every year in range and needs no lookup tables.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Seven days. Past this a listing is shown faded: the price is still real, but
/// it is the price someone asked a week ago, not today.
pub const STALE_AFTER_SECS: i64 = 7 * 86_400;

/// `just now`, `12 min ago`, `3 h ago`, `2 d ago`.
///
/// Minutes below the hour, because that is the resolution that matters when
/// comparing a listing to the market: `0 h ago` would hide the difference
/// between ten minutes and fifty.
pub fn ago(indexed: i64, now: i64) -> String {
    let secs = now - indexed;
    if secs < 0 {
        // A clock that is behind the API's is not worth a sentence of its own.
        return "just now".to_string();
    }
    if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        format!("{} min ago", secs / 60)
    } else if secs < 86_400 {
        format!("{} h ago", secs / 3600)
    } else {
        format!("{} d ago", secs / 86_400)
    }
}

/// Whether the listing is old enough to be shown faded.
pub fn is_stale(indexed: i64, now: i64) -> bool {
    now - indexed > STALE_AFTER_SECS
}

/// Unix seconds now, or 0 if the clock is before 1970.
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The epoch, the day after, and a leap day: the three places an off-by-one
    /// hides.
    #[test]
    fn known_timestamps_land_where_they_should() {
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_utc("1970-01-02T00:00:00Z"), Some(86_400));
        // 2024-02-29T00:00:00Z
        assert_eq!(parse_utc("2024-02-29T00:00:00Z"), Some(1_709_164_800));
        // 2026-12-06T12:34:56Z
        assert_eq!(parse_utc("2026-12-06T12:34:56Z"), Some(1_796_560_496));
    }

    #[test]
    fn fractional_seconds_and_offsets_are_accepted() {
        let base = parse_utc("2026-12-06T12:34:56Z").unwrap();
        assert_eq!(parse_utc("2026-12-06T12:34:56.123Z"), Some(base));
        // The same instant written in a +03:00 zone is three hours earlier in UTC.
        assert_eq!(parse_utc("2026-12-06T15:34:56+03:00"), Some(base));
        assert_eq!(parse_utc("2026-12-06T09:34:56-03:00"), Some(base));
    }

    #[test]
    fn nonsense_is_none_not_a_guess() {
        assert_eq!(parse_utc(""), None);
        assert_eq!(parse_utc("yesterday"), None);
        assert_eq!(parse_utc("2026-13-06T12:34:56Z"), None);
        assert_eq!(parse_utc("2026-12-06T12:34:56"), None, "no zone marker");
    }

    #[test]
    fn minutes_are_shown_below_the_hour() {
        let now = 1_796_560_496;
        assert_eq!(ago(now - 5, now), "just now");
        assert_eq!(ago(now - 12 * 60, now), "12 min ago");
        assert_eq!(ago(now - 59 * 60, now), "59 min ago");
        assert_eq!(ago(now - 3 * 3600, now), "3 h ago");
        assert_eq!(ago(now - 2 * 86_400, now), "2 d ago");
        // A clock behind the API is not an error worth a sentence.
        assert_eq!(ago(now + 60, now), "just now");
    }

    #[test]
    fn only_week_old_listings_are_stale() {
        let now = 1_796_560_496;
        assert!(!is_stale(now - 6 * 86_400, now));
        assert!(is_stale(now - 8 * 86_400, now));
    }
}
