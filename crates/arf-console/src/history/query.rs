//! Typed history queries with strict session scoping.

use super::store::HistoryStore;
use chrono::{DateTime, NaiveDate, Utc};
use reedline::{
    CommandLineSearch, HistoryItem, HistoryTimestamp, Result, SearchDirection, SearchFilter,
    SearchQuery,
};

/// Error returned when a `since` bound is neither an RFC 3339 datetime nor a
/// `YYYY-MM-DD` date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InvalidSince;

/// Parse a `since` bound given as an RFC 3339 datetime or a `YYYY-MM-DD` date
/// (interpreted as midnight UTC), truncated to millisecond precision.
pub(crate) fn parse_since(since: &str) -> std::result::Result<HistoryTimestamp, InvalidSince> {
    let parsed = DateTime::parse_from_rfc3339(since)
        .map(|dt| dt.with_timezone(&Utc))
        .or_else(|_| {
            NaiveDate::parse_from_str(since, "%Y-%m-%d")
                .map(|d| d.and_hms_opt(0, 0, 0).unwrap().and_utc())
        })
        .map_err(|_| InvalidSince)?;
    Ok(HistoryTimestamp::from_millis(parsed.timestamp_millis()))
}

/// Filters for [`HistoryStore::query`].
pub(crate) struct HistoryQuery {
    /// Maximum number of rows to return.
    pub limit: i64,
    /// Include rows from every session instead of only the store's session.
    pub all_sessions: bool,
    /// Only rows recorded in exactly this working directory.
    pub cwd: Option<String>,
    /// Only rows whose command line contains this substring.
    pub grep: Option<String>,
    /// Only rows started at or after this time.
    pub since: Option<HistoryTimestamp>,
}

impl HistoryStore {
    /// Return the newest rows matching `query`, newest first.
    ///
    /// Session scoping is strict: unless `all_sessions` is set, only rows of
    /// this store's session are returned.
    pub(crate) fn query(&self, query: &HistoryQuery) -> Result<Vec<HistoryItem>> {
        // Do not pass the session to reedline's filter: its persistent semantics
        // intentionally include rows from before the current session. The owned
        // store applies strict session matching over bounded pages and applies the
        // limit only after matching rows are collected.
        self.search_strict_session(
            |start_id| {
                let mut filter = SearchFilter::anything(None);
                filter.cwd_exact = query.cwd.clone();
                filter.command_line = query.grep.clone().map(CommandLineSearch::Substring);
                SearchQuery {
                    direction: SearchDirection::Backward,
                    // reedline 0.50's start_time SQL uses a misspelled column.
                    // The owned store applies this bound after each page.
                    start_time: None,
                    end_time: None,
                    start_id,
                    end_id: None,
                    limit: None,
                    filter,
                }
            },
            self.session(),
            query.all_sessions,
            query.limit,
            query.since,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{InvalidSince, parse_since};

    #[test]
    fn since_accepts_rfc3339_datetimes_and_utc_dates() {
        let cases = [
            ("2026-03-29", 1_774_742_400_000),
            ("2026-03-29T00:00:00Z", 1_774_742_400_000),
            ("2026-03-29T09:00:00+09:00", 1_774_742_400_000),
            ("2026-03-28T19:30:00-04:30", 1_774_742_400_000),
            ("2026-03-29t00:00:00z", 1_774_742_400_000),
            ("2026-03-29 00:00:00Z", 1_774_742_400_000),
            ("2026-03-29T00:00:00.123456789Z", 1_774_742_400_123),
            ("1970-01-01T00:00:00Z", 0),
            ("1969-12-31T23:59:59.9995Z", -1),
            ("1969-12-31", -86_400_000),
            ("2026-3-29", 1_774_742_400_000),
        ];
        for (since, millis) in cases {
            assert_eq!(
                parse_since(since).map(|time| time.to_millis()),
                Ok(millis),
                "{since}"
            );
        }
    }

    #[test]
    fn since_rejects_other_text() {
        for since in [
            "",
            "yesterday",
            "2026-02-30",
            "2026-03-29T00:00:00",
            "2026-03-29 ",
            "2026-03-29T24:00:00Z",
        ] {
            assert_eq!(parse_since(since), Err(InvalidSince), "{since:?}");
        }
    }
}
