//! Calendar dates with no time and no time zone (docs/design/projects.md,
//! Scheduling): days since 1970-01-01, written `YYYY-MM-DD`. Our own small
//! arithmetic (Howard Hinnant's civil-date algorithms), no library
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(pub i32);

impl Date {
    pub fn from_ymd(y: i32, m: u32, d: u32) -> Option<Date> {
        if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) || !(1..=9999).contains(&y) {
            return None;
        }
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (m as i32 + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d as i32 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        Some(Date(era * 146_097 + doe - 719_468))
    }

    pub fn ymd(self) -> (i32, u32, u32) {
        let z = self.0 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let y = yoe + era * 400 + i32::from(m <= 2);
        (y, m, d)
    }

    /// The day a moment falls on, in UTC (seconds since 1970)
    pub fn from_unix(secs: i64) -> Date {
        Date(secs.div_euclid(86_400) as i32)
    }

    /// Monday 0 .. Sunday 6
    pub fn weekday(self) -> u32 {
        // 1970-01-01 was a Thursday
        (self.0 + 3).rem_euclid(7) as u32
    }

    pub fn add_days(self, n: i32) -> Date {
        Date(self.0 + n)
    }

    /// The same day `n` months on, the last of the month where it is shorter
    pub fn add_months(self, n: i32) -> Date {
        let (y, m, d) = self.ymd();
        let total = y * 12 + (m as i32 - 1) + n;
        let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
        Date::from_ymd(ny, nm, d.min(days_in_month(ny, nm))).unwrap_or(self)
    }

    /// The quarter it is in, `2026Q4`
    pub fn quarter(self) -> String {
        let (y, m, _) = self.ymd();
        format!("{y}Q{}", (m - 1) / 3 + 1)
    }

    pub fn parse(s: &str) -> Option<Date> {
        let b = s.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let num = |r: std::ops::Range<usize>| -> Option<u32> {
            let t = &s[r];
            t.bytes().all(|c| c.is_ascii_digit()).then(|| t.parse().ok()).flatten()
        };
        Date::from_ymd(num(0..4)? as i32, num(5..7)?, num(8..10)?)
    }
}

pub fn leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(y) => 29,
        2 => 28,
        _ => 0,
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (y, m, d) = self.ymd();
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

impl Serialize for Date {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Date, D::Error> {
        let s = String::deserialize(d)?;
        Date::parse(&s).ok_or_else(|| serde::de::Error::custom("not a date"))
    }
}

/// A team's working week and holidays (team settings): which weekdays are
/// worked (bit 0 Monday) and the days off
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    pub week: u8,
    #[serde(default)]
    pub holidays: std::collections::BTreeSet<Date>,
}

impl Default for Calendar {
    fn default() -> Self {
        Calendar { week: 0b0001_1111, holidays: Default::default() }
    }
}

impl Calendar {
    pub fn works(&self, d: Date) -> bool {
        self.week & (1 << d.weekday()) != 0 && !self.holidays.contains(&d)
    }

    /// The day itself if worked, else the next worked day (a calendar with
    /// no working days at all answers the day itself)
    pub fn next_working(&self, d: Date) -> Date {
        if self.week & 0x7f == 0 {
            return d;
        }
        let mut x = d;
        // holidays are finite, so this ends
        while !self.works(x) {
            x = x.add_days(1);
        }
        x
    }

    /// `n` working days after a working day (n = 0 is the day itself)
    pub fn add_working(&self, d: Date, n: i32) -> Date {
        if self.week & 0x7f == 0 {
            return d.add_days(n);
        }
        let step = if n >= 0 { 1 } else { -1 };
        let mut x = d;
        let mut left = n.abs();
        while left > 0 {
            x = x.add_days(step);
            if self.works(x) {
                left -= 1;
            }
        }
        x
    }

    /// Worked days from `a` to `b`, both included (0 when b is before a)
    pub fn working_between(&self, a: Date, b: Date) -> i32 {
        if b < a {
            return 0;
        }
        let days = b.0 - a.0 + 1;
        let per_week = (self.week & 0x7f).count_ones() as i32;
        let mut n = days / 7 * per_week;
        let mut x = a.add_days(days / 7 * 7);
        while x <= b {
            if self.week & (1 << x.weekday()) != 0 {
                n += 1;
            }
            x = x.add_days(1);
        }
        n - self.holidays.range(a..=b).filter(|h| self.week & (1 << h.weekday()) != 0).count() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_knows_weekdays() {
        for n in -800_000..800_000 {
            if n % 997 != 0 {
                continue;
            }
            let d = Date(n);
            let (y, m, dd) = d.ymd();
            if (1..=9999).contains(&y) {
                assert_eq!(Date::from_ymd(y, m, dd), Some(d));
            }
        }
        let d = Date::parse("2026-12-20").unwrap();
        assert_eq!(d.weekday(), 6);
        assert_eq!(d.to_string(), "2026-12-20");
        assert_eq!(Date::parse("2024-02-29").unwrap().add_months(12).to_string(), "2025-02-28");
        assert_eq!(Date::parse("2026-11-30").unwrap().quarter(), "2026Q4");
        assert_eq!(Date::parse("2026-02-30"), None);
        assert_eq!(Date::parse("26-02-01"), None);
    }

    #[test]
    fn working_days() {
        let c = Calendar::default();
        let fri = Date::parse("2026-12-18").unwrap();
        assert_eq!(c.add_working(fri, 1).to_string(), "2026-12-21");
        assert_eq!(c.next_working(Date::parse("2026-12-19").unwrap()).to_string(), "2026-12-21");
        assert_eq!(c.working_between(Date::parse("2026-12-14").unwrap(), fri), 5);
        let mut h = c.clone();
        h.holidays.insert(Date::parse("2026-12-21").unwrap());
        assert_eq!(h.add_working(fri, 1).to_string(), "2026-12-22");
        assert_eq!(h.working_between(Date::parse("2026-12-14").unwrap(), Date::parse("2026-12-25").unwrap()), 9);
    }
}
