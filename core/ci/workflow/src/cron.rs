// `on: schedule` cron lines, as GitHub reads them: five fields (minute,
// hour, day of month, month, day of week), in UTC, with lists, ranges, steps
// and month and day names. When both day fields are restricted a day
// matching either runs (POSIX cron). GitHub's shortest interval is five
// minutes; a line firing more often is refused.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cron {
    minute: u64,
    hour: u32,
    day: u32,
    month: u16,
    weekday: u8,
    day_star: bool,
    weekday_star: bool,
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

fn value(text: &str, names: &[&str], offset: u32) -> Result<u32, String> {
    if let Some(i) = names.iter().position(|n| n.eq_ignore_ascii_case(text)) {
        return Ok(i as u32 + offset);
    }
    text.parse::<u32>().map_err(|_| format!("not a number: {text}"))
}

fn field(text: &str, lo: u32, hi: u32, names: &[&str], offset: u32) -> Result<(u64, bool), String> {
    let mut bits = 0u64;
    let star = text == "*";
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => {
                let s: u32 = s.parse().map_err(|_| format!("bad step: {part}"))?;
                if s == 0 || s > hi {
                    return Err(format!("bad step: {part}"));
                }
                (r, s)
            }
            None => (part, 1),
        };
        let (a, b) = if range == "*" {
            (lo, hi)
        } else if let Some((a, b)) = range.split_once('-') {
            (value(a, names, offset)?, value(b, names, offset)?)
        } else {
            let a = value(range, names, offset)?;
            // `5/15` runs from 5 to the end, as in Vixie cron
            (a, if step > 1 { hi } else { a })
        };
        // 7 is Sunday too
        let top = if hi == 6 { 7 } else { hi };
        if a < lo || b > top || a > b {
            return Err(format!("out of range: {part}"));
        }
        let mut v = a;
        while v <= b {
            let bit = if hi == 6 && v == 7 { 0 } else { v };
            bits |= 1 << bit;
            match v.checked_add(step) {
                Some(n) => v = n,
                None => break,
            }
        }
    }
    Ok((bits, star))
}

impl Cron {
    pub fn parse(line: &str) -> Result<Cron, String> {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() != 5 {
            return Err(format!("a cron line has five fields: {line}"));
        }
        let (minute, _) = field(parts[0], 0, 59, &[], 0)?;
        let (hour, _) = field(parts[1], 0, 23, &[], 0)?;
        let (day, day_star) = field(parts[2], 1, 31, &[], 0)?;
        let (month, _) = field(parts[3], 1, 12, &MONTHS, 1)?;
        let (weekday, weekday_star) = field(parts[4], 0, 6, &DAYS, 0)?;
        let cron = Cron {
            minute,
            hour: hour as u32,
            day: day as u32,
            month: month as u16,
            weekday: weekday as u8,
            day_star,
            weekday_star,
        };
        let minutes: Vec<u32> = (0..60).filter(|m| minute & (1 << m) != 0).collect();
        let close = minutes.windows(2).any(|w| w[1] - w[0] < 5)
            || (minutes.len() > 1 && 60 + minutes[0] - minutes[minutes.len() - 1] < 5);
        if close {
            return Err("GitHub's shortest schedule is every 5 minutes".into());
        }
        Ok(cron)
    }

    /// Whether the line fires in the minute starting at `unix` (seconds).
    pub fn fires(&self, unix: u64) -> bool {
        let minutes = unix / 60;
        let (minute, hour) = ((minutes % 60) as u32, ((minutes / 60) % 24) as u32);
        let days = (minutes / 1440) as i64;
        let (_, month, day) = civil(days);
        let weekday = ((days + 4).rem_euclid(7)) as u32; // 1970-01-01 was a Thursday
        let day_ok = self.day & (1 << day) != 0;
        let weekday_ok = self.weekday & (1 << weekday) != 0;
        let date_ok = match (self.day_star, self.weekday_star) {
            (false, false) => day_ok || weekday_ok,
            _ => day_ok && weekday_ok,
        };
        self.minute & (1 << minute) != 0 && self.hour & (1 << hour) != 0 && self.month & (1 << month) != 0 && date_ok
    }

