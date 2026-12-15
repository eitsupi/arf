//! Conversions between history times and the text arf reads and writes.

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};
use reedline::HistoryTimestamp;

/// Parse an RFC 3339 datetime, or a `YYYY-MM-DD` date taken as midnight UTC.
pub(crate) fn parse_datetime_or_utc_date(text: &str) -> Option<HistoryTimestamp> {
    let timestamp = text.parse::<Timestamp>().ok().or_else(|| {
        Date::strptime("%Y-%m-%d", text)
            .ok()?
            .to_zoned_datetime(TimeZone::UTC)
            .ok()
            .map(|zoned| zoned.timestamp())
    })?;
    Some(from_timestamp(timestamp))
}

/// Parse a `YYYY-MM-DD HH:MM:SS` UTC time, as radian writes it.
pub(crate) fn parse_utc_datetime(text: &str) -> Option<HistoryTimestamp> {
    let zoned = DateTime::strptime("%Y-%m-%d %H:%M:%S", text)
        .ok()?
        .to_zoned_datetime(TimeZone::UTC)
        .ok()?;
    Some(from_timestamp(zoned.timestamp()))
}

/// Format a history time as an RFC 3339 UTC datetime with a `+00:00` offset.
///
/// A time outside the supported range is reported as missing.
pub(crate) fn utc_rfc3339(time: HistoryTimestamp) -> Option<String> {
    to_zoned(time, TimeZone::UTC).map(|zoned| rfc3339(&zoned))
}

/// The current local time as an RFC 3339 datetime with a numeric offset.
pub(crate) fn local_rfc3339_now() -> String {
    rfc3339(&ZonedDateTime::now())
}

/// Format a history time in the local time zone with a `strftime` format.
///
/// A time outside the supported range is reported as missing.
pub(crate) fn format_local(time: HistoryTimestamp, format: &str) -> Option<String> {
    to_zoned(time, TimeZone::system()).map(|zoned| zoned.strftime(format).to_string())
}

/// Format the current local time with a `strftime` format.
pub(crate) fn format_local_now(format: &str) -> String {
    ZonedDateTime::now().strftime(format).to_string()
}

fn to_zoned(time: HistoryTimestamp, time_zone: TimeZone) -> Option<ZonedDateTime> {
    Timestamp::from_millisecond(time.to_millis())
        .ok()
        .map(|timestamp| timestamp.to_zoned_datetime(time_zone))
}

/// Truncate to whole milliseconds, rounding times before the epoch down.
fn from_timestamp(timestamp: Timestamp) -> HistoryTimestamp {
    let millis = timestamp.as_nanosecond().div_euclid(1_000_000);
    HistoryTimestamp::from_millis(millis as i64)
}

/// RFC 3339 with a numeric offset and 0, 3, 6 or 9 fractional digits,
/// whichever is the shortest exact one.
fn rfc3339(zoned: &ZonedDateTime) -> String {
    let nanos = zoned.subsec_nanosecond();
    let fraction = if nanos == 0 {
        String::new()
    } else if nanos % 1_000_000 == 0 {
        format!(".{:03}", nanos / 1_000_000)
    } else if nanos % 1_000 == 0 {
        format!(".{:06}", nanos / 1_000)
    } else {
        format!(".{nanos:09}")
    };
    format!(
        "{}{fraction}{}",
        zoned.strftime("%Y-%m-%dT%H:%M:%S"),
        zoned.strftime("%:z")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_uses_the_shortest_exact_fraction_group() {
        let base = 1_718_461_845;
        let cases = [
            (0, "2024-06-15T14:30:45+00:00"),
            (120_000_000, "2024-06-15T14:30:45.120+00:00"),
            (120_500_000, "2024-06-15T14:30:45.120500+00:00"),
            (120_500_001, "2024-06-15T14:30:45.120500001+00:00"),
        ];
        for (nanos, expected) in cases {
            let zoned = Timestamp::new(base, nanos)
                .unwrap()
                .to_zoned_datetime(TimeZone::UTC);
            assert_eq!(rfc3339(&zoned), expected);
        }
    }

    #[test]
    fn rfc3339_keeps_numeric_offsets() {
        let zoned = Timestamp::from_second(1_718_461_845)
            .unwrap()
            .to_zoned_datetime(TimeZone::fixed(jiff::tz::offset(-4)));
        assert_eq!(rfc3339(&zoned), "2024-06-15T10:30:45-04:00");
    }

    #[test]
    fn local_clock_format_has_milliseconds() {
        let text = format_local_now("%H:%M:%S%.3f");
        assert_eq!(text.len(), 12, "{text}");
        assert_eq!(&text[8..9], ".", "{text}");
    }
}
