//! UTC instants and local calendar dates.
//!
//! Instants are persisted as UTC in a fixed-width RFC 3339 storage form
//! (`YYYY-MM-DDTHH:MM:SS.fffffffffZ`) so text ordering matches instant
//! ordering for four-digit years. Study days are always derived as local
//! calendar dates in an explicit [`TimeZone`], never as UTC dates, so
//! daylight-saving transitions and midnight boundaries cannot shift a
//! session into the wrong day.
//!
//! Time handling uses `jiff` rather than `chrono`: Jiff models ambiguous
//! and nonexistent local datetimes explicitly (compatible/earlier/later
//! disambiguation), which is exactly what start-of-day derivation across
//! DST transitions needs, and its `Timestamp`/`Date` types make invalid
//! values such as `2026-02-30` unrepresentable after parsing.

use std::fmt;
use std::str::FromStr;

use jiff::Span;
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use rusqlite::types::{FromSql, FromSqlError, ToSqlOutput, Value, ValueRef};

/// A UTC instant. The unit is always explicit at API boundaries
/// (`from_epoch_seconds`, `from_epoch_millis`, RFC 3339 text).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InstantUtc(Timestamp);

impl InstantUtc {
    /// Current wall-clock instant. (Running timers must use a monotonic
    /// clock; this is only for persistence timestamps and recovery.)
    #[must_use]
    pub fn now() -> Self {
        Self(Timestamp::now())
    }

    /// Instant from Unix epoch seconds.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::InvalidTimestamp`] if out of representable range.
    pub fn from_epoch_seconds(seconds: i64) -> Result<Self, crate::error::StudyError> {
        Timestamp::from_second(seconds)
            .map(Self)
            .map_err(|e| crate::error::StudyError::InvalidTimestamp(e.to_string()))
    }

    /// Instant from Unix epoch milliseconds.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::InvalidTimestamp`] if out of representable range.
    pub fn from_epoch_millis(millis: i64) -> Result<Self, crate::error::StudyError> {
        Timestamp::from_millisecond(millis)
            .map(Self)
            .map_err(|e| crate::error::StudyError::InvalidTimestamp(e.to_string()))
    }

    /// Instant from Unix epoch nanoseconds.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::InvalidTimestamp`] if out of representable range.
    pub fn from_epoch_nanos(nanos: i128) -> Result<Self, crate::error::StudyError> {
        Timestamp::from_nanosecond(nanos)
            .map(Self)
            .map_err(|e| crate::error::StudyError::InvalidTimestamp(e.to_string()))
    }

