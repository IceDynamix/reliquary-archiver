//! Formats times and probabilities. For plain numbers, see [`crate::i18n::number`]

use crate::i18n::{Intl, format_message};

/// A chance as a whole percent, never rounded to a certainty it isn't
pub fn percent(intl: &Intl, p: f64) -> String {
    match p {
        p if p > 0.995 && p < 0.9995 => format_message!(
            intl,
            id: "percent.almost-all",
            default_message: ">99%",
            description: "A chance that's nearly certain, but would be rounded to 100%",
        ),
        p if p > 0.0 && p < 0.005 => format_message!(
            intl,
            id: "percent.almost-none",
            default_message: "<1%",
            description: "A chance that's nearly zero, but would be rounded to 0%",
        ),
        p => format_message!(
            intl,
            id: "percent",
            default_message: "{percent, number}%",
            description: "A chance, such as 44%",
            values: { percent: (p * 100.0).round_ties_even() as u64 },
        ),
    }
}

/// A time as the local time of day
pub fn clock(at: jiff::Timestamp) -> String {
    local(at, "%H:%M")
}

/// A Unix time in the system's time zone, as `format` (strftime) writes it; empty when it's out of
/// range
pub fn local(at: jiff::Timestamp, format: &str) -> String {
    at.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime(format).to_string()
}

/// A Unix time in UTC, as `format` (strftime) writes it; empty when it's out of range
pub fn utc(at: jiff::Timestamp, format: &str) -> String {
    at.strftime(format).to_string()
}

/// When something was. The two are different messages in a sentence, because many languages need
/// another word before a date
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum When {
    /// `5 min ago`
    Ago(String),
    /// `2026-03-05`
    On(String),
}

/// When a Unix time was: roughly how long ago, or its date if that's over a week
pub fn when(intl: &Intl, now: jiff::Timestamp, then: jiff::Timestamp) -> When {
    let seconds = (now.as_second() - then.as_second()).max(0);
    When::Ago(match seconds {
        0..60 => format_message!(intl, id: "ago.now", default_message: "just now", description: "On its own, or in \"Synced just now\""),
        60..3600 => format_message!(
            intl,
            id: "ago.minutes",
            default_message: "{minutes, number} min ago",
            description: "On its own, or in \"Synced 5 min ago\". Keep it short, about 12 letters",
            values: { minutes: seconds / 60 },
        ),
        3600..86400 => format_message!(
            intl,
            id: "ago.hours",
            default_message: "{hours, number} h ago",
            description: "On its own, or in \"Synced 2 h ago\". Keep it short, about 12 letters",
            values: { hours: seconds / 3600 },
        ),
        86400..604800 => format_message!(
            intl,
            id: "ago.days",
            default_message: "{days, plural, one {# day ago} other {# days ago}}",
            description: "On its own, or in \"Synced 3 days ago\". Keep it short, about 12 letters",
            values: { days: seconds / 86400 },
        ),
        _ => return When::On(utc(then, "%Y-%m-%d")),
    })
}

/// [`when`] for showing on its own
pub fn ago(intl: &Intl, now: jiff::Timestamp, then: jiff::Timestamp) -> String {
    match when(intl, now, then) {
        When::Ago(ago) => ago,
        When::On(date) => date,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_round_honestly() {
        let percent = |p| percent(crate::i18n::english(), p);
        assert_eq!(percent(1.0), "100%");
        assert_eq!(percent(0.9991), ">99%");
        assert_eq!(percent(0.4449), "44%");
        assert_eq!(percent(1.0 / 8.0), "12%");
        assert_eq!(percent(0.001), "<1%");
        assert_eq!(percent(0.0), "0%");
    }

    #[test]
    fn times_read_as_how_long_ago() {
        let ago = |now, then| {
            ago(
                crate::i18n::english(),
                crate::warps::from_second(now),
                crate::warps::from_second(then),
            )
        };
        assert_eq!(ago(1000, 990), "just now");
        assert_eq!(ago(10_000, 10_000 - 300), "5 min ago");
        assert_eq!(ago(100_000, 100_000 - 7200), "2 h ago");
        assert_eq!(ago(100_000, 100_000 - 90_000), "1 day ago");
        assert_eq!(ago(1_000_000, 0), "1970-01-01");
    }
}