    /// The latest minute after `since` and no later than `until` the line
    /// fires
    pub fn last(&self, since: u64, until: u64) -> Option<u64> {
        let mut t = until / 60 * 60;
        let end = since.max(until.saturating_sub(4 * 366 * 86_400));
        while t > end {
            if self.fires(t) {
                return Some(t);
            }
            t -= 60;
        }
        None
    }

    /// The first minute strictly after `unix` the line fires, within ~4 years.
    pub fn next(&self, unix: u64) -> Option<u64> {
        let mut t = (unix / 60 + 1) * 60;
        let end = t + 4 * 366 * 86_400;
        while t < end {
            if self.fires(t) {
                return Some(t);
            }
            t += 60;
        }
        None
    }
}

// days since 1970-01-01 to (year, month 1-12, day 1-31): Howard Hinnant's
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-07 00:00 UTC, a Monday
    const MONDAY: u64 = 1_796_601_600;

    #[test]
    fn civil_dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil((MONDAY / 86_400) as i64), (2026, 12, 7));
        assert_eq!(civil(11_016), (2000, 2, 29));
    }

    #[test]
    fn fields() {
        let c = Cron::parse("30 5 * * 1,3").unwrap();
        assert!(c.fires(MONDAY + 5 * 3600 + 30 * 60));
        assert!(!c.fires(MONDAY + 86_400 + 5 * 3600 + 30 * 60));
        assert!(c.fires(MONDAY + 2 * 86_400 + 5 * 3600 + 30 * 60));
        let c = Cron::parse("*/15 * * * *").unwrap();
        assert!(c.fires(MONDAY + 45 * 60));
        assert!(!c.fires(MONDAY + 46 * 60));
        let c = Cron::parse("0 0 * DEC SUN").unwrap();
        assert!(c.fires(MONDAY + 6 * 86_400));
        assert!(!c.fires(MONDAY));
        let c = Cron::parse("0 0 * * 7").unwrap();
        assert!(c.fires(MONDAY + 6 * 86_400));
        // both day fields restricted: either
        let c = Cron::parse("0 0 1 * MON").unwrap();
        assert!(c.fires(MONDAY));
        assert!(!c.fires(MONDAY + 86_400));
        assert_eq!(Cron::parse("0 12 * * *").unwrap().next(MONDAY), Some(MONDAY + 12 * 3600));
        assert!(Cron::parse("0 0 30 2 *").unwrap().next(MONDAY).is_none());
    }

    // no input panics or hangs: random lines over cron's own alphabet
    #[test]
    fn any_line_is_parsed_or_refused() {
        let alphabet: Vec<char> = "0123456789*/-, abcdefghijklmnopqrstuvwxyzJANMONSUN".chars().collect();
        let mut seed = 0x9e3779b97f4a7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let len = (next() % 40) as usize;
            let line: String = (0..len).map(|_| alphabet[(next() % alphabet.len() as u64) as usize]).collect();
            if let Ok(c) = Cron::parse(&line) {
                let _ = c.fires(next() % 4_000_000_000);
            }
            let numbers: Vec<String> = (0..5)
                .map(|_| match next() % 4 {
                    0 => "*".into(),
                    1 => format!("{}", next() % 100),
                    2 => format!("{}-{}/{}", next() % 70, next() % 70, next()),
                    _ => format!("*/{}", next() as u32),
                })
                .collect();
            let _ = Cron::parse(&numbers.join(" "));
        }
    }

    #[test]
    fn refused() {
        for bad in ["* * * *", "60 * * * *", "* * * * *", "*/2 * * * *", "0 24 * * *", "0 0 0 * *", "a b c d e", "0 0 * 13 *", "5-1 * * * *"] {
            assert!(Cron::parse(bad).is_err(), "{bad}");
        }
        assert!(Cron::parse("0-59/4294967295 * * * *").is_err());
        assert!(Cron::parse("0-59/60 * * * *").is_err());
        assert!(Cron::parse("0 0 * * 9").is_err());
        assert!(Cron::parse("*/5 * * * *").is_ok());
        assert!(Cron::parse("0,30 * * * *").is_ok());
    }
}