    /// Parse an RFC 3339 timestamp (any offset; converted to an instant).
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::InvalidTimestamp`] on malformed input.
    pub fn parse_rfc3339(text: &str) -> Result<Self, crate::error::StudyError> {
        text.parse::<Timestamp>().map(Self).map_err(|_| {
            crate::error::StudyError::InvalidTimestamp(crate::redact::error_preview(text))
        })
    }

    /// Unix epoch seconds.
    #[must_use]
    pub fn to_epoch_seconds(&self) -> i64 {
        self.0.as_second()
    }

    /// Unix epoch milliseconds (sub-millisecond precision truncated).
    #[must_use]
    pub fn to_epoch_millis(&self) -> i64 {
        self.0.as_millisecond()
    }

    /// Unix epoch nanoseconds.
    #[must_use]
    pub fn to_epoch_nanos(&self) -> i128 {
        self.0.as_nanosecond()
    }

    /// Fixed-width UTC storage form: `YYYY-MM-DDTHH:MM:SS.fffffffffZ`.
    /// Lexicographic order of this form matches chronological order.
    #[must_use]
    pub fn to_storage_string(&self) -> String {
        let utc = self.0.to_zoned_datetime(TimeZone::UTC);
        // Euclidean remainder: subsec_nanosecond() is negative for
        // pre-epoch instants with a fractional part, which would corrupt
        // the fixed-width form.
        let fraction = u32::try_from(self.0.as_nanosecond().rem_euclid(1_000_000_000)).unwrap_or(0);
        format!("{}.{:09}Z", utc.strftime("%Y-%m-%dT%H:%M:%S"), fraction)
    }

    /// Local calendar date of this instant in `tz`.
    #[must_use]
    pub fn local_date(&self, tz: &TimeZone) -> LocalDate {
        LocalDate(self.0.to_zoned_datetime(tz.clone()).date())
    }
}

impl fmt::Display for InstantUtc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_storage_string())
    }
}

impl FromStr for InstantUtc {
    type Err = crate::error::StudyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_rfc3339(s)
    }
}

impl rusqlite::types::ToSql for InstantUtc {
    fn to_sql(&self) -> Result<ToSqlOutput<'_>, rusqlite::Error> {
        Ok(ToSqlOutput::Owned(Value::Text(self.to_storage_string())))
    }
}

impl FromSql for InstantUtc {
    fn column_result(value: ValueRef<'_>) -> Result<Self, FromSqlError> {
        let text = value.as_str()?;
        Self::parse_rfc3339(text).map_err(FromSqlError::other)
    }
}

/// A local calendar date (`YYYY-MM-DD`) with no timezone or time of day.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LocalDate(Date);

impl LocalDate {
    /// Build a date from calendar components.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::InvalidDate`] for impossible dates such as
    /// February 30.
    pub fn new(year: i16, month: i8, day: i8) -> Result<Self, crate::error::StudyError> {
        Date::new(year, month, day)
            .map(Self)
            .map_err(|e| crate::error::StudyError::InvalidDate(e.to_string()))
    }

    /// Parse an ISO `YYYY-MM-DD` date.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::InvalidDate`] on malformed or impossible dates.
    pub fn parse(text: &str) -> Result<Self, crate::error::StudyError> {
        text.parse::<Date>()
            .map(Self)
            .map_err(|_| crate::error::StudyError::InvalidDate(crate::redact::error_preview(text)))
    }

    /// Local date containing `instant` in timezone `tz`.
    #[must_use]
    pub fn from_instant(instant: &InstantUtc, tz: &TimeZone) -> Self {
        instant.local_date(tz)
    }

    /// Instant at which this local date starts in `tz`.
    ///
    /// Uses compatible disambiguation: if local midnight is skipped by a
    /// DST transition, the start is the first valid instant of the date;
    /// if midnight is ambiguous, the earlier occurrence is used.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::InvalidDate`] if the conversion is out of range.
    pub fn start_of_day(&self, tz: &TimeZone) -> Result<InstantUtc, crate::error::StudyError> {
        self.0
            .to_zoned_datetime(tz.clone())
            .map(|zdt| InstantUtc(zdt.timestamp()))
            .map_err(|e| crate::error::StudyError::InvalidDate(e.to_string()))
    }

    /// Calendar-day arithmetic (DST-neutral: adding one day to a local
    /// date always yields the next local date, never a 23/25-hour shift).
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::InvalidDate`] on range overflow.
    pub fn add_days(&self, days: i64) -> Result<Self, crate::error::StudyError> {
        self.0
            .checked_add(Span::new().days(days))
            .map(Self)
            .map_err(|e| crate::error::StudyError::InvalidDate(e.to_string()))
    }

    /// Signed number of calendar days from `self` to `other`.
    ///
    /// # Errors
    ///
    /// Returns [`StudyError::InvalidDate`] on conversion overflow.
    pub fn days_between(&self, other: &Self) -> Result<i64, crate::error::StudyError> {
        Ok(epoch_day(*other)? - epoch_day(*self)?)
    }

    /// Four-digit calendar year.
    #[must_use]
    pub fn year(&self) -> i16 {
        self.0.year()
    }

    /// Calendar month (1-12).
    #[must_use]
    pub fn month(&self) -> i8 {
        self.0.month()
    }

    /// Day of month (1-31).
    #[must_use]
    pub fn day(&self) -> i8 {
        self.0.day()
    }
}

fn epoch_day(date: LocalDate) -> Result<i64, crate::error::StudyError> {
    let midnight = date.start_of_day(&TimeZone::UTC)?;
    Ok(midnight.to_epoch_seconds().div_euclid(86_400))
}

impl fmt::Display for LocalDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for LocalDate {
    type Err = crate::error::StudyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl rusqlite::types::ToSql for LocalDate {
    fn to_sql(&self) -> Result<ToSqlOutput<'_>, rusqlite::Error> {
        Ok(ToSqlOutput::Owned(Value::Text(self.to_string())))
    }
}

impl FromSql for LocalDate {
    fn column_result(value: ValueRef<'_>) -> Result<Self, FromSqlError> {
        let text = value.as_str()?;
        Self::parse(text).map_err(FromSqlError::other)
    }
}

/// Resolve an IANA timezone name such as `"America/New_York"`.
///
/// # Errors
///
/// Returns [`StudyError::InvalidInput`] when the name is unknown to the
/// system timezone database.
pub fn time_zone(name: &str) -> Result<TimeZone, crate::error::StudyError> {
    TimeZone::get(name).map_err(|_| {
        crate::error::StudyError::invalid("time_zone", format!("unknown timezone {name:?}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ny() -> TimeZone {
        TimeZone::get("America/New_York").unwrap()
    }

    fn instant(text: &str) -> InstantUtc {
        InstantUtc::parse_rfc3339(text).unwrap()
    }

    fn date(y: i16, m: i8, d: i8) -> LocalDate {
        LocalDate::new(y, m, d).unwrap()
    }

    #[test]
    fn storage_form_is_fixed_width_and_sorts_chronologically() {
        let whole = InstantUtc::from_epoch_seconds(1_767_225_600).unwrap();
        let half = InstantUtc::from_epoch_nanos(1_767_225_600_500_000_000).unwrap();
        assert_eq!(whole.to_storage_string(), "2026-01-01T00:00:00.000000000Z");
        assert_eq!(half.to_storage_string(), "2026-01-01T00:00:00.500000000Z");
        // Variable-width RFC 3339 would sort `.5` before the whole second;
        // the fixed-width storage form must not.
        assert!(whole.to_storage_string() < half.to_storage_string());
        assert_eq!(
            InstantUtc::parse_rfc3339(&half.to_storage_string()).unwrap(),
            half
        );
    }

    #[test]
    fn epoch_units_are_explicit_and_round_trip() {
        let t = InstantUtc::from_epoch_millis(1_500).unwrap();
        assert_eq!(t.to_epoch_seconds(), 1);
        assert_eq!(t.to_epoch_millis(), 1_500);
        assert_eq!(t.to_epoch_nanos(), 1_500_000_000);
        let neg = InstantUtc::from_epoch_millis(-1).unwrap();
        assert_eq!(neg.to_storage_string(), "1969-12-31T23:59:59.999000000Z");
        assert_eq!(
            InstantUtc::from_epoch_seconds(0)
                .unwrap()
                .to_storage_string(),
            "1970-01-01T00:00:00.000000000Z"
        );
    }

    #[test]
    fn malformed_timestamps_and_dates_are_rejected() {
        for bad in [
            "",
            "2026-01-01",
            "2026-13-01T00:00:00Z",
            "now",
            "2026-01-01 00:00:00",
        ] {
            assert!(
                matches!(
                    InstantUtc::parse_rfc3339(bad),
                    Err(crate::error::StudyError::InvalidTimestamp(_))
                ),
                "{bad:?}"
            );
        }
        for bad in [
            "",
            "2026-02-30",
            "2026-13-01",
            "01/01/2026",
            "2026-01-01T00:00:00Z",
        ] {
            assert!(
                matches!(
                    LocalDate::parse(bad),
                    Err(crate::error::StudyError::InvalidDate(_))
                ),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn offset_timestamps_parse_as_the_same_instant() {
        assert_eq!(
            instant("2026-01-01T02:00:00+02:00"),
            instant("2026-01-01T00:00:00Z")
        );
    }

    #[test]
    fn local_date_uses_local_not_utc_day_at_midnight_boundary() {
        let tz = ny();
        // 04:59Z is still Dec 31 in New York (EST, UTC-5); 05:00Z is Jan 1.
        assert_eq!(
            instant("2026-01-01T04:59:00Z").local_date(&tz),
            date(2025, 12, 31)
        );
        assert_eq!(
            instant("2026-01-01T05:00:00Z").local_date(&tz),
            date(2026, 1, 1)
        );
    }

    #[test]
    fn spring_forward_day_is_23_hours_and_dates_do_not_shift() {
        let tz = ny();
        // 2026-03-08: clocks jump 02:00 EST -> 03:00 EDT.
        assert_eq!(
            instant("2026-03-08T06:30:00Z").local_date(&tz),
            date(2026, 3, 8)
        ); // 01:30 EST
        assert_eq!(
            instant("2026-03-08T07:30:00Z").local_date(&tz),
            date(2026, 3, 8)
        ); // 03:30 EDT
        let start8 = date(2026, 3, 8).start_of_day(&tz).unwrap();
        let start9 = date(2026, 3, 9).start_of_day(&tz).unwrap();
        assert_eq!(start8, instant("2026-03-08T05:00:00Z")); // midnight EST
        assert_eq!(start9, instant("2026-03-09T04:00:00Z")); // midnight EDT
        assert_eq!(
            start9.to_epoch_seconds() - start8.to_epoch_seconds(),
            23 * 3600
        );
    }

    #[test]
    fn fall_back_repeated_hour_stays_on_the_same_local_date() {
        let tz = ny();
        // 2026-11-01: 01:30 occurs twice (EDT then EST), one hour apart.
        let first = instant("2026-11-01T05:30:00Z");
        let second = instant("2026-11-01T06:30:00Z");
        assert_eq!(second.to_epoch_seconds() - first.to_epoch_seconds(), 3600);
        assert_eq!(first.local_date(&tz), date(2026, 11, 1));
        assert_eq!(second.local_date(&tz), date(2026, 11, 1));
        let start1 = date(2026, 11, 1).start_of_day(&tz).unwrap();
        let start2 = date(2026, 11, 2).start_of_day(&tz).unwrap();
        assert_eq!(start1, instant("2026-11-01T04:00:00Z")); // midnight EDT
        assert_eq!(
            start2.to_epoch_seconds() - start1.to_epoch_seconds(),
            25 * 3600
        );
    }

    #[test]
    fn skipped_midnight_still_starts_on_the_same_local_date() {
        // America/Santiago springs forward at local midnight: the first
        // hour of the DST-start date does not exist. Start-of-day must
        // land on that same local date (first valid instant), not before.
        let tz = TimeZone::get("America/Santiago").unwrap();
        let day = date(2026, 9, 6);
        let start = day.start_of_day(&tz).unwrap();
        assert_eq!(start.local_date(&tz), day);
    }

    #[test]
    fn calendar_arithmetic_is_dst_neutral() {
        assert_eq!(date(2026, 3, 7).add_days(1).unwrap(), date(2026, 3, 8));
        assert_eq!(date(2026, 3, 8).add_days(1).unwrap(), date(2026, 3, 9));
        assert_eq!(date(2026, 3, 8).add_days(-1).unwrap(), date(2026, 3, 7));
        assert_eq!(date(2025, 12, 31).add_days(1).unwrap(), date(2026, 1, 1));
        assert_eq!(
            date(2026, 3, 8).days_between(&date(2026, 3, 10)).unwrap(),
            2
        );
        assert_eq!(
            date(2026, 3, 10).days_between(&date(2026, 3, 8)).unwrap(),
            -2
        );
        assert_eq!(date(2026, 3, 8).days_between(&date(2026, 3, 8)).unwrap(), 0);
    }
}
