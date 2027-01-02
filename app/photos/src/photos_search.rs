//! Search in Photos (docs/design/photos.md, Search): by day, place, album,
//! camera and kind of file. It reads the library's own records, which this
//! device holds in memory while unlocked: no index of its own, nothing
//! written, nothing asked of a box. What is found is a view of the timeline,
//! "search/<what was typed>"; Hidden and Trash are never in one.
use commonty_app_device::sitting::OfSitting;
use commonty_photos_core::dates::{Date, Sure};
use commonty_photos_core::index::civil;
use commonty_photos_core::library::Item;
use crate::when::{when, Days, Now};
use std::collections::{BTreeMap, HashMap};

type Id = [u8; 32];

pub(crate) const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
/// suggestions shown at once
const MOST: usize = 8;
const VIEW: &str = "search/";

/// What was typed, of a view that is a search
pub fn typed(view: &str) -> Option<&str> { view.strip_prefix(VIEW) }

/// Each photo found with where it stands, in the grid's order
pub type Found = std::sync::Arc<Vec<(crate::photos_days::Stands, Id)>>;

/// What the last search found, for its months asked for one by one
#[derive(Default)]
pub struct Last(pub Option<(String, Found)>);
impl OfSitting for Last {
    const APP: &'static str = "photos";
}

/// Each photo's albums, by name
pub fn albums_of(albums: &[(String, String, Vec<Id>)]) -> HashMap<Id, Vec<&str>> {
    let mut out: HashMap<Id, Vec<&str>> = HashMap::new();
    for (_, name, items) in albums {
        for i in items { out.entry(*i).or_default().push(name); }
    }
    out
}

/// The kinds a photo is of, as they are called here
fn kinds(i: &Item) -> Vec<&'static str> {
    let mut out = vec![if i.media == 1 { "Videos" } else { "Photos" }];
    if i.screenshot { out.push("Screenshots"); }
    match i.media { 2 => out.push("RAW"), 3 => out.push("Animated"), 4 => out.push("Motion photos"), _ => {} }
    if i.favourite { out.push("Favourites"); }
    out
}

// the type a file says it is of, and the end of its name: "jpeg", "jpg"
fn types(i: &Item) -> [&str; 2] {
    [i.kind.rsplit('/').next().unwrap_or_default(), i.name.rsplit_once('.').map_or("", |(_, e)| e)]
}

fn parts(text: &str) -> impl Iterator<Item = &str> { text.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()) }

// a word is said by a text when a word of it begins so; one with other signs
// in it ("x-t5") when it is there as it is
fn says(text: &str, word: &str) -> bool {
    if text.is_empty() { return false; }
    // asked of every photo at every key: most names need no copy in small letters
    if text.is_ascii() {
        if word.bytes().all(|b| b.is_ascii_alphanumeric()) { return parts(text).any(|p| begins(p, word)); }
        return word.is_ascii() && text.as_bytes().windows(word.len().max(1)).any(|w| w.eq_ignore_ascii_case(word.as_bytes()));
    }
    let low = text.to_lowercase();
    if word.chars().all(char::is_alphanumeric) { parts(&low).any(|p| p.starts_with(word)) } else { low.contains(word) }
}

// `word` is in small letters
fn begins(text: &str, word: &str) -> bool {
    if text.is_ascii() { text.len() >= word.len() && text.as_bytes()[..word.len()].eq_ignore_ascii_case(word.as_bytes()) } else { text.to_lowercase().starts_with(word) }
}

fn month_of(word: &str) -> impl Iterator<Item = i64> + '_ {
    (1..).zip(MONTHS).filter(move |(_, m)| word.len() >= 3 && m.to_lowercase().starts_with(word)).map(|(n, _)| n)
}

/// What is looked for: every word of it is to hold for a photo
pub struct Query {
    names: bool,
    words: Vec<String>,
    /// the months each word may mean
    months: Vec<Vec<i64>>,
    has_month: bool,
    when: Vec<(usize, usize, Days)>,
}

