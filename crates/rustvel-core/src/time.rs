//! Dates and times in UTC, without a calendar library: what timestamps, the scheduler and the cache need.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// A moment in UTC, to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl DateTime {
    pub fn now() -> Self {
        Self::from_unix(unix())
    }

    /// From seconds since 1970-01-01, using Howard Hinnant's civil-from-days algorithm.
    pub fn from_unix(secs: i64) -> Self {
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Self {
            year,
            month,
            day,
            hour: (rem / 3600) as u32,
            minute: (rem % 3600 / 60) as u32,
            second: (rem % 60) as u32,
        }
    }

    pub fn to_unix(&self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let m = i64::from(self.month);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        days * 86_400 + i64::from(self.hour) * 3600 + i64::from(self.minute) * 60 + i64::from(self.second)
    }

    /// 0 is Sunday, as in cron.
    pub fn weekday(&self) -> u32 {
        (self.to_unix().div_euclid(86_400) + 4).rem_euclid(7) as u32
    }

    pub fn add_seconds(&self, secs: i64) -> Self {
        Self::from_unix(self.to_unix() + secs)
    }

    /// `2026-11-30`.
    pub fn date(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Reads `2026-11-30 18:55:00`, `2026-11-30T18:55:00Z` or `2026-11-30`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().trim_end_matches('Z');
        let (date, time) = text.split_once([' ', 'T']).unwrap_or((text, "00:00:00"));
        let mut d = date.split('-').map(|p| p.parse::<u32>().ok());
        let mut t = time.split(':').map(|p| p.split('.').next().unwrap_or("0").parse::<u32>().ok());
        let dt = Self {
            year: d.next()?? as i32,
            month: d.next()??,
            day: d.next()??,
            hour: t.next()??,
            minute: t.next().flatten().unwrap_or(0),
            second: t.next().flatten().unwrap_or(0),
        };
        (Self::from_unix(dt.to_unix()) == dt).then_some(dt)
    }
}

/// `2026-11-30 18:55:00`, the form timestamps are stored in: it sorts and compares as text.
impl fmt::Display for DateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:02}:{:02}:{:02}", self.date(), self.hour, self.minute, self.second)
    }
}

/// Seconds since 1970-01-01 UTC.
pub fn unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The current time as stored in the database: `2026-11-30 18:55:00`.
pub fn now() -> String {
    DateTime::now().to_string()
}

/// Stored and sent as `2026-11-30 18:55:00`, so a model field can be `DateTime` or `Option<DateTime>`.
impl serde::Serialize for DateTime {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for DateTime {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("`{text}` isn't a date and time")))
    }
}

impl DateTime {
    pub fn add_days(&self, days: i64) -> Self {
        self.add_seconds(days * 86_400)
    }

    pub fn is_past(&self) -> bool {
        self.to_unix() < unix()
    }

    pub fn is_future(&self) -> bool {
        self.to_unix() > unix()
    }

    /// Whole seconds from `self` to `other` (negative if `other` is earlier).
    pub fn seconds_until(&self, other: &Self) -> i64 {
        other.to_unix() - self.to_unix()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for secs in [0, 951_782_400, 1_796_064_352, 4_102_444_799, -86_400] {
            assert_eq!(DateTime::from_unix(secs).to_unix(), secs);
        }
        let dt = DateTime::from_unix(1_796_064_352);
        assert_eq!(dt.to_string(), "2026-11-30 18:45:52");
        assert_eq!(dt.weekday(), 1, "a Monday");
        assert_eq!(DateTime::from_unix(951_782_400).date(), "2000-02-29");
    }

    #[test]
    fn serde_as_text() {
        let dt = DateTime::parse("2026-11-30 18:55:00").unwrap();
        assert_eq!(serde_json::to_string(&dt).unwrap(), "\"2026-11-30 18:55:00\"");
        assert_eq!(serde_json::from_str::<DateTime>("\"2026-11-30 18:55:00\"").unwrap(), dt);
        assert!(dt.add_days(1).to_string().starts_with("2026-12-01"));
    }

    #[test]
    fn parses() {
        assert_eq!(DateTime::parse("2026-11-30 18:55:00").unwrap().to_string(), "2026-11-30 18:55:00");
        assert_eq!(DateTime::parse("2026-11-30T18:55:00.123Z").unwrap().minute, 55);
        assert_eq!(DateTime::parse("2026-11-30").unwrap().hour, 0);
        assert_eq!(DateTime::parse("2026-02-30"), None);
        assert_eq!(DateTime::parse("nope"), None);
    }
}
