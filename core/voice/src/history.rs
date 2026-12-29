//! History: text only (dictation.md, History). Records are small sealed
//! files in the member's own space; every device deletes expired ones when
//! it syncs.

use serde::{Deserialize, Serialize};

use crate::pipeline::Mode;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Retention {
    Off,
    Day,
    Week,
    #[default]
    Month,
    Year,
    Forever,
}

impl Retention {
    pub fn seconds(self) -> Option<u64> {
        const DAY: u64 = 86_400;
        match self {
            Retention::Off => Some(0),
            Retention::Day => Some(DAY),
            Retention::Week => Some(7 * DAY),
            Retention::Month => Some(30 * DAY),
            Retention::Year => Some(365 * DAY),
            Retention::Forever => None,
        }
    }
}

/// One finished dictation. No audio, no window title, no address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub id: String,
    pub text: String,
    pub raw: String,
    pub lang: Option<String>,
    pub mode: Mode,
    /// The receiving app's name ("Firefox"), never its window title.
    pub app: Option<String>,
    pub device: String,
    /// Seconds since the epoch.
    pub at: u64,
}

/// How far ahead of the reader's clock a record's time may be (app.md: a
/// device whose clock runs fast cannot pin a record).
pub const SKEW: u64 = 300;

impl Record {
    /// `.commonty/dictation/history/<yyyy-mm>/<id>.json` in the member's own space.
    pub fn path(&self) -> String {
        let (y, m) = year_month(self.at);
        format!(".commonty/dictation/history/{y:04}-{m:02}/{}.json", self.id)
    }

    /// `now`: a confirmed time, never the bare clock (`Api::sure`). One dated ahead of it is not old: it waits for its date.
    /// One dated ten years back was dated by a clock that had stopped, and is not old by it either
    pub fn expired(&self, now: u64, keep: Retention) -> bool {
        const NO_DATE: u64 = 10 * 365 * 86_400;
        let Some(limit) = keep.seconds() else { return false };
        limit == 0 || (limit..NO_DATE).contains(&now.saturating_sub(self.at))
    }
}

/// Whether a dictation is written to history at all.
pub fn keep(keep: Retention, field_forbids_learning: bool) -> bool {
    keep != Retention::Off && !field_forbids_learning
}

/// The records of `all` to delete now.
pub fn due(all: &[Record], now: u64, keep: Retention) -> Vec<&Record> {
    all.iter().filter(|r| r.expired(now, keep)).collect()
}

/// Case-insensitive search over text, newest first.
pub fn search<'a>(all: &'a [Record], query: &str) -> Vec<&'a Record> {
    let q = query.to_lowercase();
    let mut hits: Vec<&Record> = all.iter().filter(|r| r.text.to_lowercase().contains(&q)).collect();
    hits.sort_by_key(|a| std::cmp::Reverse(a.at));
    hits
}

/// Civil year and month of a Unix time (Howard Hinnant's days-to-civil).
pub fn year_month(secs: u64) -> (i64, u32) {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(at: u64, text: &str) -> Record {
        Record { id: format!("id{at}"), text: text.into(), raw: text.into(), lang: Some("en".into()), mode: Mode::Clean, app: None, device: "laptop".into(), at }
    }

    #[test]
    fn paths_by_month() {
        assert_eq!(rec(1_766_188_800, "x").path(), ".commonty/dictation/history/2025-12/id1766188800.json");
        assert_eq!(year_month(0), (1970, 1));
        assert_eq!(year_month(951_782_400), (2000, 2)); // 2000-02-29
    }

    #[test]
    fn expiry_by_period() {
        let now = 100 * 86_400;
        let old = rec(now - 31 * 86_400, "old");
        let new = rec(now - 29 * 86_400, "new");
        let all = vec![old.clone(), new.clone()];
        assert_eq!(due(&all, now, Retention::Month), vec![&old]);
        assert!(due(&all, now, Retention::Forever).is_empty());
        assert_eq!(due(&all, now, Retention::Off).len(), 2, "turning history off deletes it");
    }

    #[test]
    fn a_date_that_is_no_age_deletes_nothing() {
        let (day, now) = (86_400, 1_800_000_000);
        for at in [now + 1, now + SKEW + 1, now + 10 * 365 * day, u64::MAX, 0, 1000, now - 11 * 365 * day] {
            for keep in [Retention::Day, Retention::Year] {
                assert!(!rec(at, "from a wrong clock").expired(now, keep), "{at}");
            }
            assert!(rec(at, "none is kept").expired(now, Retention::Off));
        }
        assert!(rec(now - day, "a day old").expired(now, Retention::Day));
        // dated ahead, and that long ago by now
        assert!(rec(now + 1, "ahead then").expired(now + 1 + day, Retention::Day));
    }

    #[test]
    fn nothing_kept_when_off_or_forbidden() {
        assert!(!keep(Retention::Off, false));
        assert!(!keep(Retention::Month, true));
        assert!(keep(Retention::Month, false));
    }

    #[test]
    fn records_have_no_audio_or_titles() {
        let json = serde_json::to_string(&rec(1, "hi")).unwrap();
        for banned in ["audio", "pcm", "title", "url"] {
            assert!(!json.contains(banned), "{banned} in {json}");
        }
        assert!(serde_json::from_str::<Record>(&json.replace("\"at\":1", "\"at\":1,\"audio\":\"x\"")).is_err());
    }

    #[test]
    fn search_newest_first() {
        let all = vec![rec(1, "Ship Commonty"), rec(3, "commonty again"), rec(2, "other")];
        let hits: Vec<u64> = search(&all, "COMMONTY").iter().map(|r| r.at).collect();
        assert_eq!(hits, vec![3, 1]);
    }
}