/// What is typed, without the words that say when, and those as a search of their own: no picture looks like "2024" or
/// "last summer". `now`: what those are measured from
pub fn days_apart(typed: &str, now: Now) -> (String, Option<Query>) {
    let words: Vec<&str> = typed.split_whitespace().take(32).collect();
    let low: Vec<String> = words.iter().map(|w| w.trim_matches(',').to_lowercase()).collect();
    let digits = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit());
    // whole months alone: "mar" may be the beginning of "market"
    let month = |w: &str| MONTHS.iter().any(|m| m.eq_ignore_ascii_case(w));
    let day = |n: usize| {
        let w = low[n].as_str();
        let beside = n.checked_sub(1).and_then(|b| low.get(b)).is_some_and(|b| month(b)) || low.get(n + 1).is_some_and(|b| month(b));
        month(w) || (w.len() == 4 && digits(w) && (w.starts_with("19") || w.starts_with("20"))) || (w.len() <= 2 && digits(w) && beside)
            || (w.len() >= 7 && w.as_bytes()[4] == b'-' && w.bytes().all(|b| b.is_ascii_digit() || b == b'-'))
    };
    let (mut days, mut rest, mut at) = (Vec::<&str>::new(), Vec::<&str>::new(), 0);
    while at < words.len() {
        let n = when(&low, at, now).map_or(usize::from(day(at)), |(n, _)| n);
        if n == 0 { rest.push(words[at]); at += 1; } else { days.extend(&words[at..(at + n).min(words.len())]); at += n; }
    }
    (rest.join(" "), (!days.is_empty()).then(|| Query::of(&days.join(" "), now)))
}

impl Query {
    /// `now`: what "yesterday" and "last summer" are measured from
    pub fn of(typed: &str, now: Now) -> Query {
        let words: Vec<String> = typed.split_whitespace().take(32).map(|w| w.trim_matches(',').to_lowercase()).filter(|w| !w.is_empty()).collect();
        let months: Vec<Vec<i64>> = words.iter().map(|w| month_of(w).collect()).collect();
        let has_month = months.iter().any(|m| !m.is_empty());
        let (mut dates, mut at) = (Vec::new(), 0);
        while at < words.len() {
            match when(&words, at, now) { Some((n, days)) => { dates.push((at, n, days)); at += n; } None => at += 1 }
        }
        Query { names: true, words, months, has_month, when: dates }
    }

    /// For a program: names of people find nothing unless it was given them,
    /// neither those of People nor those an import brought
    pub fn names(mut self, given: bool) -> Query { self.names = given; self }

    /// `town`: the one it was taken near; `albums`: those it is in; `people`: who is in it, by name
    pub fn finds(&self, i: &Item, town: Option<&str>, albums: &[&str], people: &[String]) -> bool { self.finds_or(i, town, albums, people, |_| false) }

    /// The same, or by what else may say a word: the text read in it
    pub fn finds_or(&self, i: &Item, town: Option<&str>, albums: &[&str], people: &[String], read: impl Fn(&str) -> bool) -> bool {
        self.on(&commonty_photos_core::dates::date(i), |w| {
            town.is_some_and(|t| says(t, w))
                || albums.iter().any(|a| says(a, w))
                || (self.names && (people.iter().any(|p| says(p, w)) || i.people().any(|p| says(p, w))))
                || i.camera.as_deref().is_some_and(|c| says(c, w))
                || i.caption.as_deref().is_some_and(|c| says(c, w))
                || (w.len() >= 3 && kinds(i).iter().any(|k| says(k, w)))
                || (w.len() >= 3 && types(i).iter().any(|t| begins(t, w)))
                || (w.len() >= 3 && says(&i.name, w))
                || read(w)
        })
    }

    /// Whether every word is of this day, or what `is` says: for a photo that is no part of the library
    pub fn holds(&self, taken: i64, offset: i16, is: impl Fn(&str) -> bool) -> bool { self.on(&Date { taken, offset, sure: Sure::Day }, is) }

    fn on(&self, date: &Date, is: impl Fn(&str) -> bool) -> bool {
        // a date in words holds when all the days the photo's may mean are of
        // its own, or as the words it is made of
        let (sure, span) = (date.sure, commonty_photos_core::dates::span(date));
        let day = (date.taken + i64::from(date.offset) * 60).div_euclid(86_400);
        let (y, m, d) = civil(day);
        let dated = |n: usize| self.when.iter().any(|(at, len, days)| (*at..at + len).contains(&n) && days.hold(span));
        // "1974" is no January, "June 1974" not its first day, and "1990s" no 1990
        let (y, m, d) = (if sure <= Sure::About { y } else { 0 }, if sure <= Sure::Month { m } else { 0 }, if sure <= Sure::Day { d } else { 0 });
        !self.words.is_empty() && self.words.iter().zip(&self.months).enumerate().all(|(n, (w, months))| {
            if dated(n) { return true; }
            let number: Option<i64> = if w.bytes().all(|b| b.is_ascii_digit()) { w.parse().ok() } else { None };
            if let Some(n) = number {
                if w.len() == 4 && n == y { return true; }
                // a number alone is no day: "24" is one beside "December"
                if w.len() <= 2 && self.has_month && n == d { return true; }
            }
            months.contains(&m)
                || (w.len() >= 7 && w.as_bytes()[4] == b'-' && format!("{y:04}-{m:02}-{d:02}").starts_with(w.as_str()))
                || is(w)
        })
    }
}

