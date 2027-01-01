//! Dates that are not to be believed, and what the name or the photos round it
//! say instead (photos.md, Dates and places: the spec, Check dates). Nothing is
//! changed here: the person is asked.
use crate::dates::{self, Date, Sure, DAY};
use crate::exif::days_from_civil;
use crate::index::civil;
use crate::library::Item;
use std::collections::HashMap;

/// Why a date is not to be believed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Future,
    /// the day a camera's clock starts from
    FirstDay,
    /// known only from when the file was last written
    FileOnly,
    /// the day it was scanned
    Scan,
}

/// What says another date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By { Name, Beside }

#[derive(Clone, Debug, PartialEq)]
pub struct Doubt { pub id: [u8; 32], pub why: Why, pub says: Option<(Date, By)> }

// where clocks start: a Mac's, a computer's, an old file system's, a camera's
const FIRST_DAYS: [(i64, i64, i64); 4] = [(1904, 1, 1), (1970, 1, 1), (1980, 1, 1), (2000, 1, 1)];

fn scanned(i: &Item) -> bool {
    let camera = i.camera.as_deref().unwrap_or_default().to_ascii_lowercase();
    let name = file(&i.name).1.to_ascii_lowercase();
    ["scan", "perfection", "fastfoto", "opticfilm"].iter().any(|s| camera.contains(s))
        || name.split(|c: char| !c.is_ascii_alphabetic()).any(|w| matches!(w, "scan" | "scanned" | "scans"))
}

/// Why this photo's date is not to be believed; none where the person said one,
/// or said it is right.
pub fn why(i: &Item, now: i64) -> Option<Why> {
    let d = i.dates();
    if d.right || d.date.is_some_and(|s| s.to.is_some()) { return None; }
    let shown = dates::date(i);
    if i.taken > now.saturating_add(DAY) { return Some(Why::Future); }
    if scanned(i) { return Some(Why::Scan); }
    if FIRST_DAYS.contains(&civil(shown.local().div_euclid(DAY))) { return Some(Why::FirstDay); }
    // a name that says the same day is a second witness
    let named = || from_name(&i.name, i.offset_minutes, now).is_some_and(|n| n.sure <= Sure::Day && (n.taken - i.taken).abs() <= DAY + DAY / 2);
    (d.file_only && !named()).then_some(Why::FileOnly)
}

// its folder, and its name in it without what it ends in
fn file(name: &str) -> (&str, &str) {
    let (folder, last) = name.rfind(['/', '\\']).map_or(("", name), |n| name.split_at(n + 1));
    (folder, last.rsplit_once('.').map_or(last, |(n, _)| n))
}

