//! The second version of a file that two people, or two devices, changed at
//! once: what it is called (docs/design/files.md, Two versions). Both are
//! kept; the later one stands beside the other as
//! `plan (Ann's version, 26 Dec 16.20).txt`. The time has no colon: Windows
//! takes none in a name.
use crate::device::Device;
use commonty_app_core::commands::Thing;
use commonty_accounts_keys::content::{with_note, Content};
use std::collections::BTreeSet;

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

// a time (seconds since 1970) on this computer's clock
fn local(time: i64) -> Option<libc::tm> {
    libc::time_t::try_from(time).ok().and_then(|t| {
        // SAFETY: a tm is plain numbers (and on Unix a pointer nothing here
        // reads); both calls write only to it
        unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            #[cfg(unix)]
            let ok = !libc::localtime_r(&t, &mut tm).is_null();
            #[cfg(windows)]
            let ok = libc::localtime_s(&mut tm, &t) == 0;
            ok.then_some(tm)
        }
    })
}

/// How far this computer's clock is from UTC at a time, in minutes
pub fn minutes_from_utc(time: i64) -> i16 {
    let Some(tm) = local(time) else { return 0 };
    // the two are less than a day apart: of the same minute of the day, which
    // one is a day ahead shows in the day of the week
    let day = time.div_euclid(86_400);
    let ahead = match (i64::from(tm.tm_wday) - (day + 4)).rem_euclid(7) { 0 => 0, 1 => 1440, _ => -1440 };
    let minutes = i64::from(tm.tm_hour) * 60 + i64::from(tm.tm_min) - time.rem_euclid(86_400) / 60 + ahead;
    i16::try_from(minutes).unwrap_or(0)
}

/// The day it is where this computer is, as "2026-12-26"
pub fn today() -> Option<String> {
    i64::try_from(crate::device::now()).ok().and_then(local).map(|tm| format!("{:04}-{:02}-{:02}", i64::from(tm.tm_year) + 1900, tm.tm_mon + 1, tm.tm_mday))
}

/// `time` where this computer is: "26 Dec 16.20"
fn when(time: u64) -> String {
    match i64::try_from(time).ok().and_then(local) {
        Some(tm) => {
            let month = usize::try_from(tm.tm_mon).ok().and_then(|m| MONTHS.get(m)).copied().unwrap_or_default();
            format!("{} {month} {:02}.{:02}", tm.tm_mday, tm.tm_hour, tm.tm_min)
        }
        None => time.to_string(),
    }
}

/// "Ann's version, 26 Dec 16.20"; nobody known: "another version, …"
pub(crate) fn said(whose: Option<&str>, time: u64) -> String {
    match whose {
        Some(w) => format!("{w}'s version, {}", when(time)),
        None => format!("another version, {}", when(time)),
    }
}

/// The name of the file of which `name` is the second version, for one that a
/// shared space keeps under the long name earlier versions gave it
fn plain_of(name: &str) -> Option<&str> {
    let (plain, id) = name.rsplit_once(".conflict-")?;
    (!plain.is_empty() && !plain.ends_with('/') && id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())).then_some(plain)
}

/// How a second version called `plain` is shown, by none of the names in
/// `taken`, which has it from then on
fn free(plain: &str, said: &str, taken: &mut BTreeSet<String>) -> String {
    let mut n = 1;
    loop {
        let label = if n == 1 { with_note(plain, said) } else { with_note(plain, &format!("{said}, {n}")) };
        if taken.insert(label.clone()) { return label; }
        n += 1;
    }
}

/// How this person's own files that storage keeps beside another are shown:
/// `files` as (name, path, whether it is such a copy, the number its version
/// has on its device, time), in the order they are told apart
pub(crate) fn own<'a>(files: impl Iterator<Item = (&'a str, &'a str, bool, u64, u64)> + Clone) -> Vec<Option<String>> {
    let mut taken: BTreeSet<String> = files.clone().filter(|f| !f.2).map(|f| f.0.to_string()).collect();
    files.map(|(name, path, copy, seq, time)| {
        if !copy { return None; }
        // storage's "report (conflict from laptop).pdf": the device's name
        let mark = with_note(path, "conflict from \0");
        let (before, after) = mark.split_once('\0')?;
        let device = name.strip_prefix(before).and_then(|n| n.strip_suffix(after))?;
        // one whose device has no name here goes by letters; and storage's own
        // number, where a device has two, is no word for a person
        let device = device.split_once(&format!(" {seq}")).filter(|(d, rest)| !d.is_empty() && (rest.is_empty() || rest.strip_prefix(' ').is_some_and(|r| r.bytes().all(|b| b.is_ascii_hexdigit())))).map_or(device, |(d, _)| d);
        let letters = device.len() >= 12 && device.bytes().all(|b| b.is_ascii_hexdigit());
        Some(free(path, &said((!letters).then_some(device), time), &mut taken))
    }).collect()
}

impl Device {
    /// What a save of this person's is called where another came before it
    pub(crate) fn second_said(&self, time: u64) -> String {
        said(self.username().ok().as_deref(), time)
    }

    /// `things` of one shared item, each second version kept under an earlier
    /// version's long name with the words it is shown by
    pub(crate) fn seconds_shown(&self, content: &Content<'_>, things: &mut [Thing]) {
        if !things.iter().any(|t| plain_of(&t.name).is_some()) { return; }
        let state = self.fresh_state().ok();
        let mut taken: BTreeSet<String> = things.iter().map(|t| t.name.clone()).collect();
        for t in things.iter_mut() {
            let Some(plain) = plain_of(&t.name) else { continue };
            // whose signature does not hold is nobody's
            let whose = content.author(&t.name).ok().flatten().and_then(|k| state.as_ref()?.username(&k));
            t.label = Some(free(plain, &said(whose.as_deref(), t.time), &mut taken));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_version_is_shown_by_whose_it_is_and_when() {
        let t = 1_798_302_000;
        let at = when(t);
        assert!(at.contains('.') && !at.contains(':') && at.contains(" Dec "), "{at}");
        assert_eq!(with_note("a/plan.txt", &said(Some("ann"), t)), format!("a/plan (ann's version, {at}).txt"));
        let long = format!("a/plan.txt.conflict-{}", "0f".repeat(32));
        assert_eq!(plain_of(&long), Some("a/plan.txt"));
        for no in ["a/plan.txt", "a/plan.txt.conflict-0f", &format!("a/.conflict-{}", "0f".repeat(32)), &format!("p.conflict-{}", "zz".repeat(32))] { assert_eq!(plain_of(no), None, "{no}"); }
        // one's own: two of one device in one minute, one of a device without a name
        let files = [
            ("plan.txt", "plan.txt", false, 1, t), ("plan (conflict from laptop).txt", "plan.txt", true, 7, t), ("plan (conflict from laptop 12).txt", "plan.txt", true, 12, t),
            ("plan (conflict from 0123456789abcdef).txt", "plan.txt", true, 3, t), ("conflict-notes.txt", "conflict-notes.txt", false, 2, t),
        ];
        assert_eq!(own(files.into_iter()), [
            None, Some(format!("plan (laptop's version, {at}).txt")), Some(format!("plan (laptop's version, {at}, 2).txt")), Some(format!("plan (another version, {at}).txt")), None,
        ]);
    }
}