/// A photo, its town, its albums and who is in it
pub type Given<'a> = (&'a Item, Option<&'a str>, &'a [&'a str], &'a [String]);

/// What the last word typed may be the beginning of, each with how many
/// photos it leaves: [(what it is, its name, the search with it, how many)]
pub fn suggest(typed: &str, now: Now, photos: &[Given]) -> Vec<(&'static str, String, String, usize)> {
    let typed = typed.trim_start();
    // after a space the next word has not begun
    let Some(last) = typed.rsplit(char::is_whitespace).next().filter(|w| !w.is_empty()) else { return Vec::new() };
    let before = typed[..typed.len() - last.len()].trim();
    let (word, rest) = (last.to_lowercase(), Query::of(before, now));
    let mut all: BTreeMap<(&'static str, String), usize> = BTreeMap::new();
    for (i, town, albums, people) in photos {
        if !before.is_empty() && !rest.finds(i, *town, albums, people) { continue; }
        let mut add = |what: &'static str, name: &str| {
            // what is typed whole already is no suggestion
            if says(name, &word) && name.to_lowercase() != typed.trim().to_lowercase() { *all.entry((what, name.to_string())).or_default() += 1; }
        };
        for p in *people { add("person", p); }
        if let Some(t) = town { add("place", t); }
        for a in *albums { add("album", a); }
        if let Some(c) = &i.camera { add("camera", c); }
        for p in i.people() { add("person", p); }
        for k in kinds(i) { add("kind", k); }
        let (y, m, _) = civil((i.taken + i64::from(i.offset_minutes) * 60).div_euclid(86_400));
        // a year is typed as fast as it is chosen; its months are not
        if commonty_photos_core::dates::date(i).sure <= Sure::Month { add("month", &format!("{} {y}", MONTHS[(m - 1) as usize])); }
    }
    let mut all: Vec<_> = all.into_iter().map(|((what, name), n)| {
        let search = if before.is_empty() { name.clone() } else { format!("{before} {name}") };
        (what, name, search, n)
    }).collect();
    all.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.1.cmp(&b.1)));
    all.truncate(MOST);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2025-12-24 18:02:05 UTC
    const T: i64 = 1_766_599_325;

    fn item(n: u8, taken: i64, more: serde_json::Value) -> Item {
        let mut v = serde_json::json!({ "id": hex::encode([n; 32]), "fp": hex::encode([n; 32]), "content": hex::encode([n; 32]),
            "taken": taken, "bytes": 10, "width": 4, "height": 3, "media": 0, "name": "IMG_2041.HEIC", "kind": "image/heic" });
        for (k, x) in more.as_object().unwrap() { v[k] = x.clone(); }
        serde_json::from_value(v).unwrap()
    }
    // 2026-01-02, a Friday
    const NOW: Now = Now { day: 20_455, south: false };
    fn found(typed: &str, i: &Item, town: Option<&str>, albums: &[&str]) -> bool { Query::of(typed, NOW).finds(i, town, albums, &[]) }

    #[test]
    fn a_date_in_words_finds_its_days_and_still_its_names() {
        let i = item(1, T, serde_json::json!({}));
        for q in ["winter", "last month", "december", "this winter", "winter 2025", "wed new york", "heic last month", "wednesday"] { assert!(found(q, &i, Some("New York"), &[]), "{q}"); }
        for q in ["summer", "yesterday", "today", "last winter", "last month boston", "friday", "last wednesday", "last", "last boat"] { assert!(!found(q, &i, Some("New York"), &[]), "{q}"); }
        // one that is a name too is still found by it
        assert!(found("summer", &i, None, &["Summer house"]) && found("last summer", &i, None, &["Our last summer"]) && !found("last summer", &i, None, &["Summer house"]));
        assert!(found("summer 2025", &i, None, &["Summer house"]));
    }

    #[test]
    fn the_words_that_say_when_are_no_part_of_what_a_picture_shows() {
        let (winter, summer) = (item(1, T, serde_json::json!({})), item(2, T - 180 * 86_400, serde_json::json!({})));
        for (typed, shows, finds) in [("dog last summer", "dog", [false, true]), ("yesterday", "", [false, false]), ("Snow, december 2025", "Snow,", [true, false]),
            ("a boat 24 december", "a boat", [true, false]), ("this winter on the sofa", "on the sofa", [true, false]), ("2025-12 cake", "cake", [true, false])] {
            let (rest, days) = days_apart(typed, NOW);
            let days = days.unwrap_or_else(|| panic!("{typed}"));
            assert_eq!((rest.as_str(), [&winter, &summer].map(|i| days.finds(i, None, &[], &[]))), (shows, finds), "{typed}");
        }
        // what says no time stays whole
        for typed in ["2 dogs", "the last boat", "market", "mar", "1234 steps", ""] {
            let (rest, days) = days_apart(typed, NOW);
            assert!(rest == typed && days.is_none(), "{typed}: {rest}");
        }
    }

    #[test]
    fn a_photo_is_found_by_its_day_place_album_camera_and_kind() {
        let i = item(1, T, serde_json::json!({ "camera": "Apple iPhone 15", "caption": "Snow at last", "people": ["Ana Ruiz"] }));
        let is = |q: &str| found(q, &i, Some("New York"), &["Grandma 90"]);
        for q in ["2025", "dec", "December 2025", "24 december", "2025-12", "2025-12-24", "new york", "york, dec", "grandma", "iphone 15", "heic", "photos", "snow", "2041", "img_2041", "GRANDMA iphone december", "ruiz"] {
            assert!(is(q), "{q}");
        }
        for q in ["", "  ", "2024", "november", "23 december", "2025-12-25", "24", "boston", "video", "screenshot", "raw", "ork", "grandma boston", "41"] {
            assert!(!is(q), "{q}");
        }
    }

    #[test]
    fn a_date_known_by_its_year_is_no_january() {
        let of = |t: &str| { let mut i = item(1, T, serde_json::json!({})); commonty_photos_core::dates::make(&mut i, &commonty_photos_core::dates::Change::At(commonty_photos_core::dates::read(t).unwrap()), T).unwrap(); i };
        let finds = |t: &str, q: &str| found(q, &of(t), None, &[]);
        assert!(finds("about 1974", "1974") && !finds("about 1974", "january") && !finds("about 1974", "1974-01"));
        assert!(finds("June 1974", "june 1974") && !finds("June 1974", "1 june"));
    }

    // a date in words finds no photo by the day its unsure date is kept at
    #[test]
    fn an_unsure_date_is_not_found_by_the_day_it_is_kept_at() {
        // the month after it: "last month" is June 1974, and January 1974
        let finds = |t: &str, q: &str, now: i64| { let mut i = item(1, T, serde_json::json!({})); commonty_photos_core::dates::make(&mut i, &commonty_photos_core::dates::Change::At(commonty_photos_core::dates::read(t).unwrap()), T).unwrap(); Query::of(q, Now { day: now, south: false }).finds(&i, None, &[], &[]) };
        let (feb, july) = (1_500, 1_650);
        assert!(finds("10 January 1974", "last month", feb) && finds("10 January 1974", "winter 1973", feb) && finds("10 June 1974", "last month", july));
        for q in ["last month", "winter 1973", "january 1974", "june 1974", "summer 1974", "winter 1974", "tuesday", "1 january", "summer", "winter"] { assert!(!finds("about 1974", q, feb), "{q}"); }
        for q in ["last month", "summer 1974", "summer", "this year"] { assert!(finds("June 1974", q, july), "{q}"); }
        for q in ["winter 1974", "january 1974", "saturday", "1 june 1974", "yesterday"] { assert!(!finds("June 1974", q, july), "{q}"); }
        assert!(finds("about 1974", "1974", feb) && finds("June 1974", "1974", july) && finds("June 1974", "june 1974", july));
        assert!(finds("about 1974", "this year", feb) && finds("summer 1974", "summer 1974", feb) && !finds("summer 1974", "june 1974", feb) && !finds("summer 1974", "last month", july));
        // a decade is no one year
        assert!(finds("the 70s", "1970s", feb) && finds("about 1974", "the 70s", feb));
        assert!(!finds("the 70s", "1970", feb) && !finds("the 70s", "1974", feb));
    }

    #[test]
    fn what_a_photo_shows_is_asked_without_the_days() {
        let of = |t: &str| { let (w, q) = days_apart(t, Now { day: 1_500, south: false }); (w, q.map(|q| q.words.join(" "))) };
        assert_eq!(of("dog on a beach 2024"), ("dog on a beach".into(), Some("2024".into())));
        assert_eq!(of("May snow 2025-12"), ("snow".into(), Some("may 2025-12".into())));
        assert_eq!(of("7 dogs, maybe 1200"), ("7 dogs, maybe 1200".into(), None));
        assert_eq!(of("2024"), (String::new(), Some("2024".into())));
        assert_eq!(of("dog last summer"), ("dog".into(), Some("last summer".into())));
        assert_eq!(of("snow winter 2023"), ("snow".into(), Some("winter 2023".into())));
        // a season is a date, as it is where no picture is looked at
        assert_eq!(of("summer dress"), ("dress".into(), Some("summer".into())));
    }

    #[test]
    fn a_text_says_a_word_the_same_with_and_without_its_copy() {
        let slow = |t: &str, w: &str| !t.is_empty() && { let low = t.to_lowercase(); if w.chars().all(char::is_alphanumeric) { parts(&low).any(|p| p.starts_with(w)) } else { low.contains(w) } };
        for t in ["", "IMG_2041.HEIC", "Apple iPhone 15", "X-T5", "Straße in Köln", "K\u{212a}elvin", "New York", "a", "\u{130}stanbul"] {
            for w in ["img", "2041", "041", "x-t5", "-t", "iphone", "1", "kö", "straße", "york", "new y", "k", "kelvin", "kk", "i", "img_2041.heic.more"] {
                assert_eq!(says(t, w), slow(t, w), "{t:?} {w:?}");
                assert_eq!(begins(t, w), t.to_lowercase().starts_with(w), "{t:?} {w:?}");
            }
        }
    }

    // cargo test --release -p commonty-app-photos --lib how_long_names_take -- --ignored --nocapture
    #[test]
    #[ignore = "prints how long 100,000 photos take"]
    fn how_long_names_take() {
        let all: Vec<Item> = (0..100_000i64).map(|n| item((n % 251) as u8, T - n * 15_000, serde_json::json!({ "name": format!("IMG_{n}.jpg") }))).collect();
        for q in ["im", "dog on a beach", "img 99"] {
            let (query, began) = (Query::of(q, NOW), std::time::Instant::now());
            let n = all.iter().filter(|i| query.finds(i, None, &[], &[])).count();
            eprintln!("{q:?}: {n} in {:.1} ms", began.elapsed().as_secs_f64() * 1000.0);
        }
    }

    #[test]
    fn a_day_is_the_one_where_the_photo_was_taken() {
        // 18:02 in London is the next morning in Auckland
        let i = item(1, T, serde_json::json!({ "offset_minutes": 13 * 60 }));
        assert!(found("25 december", &i, None, &[]) && !found("24 december", &i, None, &[]));
    }

    #[test]
    fn videos_screenshots_raws_and_favourites_are_kinds() {
        let video = item(1, T, serde_json::json!({ "media": 1, "name": "clip.mp4", "kind": "video/mp4" }));
        assert!(found("videos", &video, None, &[]) && found("vid", &video, None, &[]) && found("mp4", &video, None, &[]) && !found("photos", &video, None, &[]));
        let shot = item(2, T, serde_json::json!({ "screenshot": true, "favourite": true, "name": "a.png", "kind": "image/png" }));
        assert!(found("screenshots", &shot, None, &[]) && found("favourites png", &shot, None, &[]) && !found("videos", &shot, None, &[]));
        assert!(found("raw", &item(3, T, serde_json::json!({ "media": 2, "name": "DSC_1.NEF", "kind": "image/x-nikon-nef" })), None, &[]));
    }

    #[test]
    fn suggestions_finish_the_word_and_count_what_they_leave() {
        let (a, b, c) = (item(1, T, serde_json::json!({ "camera": "NIKON Z 50", "people": ["Zoe"] })), item(2, T, serde_json::json!({})), item(3, T - 40 * 86_400, serde_json::json!({ "media": 1 })));
        let (none, trip): (&[&str], &[&str]) = (&[], &["New trip"]);
        let all = [(&a, Some("New York"), trip, &[][..]), (&b, Some("New York"), none, &[]), (&c, Some("Boston"), none, &[])];
        let of = |q: &str| suggest(q, NOW, &all).into_iter().map(|(w, n, s, k)| format!("{w}|{n}|{s}|{k}")).collect::<Vec<_>>();
        assert_eq!(of("new"), ["place|New York|New York|2", "album|New trip|New trip|1"]);
        assert_eq!(of("new york nik"), ["camera|NIKON Z 50|new york NIKON Z 50|1"]);
        assert_eq!(of("boston vid"), ["kind|Videos|boston Videos|1"]);
        assert_eq!(of("nov"), ["month|November 2025|November 2025|1"]);
        assert_eq!(of("zo"), ["person|Zoe|Zoe|1"]);
        assert!(of("").is_empty() && of("new ").is_empty() && of("Boston").is_empty() && of("zz").is_empty());
        // a suggestion taken finds as many as it said
        for (_, _, search, n) in ["new", "bos", "dec", "nik"].iter().flat_map(|q| suggest(q, NOW, &all)) {
            assert_eq!(all.iter().filter(|(i, t, a, w)| Query::of(&search, NOW).finds(i, *t, a, w)).count(), n, "{search}");
        }
    }

    // how long a letter typed takes over a large library, by the numbers:
    //   cargo test --release -p commonty-app-photos --lib photos_search -- --ignored --nocapture
    #[test]
    #[ignore]
    fn how_long_a_search_takes() {
        let items: Vec<Item> = (0..50_000u32).map(|n| {
            let mut i = item(1, T - i64::from(n) * 3600, serde_json::json!({ "camera": "Apple iPhone 15", "name": format!("IMG_{n}.HEIC") }));
            i.id[..4].copy_from_slice(&n.to_be_bytes());
            i.place = serde_json::from_value(serde_json::json!({ "lat": 40.0 + f64::from(n % 900) / 100.0, "lon": -74.0 })).ok();
            i
        }).collect();
        let _ = crate::map::near(0.0, 0.0);
        for q in ["d", "december", "new york dec", "iphone 2024", "zebra"] {
            let t = std::time::Instant::now();
            let all: Vec<_> = items.iter().map(|i| (i, i.place.as_ref().and_then(|p| crate::map::near(p.lat, p.lon)), &[][..], &[][..])).collect();
            let query = Query::of(q, NOW);
            let n = all.iter().filter(|(i, t, a, w)| query.finds(i, *t, a, w)).count();
            let s = suggest(q, NOW, &all).len();
            eprintln!("{q}: {n} photos, {s} suggestions, {:?}", t.elapsed());
        }
    }

    #[test]
    fn people_are_found_by_name_with_a_place_and_together() {
        let (ada, both) = (["Ada Example".to_string()], ["Ada Example".to_string(), "Bo".to_string()]);
        let (i, j) = (item(1, T, serde_json::json!({})), item(2, T, serde_json::json!({})));
        let finds = |q: &str, who: &[String]| Query::of(q, NOW).finds(&i, Some("Brighton"), &[], who);
        assert!(finds("ada brighton", &ada) && finds("bo, ada", &both) && !finds("bo ada", &ada) && !finds("ada", &[]));
        let all = [(&i, None, &[][..], &ada[..]), (&j, None, &[], &both)];
        assert_eq!(suggest("ad", NOW, &all), [("person", "Ada Example".to_string(), "Ada Example".to_string(), 2)]);
    }

    // neither the names of People nor those an import brought
    #[test]
    fn a_program_not_given_names_finds_no_photo_by_them() {
        let mut i = item(1, T, serde_json::json!({}));
        i.set_facts(&commonty_photos_core::facts::Facts { people: vec!["Cleo Import".into()], ..Default::default() });
        let (ada, finds) = (["Ada Example".to_string()], |q: &str, given| Query::of(q, NOW).names(given));
        for q in ["ada", "cleo"] {
            assert!(finds(q, true).finds(&i, Some("Brighton"), &[], &ada) && !finds(q, false).finds(&i, Some("Brighton"), &[], &ada), "{q}");
        }
        assert!(finds("brighton", false).finds(&i, Some("Brighton"), &[], &ada));
    }

    #[test]
    fn any_text_is_only_looked_for() {
        let i = item(1, T, serde_json::json!({}));
        for q in ["\u{0}", "%", "99999999999999999999999", "0", "-------", "éééé-é", "😀😀😀😀-", "a\u{301}", &"x ".repeat(5000)] {
            let _ = found(q, &i, Some("Åre"), &["日本"]);
            let _ = suggest(q, NOW, &[(&i, Some("Åre"), &["日本"], &[])]);
        }
        assert!(found("日", &i, None, &["日本"]) && found("åre", &i, Some("Åre"), &[]));
    }
}