/// The date a file's name says: "IMG_20190704_153012", "PXL_20210704_133012123"
/// (UTC), "IMG-20190704-WA0012", "Screenshot 2019-07-04 at 15.30.12",
/// "signal-2019-07-04-153012", "FB_IMG_1562254212000", "Anna and Tom 1974".
pub fn from_name(name: &str, offset: i16, now: i64) -> Option<Date> {
    let name = file(name).1;
    // each run of digits, and what stands before it
    let (mut runs, mut before, mut digits): (Vec<(String, String)>, String, String) = Default::default();
    for c in name.chars().take(200).chain(['\0']) {
        if c.is_ascii_digit() { digits.push(c); continue; }
        if !digits.is_empty() { runs.push((std::mem::take(&mut before), std::mem::take(&mut digits))); }
        before.push(c);
    }
    let n = |s: &str| s.parse::<i64>().unwrap_or(-1);
    let day = |y: i64, m: i64, d: i64| {
        let days = days_from_civil(y, m, d);
        ((1990..=civil(now.div_euclid(DAY)).0).contains(&y) && civil(days) == (y, m, d)).then_some(days * DAY)
    };
    let time = |h: i64, m: i64, s: i64| ((0..24).contains(&h) && (0..60).contains(&m) && (0..60).contains(&s)).then_some(h * 3600 + m * 60 + s);
    let sixes = |r: &str| (r.len() >= 6).then(|| time(n(&r[..2]), n(&r[2..4]), n(&r[4..6]))).flatten();
    let between = |x: &str| x.len() <= 1;
    for (at, (_, r)) in runs.iter().enumerate() {
        let rest = &runs[at + 1..];
        // the day in one, or in three
        let (local, rest) = match (r.len(), rest) {
            (8, _) => (day(n(&r[..4]), n(&r[4..6]), n(&r[6..])), rest),
            (14, _) => (day(n(&r[..4]), n(&r[4..6]), n(&r[6..8])).zip(sixes(&r[8..])).map(|(d, s)| d + s), &[][..]),
            (4, [(a, m), (b, d), more @ ..]) if between(a) && between(b) && m.len() == 2 && d.len() == 2 => (day(n(r), n(m), n(d)), more),
            // milliseconds since 1970
            (13, _) => {
                let taken = n(r) / 1000;
                if (1990..=civil(now.div_euclid(DAY)).0).contains(&civil(taken.div_euclid(DAY)).0) { return Some(Date { taken, offset, sure: Sure::Minute }); }
                (None, rest)
            }
            _ => (None, rest),
        };
        let Some(local) = local else { continue };
        if r.len() == 14 { return Some(Date::of_local(local, offset, Sure::Minute)); }
        // the clock in one, or in three ("at 15.30.12")
        let clock = match rest {
            [(a, t), ..] if a.len() <= 1 && matches!(t.len(), 6 | 8 | 9) => sixes(t),
            [(a, h), (b, m), (c, s), ..] if a.len() <= 4 && between(b) && between(c) && [h, m, s].iter().all(|x| x.len() == 2) => time(n(h), n(m), n(s)),
            _ => None,
        };
        let utc = if name.starts_with("PXL_") { 0 } else { offset };
        return Some(match clock { Some(s) => Date { offset, ..Date::of_local(local + s, utc, Sure::Minute) }, None => Date::of_local(local, offset, Sure::Day) });
    }
    // a year among words, and not a camera's number: "IMG_1974"
    let [(before, y)] = &runs[..] else { return None };
    let last = before.trim_end_matches(|c: char| !c.is_alphabetic());
    let word = last.rsplit(|c: char| !c.is_alphabetic()).next().unwrap_or_default().to_ascii_lowercase();
    let counted = before.ends_with(['_', '-']) || ["img", "dsc", "dscn", "dscf", "image", "photo", "pict", "scan", "picture", "file", "mov", "video"].contains(&word.as_str());
    let year = n(y);
    let apart = before.ends_with(|c: char| !c.is_alphanumeric()) || (before.is_empty() && name.chars().any(char::is_alphabetic));
    (y.len() == 4 && (1850..=civil(now.div_euclid(DAY)).0).contains(&year) && apart && !counted).then(|| Date::of_local(days_from_civil(year, 1, 1) * DAY, offset, Sure::Year))
}

// the numbers a camera gives: what stands before the last run of digits, and it
fn numbered(i: &Item) -> Option<((String, &str), u32)> {
    let (folder, name) = file(&i.name);
    let end = name.trim_end_matches(|c: char| !c.is_ascii_digit());
    let start = end.trim_end_matches(|c: char| c.is_ascii_digit());
    let n = &end[start.len()..];
    ((1..=6).contains(&n.len())).then_some(())?;
    Some(((format!("{folder}{start}"), i.camera.as_deref().unwrap_or_default()), n.parse().ok()?))
}

// how far apart two photos' numbers are, to have been taken together
const BESIDE: u32 = 20;
// what those before and after it both say, and no more
fn both(a: &Date, b: &Date) -> Option<Date> {
    if a.sure > Sure::Day || b.sure > Sure::Day { return None; }
    let ((y, m, d), (y2, m2, d2)) = (civil(a.local().div_euclid(DAY)), civil(b.local().div_euclid(DAY)));
    let of = |m, d, sure| Some(Date::of_local(days_from_civil(y, m, d) * DAY, a.offset, sure));
    if (y, m, d) == (y2, m2, d2) { of(m, d, Sure::Day) } else if (y, m) == (y2, m2) { of(m, 1, Sure::Month) } else if y == y2 { of(1, 1, Sure::Year) } else { None }
}

/// Of these photos, the timeline's, those whose date is not to be believed, and what
/// their name or the photos numbered before and after them say.
pub fn doubts(all: &[&Item], now: i64) -> Vec<Doubt> {
    let doubted: Vec<(&Item, Why)> = all.iter().filter_map(|i| why(i, now).map(|w| (*i, w))).collect();
    // only where one is doubted: most libraries have none
    let mut beside: HashMap<(String, &str), Vec<(u32, Date)>> = doubted.iter().filter_map(|(i, _)| Some((numbered(i)?.0, Vec::new()))).collect();
    if !beside.is_empty() {
        let ids: std::collections::HashSet<[u8; 32]> = doubted.iter().map(|(i, _)| i.id).collect();
        for i in all.iter().filter(|i| !ids.contains(&i.id)) {
            if let Some((of, n)) = numbered(i) { if let Some(row) = beside.get_mut(&of) { row.push((n, dates::date(i))); } }
        }
        for row in beside.values_mut() { row.sort_by_key(|(n, d)| (*n, d.taken)); }
    }
    let says = |i: &Item, why: Why| -> Option<(Date, By)> {
        if let Some(d) = from_name(&i.name, i.offset_minutes, now).filter(|d| (why != Why::Scan || d.sure > Sure::Day) && *d != dates::date(i) && d.taken <= now) { return Some((d, By::Name)); }
        let (of, n) = numbered(i)?;
        let row = beside.get(&of)?;
        let at = row.partition_point(|(m, _)| *m < n);
        let (a, b) = (row.get(at.checked_sub(1)?)?, row.get(at)?);
        if n - a.0 > BESIDE || b.0 - n > BESIDE { return None; }
        both(&a.1, &b.1).map(|d| (d, By::Beside))
    };
    doubted.into_iter().map(|(i, why)| Doubt { id: i.id, why, says: says(i, why) }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::{make, read, words, Change, Dates};
    use crate::library::{item, Place};

    // 2027-01-01
    const NOW: i64 = 1_798_761_600;
    fn at(t: &str) -> i64 { read(t).unwrap().date(0).taken }
    fn named(n: u8, name: &str, t: &str) -> Item { Item { name: name.into(), ..item(n, at(t)) } }
    fn only_file(mut i: Item) -> Item { i.set_dates(&Dates { file_only: true, ..Default::default() }); i }

    #[test]
    fn a_name_says_its_date_as_apps_write_it() {
        let of = |n: &str| from_name(n, 120, NOW).map(|d| words(&d));
        for (name, says) in [
            ("IMG_20190704_153012.jpg", "4 July 2019, 15:30"),
            // a Pixel's are UTC, shown by the photo's own clock
            ("PXL_20210704_133012123.jpg", "4 July 2021, 15:30"),
            ("DCIM/Camera/20190704_153012(1).jpg", "4 July 2019, 15:30"),
            ("20190704153012.jpg", "4 July 2019, 15:30"),
            ("IMG-20190704-WA0012.jpg", "4 July 2019"),
            ("Screenshot 2019-07-04 at 15.30.12.png", "4 July 2019, 15:30"),
            ("WhatsApp Image 2019-07-04 at 15.30.12.jpeg", "4 July 2019, 15:30"),
            ("signal-2019-07-04-153012.jpg", "4 July 2019, 15:30"),
            ("FB_IMG_1562247012000.jpg", "4 July 2019, 15:30"),
            ("Anna and Tom 1974.jpg", "1974"),
            ("1968 wedding.png", "1968"),
        ] { assert_eq!(of(name).as_deref(), Some(says), "{name}"); }
        for none in ["IMG_1974.JPG", "DSC01974.JPG", "DSC 1974.jpg", "scan 1974.jpg", "1974.jpg", "IMG_20191341_000000.jpg", "20990704_153012.jpg", "12345678.jpg", "photo-1974.jpg", "", ".", "ü1974ü", "99999999999999999999999999.jpg", "1562247012000123.jpg"] {
            assert_eq!(of(none), None, "{none}");
        }
    }

    #[test]
    fn only_what_is_not_to_be_believed_is_doubted() {
        let why = |i: &Item| super::why(i, NOW);
        assert_eq!(why(&named(1, "a.jpg", "4 July 2019 15:30")), None);
        assert_eq!(why(&named(1, "a.jpg", "4 July 2031 15:30")), Some(Why::Future));
        for day in ["1 January 1970", "1 January 1980 00:03", "1 January 2000 12:00", "1904-01-01"] { assert_eq!(why(&named(1, "a.jpg", day)), Some(Why::FirstDay), "{day}"); }
        assert_eq!(why(&named(1, "Scan 12.jpg", "4 July 2019")), Some(Why::Scan));
        assert_eq!(why(&named(1, "scandinavia.jpg", "4 July 2019")), None);
        assert_eq!(why(&Item { camera: Some("EPSON Perfection V600".into()), ..named(1, "a.jpg", "4 July 2019") }), Some(Why::Scan));
        let file = only_file(named(1, "a.jpg", "4 July 2019 15:30"));
        assert_eq!(why(&file), Some(Why::FileOnly));
        // its name says the same day
        assert_eq!(why(&only_file(named(1, "IMG-20190704-WA0012.jpg", "4 July 2019 23:30"))), None);
        // once the person said a date, or that it is right; a place says nothing of it
        for (change, doubted) in [(Change::Right, false), (Change::At(read("about 1974").unwrap()), false), (Change::Place(Place { lat: 1.0, lon: 1.0 }), true)] {
            let mut i = file.clone();
            make(&mut i, &change, NOW).unwrap();
            assert_eq!(why(&i).is_some(), doubted, "{change:?}");
        }
    }

    #[test]
    fn what_is_proposed_is_what_the_name_or_both_sides_say() {
        let mut all = Vec::new();
        let mut add = |i: Item| { let id = i.id; all.push(i); id };
        let first = add(named(1, "DSC_0100.JPG", "4 July 2019 10:00"));
        let lost = add(named(2, "DSC_0101.JPG", "1 January 2000 00:01"));
        add(named(3, "DSC_0103.JPG", "4 July 2019 18:00"));
        // after it another month: no more than the year is known
        let between = add(named(4, "DSC_0104.JPG", "1 January 2000 00:02"));
        add(named(5, "DSC_0105.JPG", "9 August 2019 18:00"));
        // nothing after it
        let last = add(named(6, "DSC_0106.JPG", "1 January 2000 00:03"));
        // another camera's numbers say nothing
        let other = add(Item { camera: Some("X".into()), ..named(7, "DSC_0102.JPG", "1 January 2000 00:04") });
        let whatsapp = add(only_file(named(8, "IMG-20180203-WA0001.jpg", "4 July 2019")));
        // a scan's own day is no proposal, a year written on it is
        let scan = add(named(9, "scan 2019-07-04.jpg", "4 July 2019"));
        let said: HashMap<[u8; 32], Option<(String, By)>> = doubts(&all.iter().collect::<Vec<_>>(), NOW).into_iter().map(|d| (d.id, d.says.map(|(d, by)| (words(&d), by)))).collect();
        let want = [(lost, Some(("4 July 2019", By::Beside))), (between, Some(("2019", By::Beside))), (last, None), (other, None), (whatsapp, Some(("3 February 2018", By::Name))), (scan, None)];
        assert_eq!(said, want.into_iter().map(|(id, s)| (id, s.map(|(t, by)| (t.to_string(), by)))).collect());
        assert!(!said.contains_key(&first));
    }
}
