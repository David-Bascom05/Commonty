//! The Internet Archive's netlabel music as a catalogue: records their
//! makers gave a Creative Commons licence or the public domain. Only those:
//! much of the Archive's other audio is put there by people with no right to.
//! What the Archive says is somebody else's text: cut, cleaned, and only its
//! own addresses are built.
use super::{json, Answer, Ask, Catalogue, Found, Kind, Page, RowName, Song, Stream, Trouble};
use commonty_music_core::archive::{file_url, metadata_url, ok_file, ok_id, seconds};
use commonty_music_core::lookup::encode;
use commonty_music_core::text::{clean_to, plain};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

pub(crate) struct Archive { /** whether what is for noncommercial use alone may be played */ pub noncommercial: bool }

const ROWS: [RowName; 6] = [("popular", "Popular"), ("new", "New"), ("ambient", "Ambient"), ("electronic", "Electronic"), ("jazz", "Jazz"), ("classical", "Classical")];
const GENRES: [RowName; 12] = [("ambient", "Ambient"), ("electronic", "Electronic"), ("jazz", "Jazz"), ("classical", "Classical"), ("rock", "Rock"), ("folk", "Folk"),
    ("hip-hop", "Hip-hop"), ("techno", "Techno"), ("house", "House"), ("experimental", "Experimental"), ("pop", "Pop"), ("reggae", "Reggae")];
/// Asked for a row, and the most a row keeps once the junk is out.
const ASKED: usize = 150;
/// Asked for "New": one label can put up a hundred records in a week, and only two of them are shown.
const ASKED_NEW: usize = 600;
const MOST_ROW: usize = 40;
const MOST_FOUND: usize = 25;
/// Letters in a word that may have two of them wrong, as the suggestions count it.
const LONG: usize = 7;
const MOST_SONGS: usize = 300;
const DAY: u64 = 86_400;

/// The licence an address names: its name, and whether it is for noncommercial use alone.
fn licence(url: &str) -> Option<(String, bool)> {
    let (_, rest) = url.split_once("creativecommons.org/")?;
    let mut parts = rest.trim_matches('/').split('/');
    match (parts.next()?, parts.next()) {
        ("publicdomain", _) | ("licenses", Some("publicdomain")) => Some(("Public domain".into(), false)),
        ("licenses", Some(code)) if matches!(code, "by" | "by-sa" | "by-nd" | "by-nc" | "by-nc-sa" | "by-nc-nd" | "by-nd-nc") => Some((format!("CC {}", code.to_uppercase()), code.contains("nc"))),
        _ => None,
    }
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => clean_to(s, 200).unwrap_or_default(),
        Value::Array(a) => a.first().map(text).unwrap_or_default(),
        _ => String::new(),
    }
}
fn all(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => s.split([';', ',']).map(|s| s.trim().to_lowercase()).collect(),
        Value::Array(a) => a.iter().filter_map(Value::as_str).map(str::to_lowercase).collect(),
        _ => Vec::new(),
    }
}
fn number(v: &Value) -> f64 { v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).filter(|n| n.is_finite() && *n > 0.0).unwrap_or(0.0) }

/// A label's catalogue number, not a name: "DCRPS018", "csr004".
fn code(s: &str) -> bool {
    let s = s.trim();
    let digits = s.chars().rev().take_while(char::is_ascii_digit).count();
    let letters = s.len() - digits;
    (2..=5).contains(&digits) && (1..=8).contains(&letters) && s.is_ascii() && s[..letters].chars().all(|c| c.is_ascii_alphabetic() || c == '-')
}

// "[TFN121] ", " (ca200)", "[treetrunk 292]": the label's number in brackets, at either end
fn uncoded(s: &str) -> &str {
    let label = |open: char, inside: &str| {
        let first = inside.split(' ').next().unwrap_or("").to_lowercase();
        inside.contains(|c: char| c.is_ascii_digit()) && inside.contains(char::is_alphabetic)
            && !matches!(first.trim_end_matches('.'), "disc" | "disk" | "cd" | "vol" | "volume" | "part" | "side") && (open == '[' || code(inside))
    };
    let mut s = s.trim();
    loop {
        let cut = [('[', ']'), ('(', ')')].into_iter().find_map(|(o, c)| {
            if s.starts_with(o) { let end = s.find(c)?; if label(o, &s[1..end]) { return Some(&s[end + 1..]); } }
            if s.ends_with(c) { let at = s.rfind(o)?; if label(o, &s[at + 1..s.len() - 1]) { return Some(&s[..at]); } }
            None
        });
        let cut = cut.or_else(|| s.split_once(": ").or_else(|| s.split_once(" - ")).filter(|(c, _)| code(c)).map(|(_, r)| r));
        match cut.map(|c| c.trim_matches(|c: char| c.is_whitespace() || c == '-')) { Some(c) if !c.is_empty() => s = c, _ => return s }
    }
}

/// The name and maker shown, from what the uploader wrote: the label's number
/// and the maker's name taken out of the title. None when no name is left.
fn named(title: &str, creator: &str, id: &str) -> Option<(String, String)> {
    let several = |s: &str| matches!(plain(s).as_str(), "va" | "v a" | "various" | "various artists" | "various artist");
    // a creator that is a year or a number says nothing
    let mut by = if creator.chars().all(|c| c.is_ascii_digit() || c.is_whitespace()) { String::new() } else { creator.trim().to_string() };
    let mut t = uncoded(title);
    // "Maker - Title", "Maker- Title", "VA-Title"
    if let Some((left, right)) = t.split_once("- ").or_else(|| t.split_once('-').filter(|(l, _)| several(l))) {
        let left = left.trim();
        if !right.trim().is_empty() && (several(left) || by.is_empty() && !left.is_empty() || !left.is_empty() && plain(left) == plain(&by)) {
            if by.is_empty() || several(left) { by = left.into(); }
            t = uncoded(right);
        }
    }
    if several(&by) { by = "Various Artists".into(); }
    if t.is_empty() || code(t.trim_matches(|c| "[]()".contains(c))) || plain(t) == plain(id) || !t.contains(char::is_alphabetic) && t.chars().count() < 2 { return None; }
    Some((t.into(), by))
}

/// What is not a record to listen to: speech, samples, tests, made by a machine by the hundred.
fn junk(title: &str, about: &[String]) -> bool {
    const ABOUT: [&str; 22] = ["spoken word", "spokenword", "poetry", "sermon", "audiobook", "audio book", "lecture", "podcast", "interview", "radio show", "sample pack", "samples", "loops",
        "sound effects", "test recording", "ai-assisted", "ai assisted", "ai generated", "ai-generated", "ai music", "algorithmic", "generative"];
    const TITLE: [&str; 10] = ["sample pack", "samples", "spoken word", "podcast", "test recording", "sound effects", "audiobook", "in a day)", "porn", "rape"];
    let t = title.to_lowercase();
    ABOUT.iter().any(|w| about.iter().any(|a| a.contains(w))) || TITLE.iter().any(|w| t.contains(w))
}

// days since 1970 of "2013-05-18T…"
fn day(date: &str) -> Option<i64> {
    let mut p = date.get(..10)?.split('-').map(|n| n.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) { return None; }
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    Some(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468)
}

/// How popular a record is. People's favourites and reviews count most, for
/// plays are easily made by a program: the plays of its life count by their
/// size alone (their logarithm), without this month's, and this week's only
/// up to three times its usual week.
fn popular(d: &Value, now: u64) -> f64 {
    let (plays, month, week) = (number(&d["downloads"]), number(&d["month"]), number(&d["week"]));
    let weeks = day(d["publicdate"].as_str().unwrap_or("")).map_or(520.0, |p| ((now / DAY) as f64 - p as f64) / 7.0).max(1.0);
    let steady = (plays - month).max(0.0);
    number(&d["num_favorites"]) + 2.0 * number(&d["num_reviews"]) * number(&d["avg_rating"]).min(5.0) / 5.0
        + 4.0 * (1.0 + steady).log10() + 2.0 * (1.0 + week.min(3.0 * steady / weeks)).log10()
}

struct Doc { found: Found, label: String, score: f64, junk: bool }

impl Archive {
    fn address(&self, of: &str, sort: &str, rows: usize) -> String {
        let nc = if self.noncommercial { "" } else { " AND NOT licenseurl:*nc*" };
        let q = format!("collection:netlabels AND mediatype:audio AND format:MP3 AND licenseurl:*creativecommons*{nc}{of}");
        let fields: String = ["identifier", "title", "creator", "subject", "licenseurl", "collection", "publicdate", "downloads", "month", "week", "num_favorites", "num_reviews", "avg_rating"]
            .iter().map(|f| format!("&fl%5B%5D={f}")).collect();
        format!("https://archive.org/advancedsearch.php?q={}{fields}&rows={rows}&sort%5B%5D={}&output=json", encode(&q), encode(sort))
    }

    // the licence again from the item itself: the search's word for it is not enough
    fn free(&self, url: &str) -> Option<String> { licence(url).filter(|(_, nc)| self.noncommercial || !nc).map(|(l, _)| l) }

    fn found(&self, m: &Value) -> Option<Found> {
        let id = m["identifier"].as_str().filter(|i| ok_id(i))?;
        let licence = self.free(&text(&m["licenseurl"]))?;
        let (title, by) = named(&text(&m["title"]), &text(&m["creator"]), id)?;
        Some(Found { source: self.key().into(), kind: Kind::Album, id: id.into(), title, by, cover: true, licence, link: format!("https://archive.org/details/{id}") })
    }

    fn docs(&self, a: Answer, now: u64) -> Result<Vec<Doc>, Trouble> {
        let v = json(a)?;
        let docs = v["response"]["docs"].as_array().ok_or_else(|| Trouble::Down("not the answer expected".into()))?;
        Ok(docs.iter().filter_map(|d| {
            let found = self.found(d)?;
            // the label: the first collection that is one (not the netlabels themselves, nor a person's favourites)
            let label = all(&d["collection"]).into_iter().find(|c| c != "netlabels" && !c.starts_with("fav-")).unwrap_or_default();
            Some(Doc { junk: junk(&found.title, &all(&d["subject"])) || found.by.is_empty(), score: popular(d, now), label, found })
        }).collect())
    }
}

/// One of a maker and two of a label, so nobody fills a row.
fn mixed(docs: Vec<Doc>) -> Vec<Found> {
    let (mut makers, mut labels) = (HashMap::new(), HashMap::new());
    docs.into_iter().filter(|d| !d.junk).filter(|d| {
        let maker = plain(&d.found.by);
        let (of_maker, of_label) = (makers.get(&maker).copied().unwrap_or(0), labels.get(&d.label).copied().unwrap_or(0));
        if d.found.by != "Various Artists" && of_maker >= 1 || !d.label.is_empty() && of_label >= 2 { return false; }
        makers.insert(maker, of_maker + 1);
        labels.insert(d.label.clone(), of_label + 1);
        true
    }).map(|d| d.found).take(MOST_ROW).collect()
}

impl Catalogue for Archive {
    fn key(&self) -> &'static str { "archive" }
    fn rows(&self) -> &'static [RowName] { &ROWS }
    fn genres(&self) -> &'static [RowName] { &GENRES }

    fn row(&self, ask: &dyn Ask, key: &str, now: u64) -> Result<Vec<Found>, Trouble> {
        let (of, sort) = match key {
            "popular" => (String::new(), "num_favorites desc"),
            "new" => (String::new(), "publicdate desc"),
            g if GENRES.iter().any(|(k, _)| *k == g) => (format!(" AND subject:(\"{}\")", g.replace('-', " ")), "num_favorites desc"),
            _ => return Err(Trouble::Missing),
        };
        let mut docs = self.docs(ask.get(&self.address(&of, sort, if key == "new" { ASKED_NEW } else { ASKED }), super::MOST_ANSWER)?, now)?;
        if key != "new" { docs.sort_by(|a, b| b.score.total_cmp(&a.score)); }
        Ok(mixed(docs))
    }

    fn search(&self, ask: &dyn Ask, words: &str) -> Result<Vec<Found>, Trouble> {
        // plain words have no letter the search reads as more than a letter
        let words = plain(words);
        let list: Vec<&str> = words.split(' ').filter(|w| !w.is_empty()).take(8).collect();
        if list.is_empty() { return Ok(Vec::new()); }
        // a word of four letters or more may have one wrong
        let of = |wrong: usize| -> String { list.iter().enumerate().map(|(i, w)| {
            let w: String = w.chars().take(40).collect();
            let mut any = w.clone();
            if i + 1 == list.len() { any.push_str(&format!(" OR {w}*")); }
            let long = w.chars().count();
            if long >= 4 { any.push_str(&format!(" OR {w}~{}", if long >= LONG { wrong } else { 1 })); }
            format!(" AND (title:({any}) OR creator:({any}))")
        }).collect() };
        // no date is needed to put these in order: how well they match does (`fits`), then the plays
        let find = |wrong| -> Result<Vec<Doc>, Trouble> { self.docs(ask.get(&self.address(&of(wrong), "downloads desc", 50), super::MOST_ANSWER)?, 0) };
        let mut docs = find(1)?;
        // a long word may have two, as in the suggestions: asked only when nothing else is found
        if docs.is_empty() && list.iter().any(|w| w.chars().count() >= LONG) { docs = find(2)?; }
        let mut hits: Vec<(u32, Doc)> = docs.into_iter().map(|d| (super::suggest::fits(&words, &d.found.title, &d.found.by), d)).collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.score.total_cmp(&a.1.score)));
        Ok(hits.into_iter().map(|(_, d)| d.found).take(MOST_FOUND).collect())
    }

    fn album(&self, ask: &dyn Ask, id: &str) -> Result<Page, Trouble> {
        let v = json(ask.get(&metadata_url(id).ok_or(Trouble::Missing)?, 8 << 20)?)?;
        let m = &v["metadata"];
        // the item asked for, given freely, and not one the Archive only lends
        let found = self.found(m).filter(|f| f.id == id && text(&m["access-restricted-item"]) != "true").ok_or(Trouble::Missing)?;
        // each recording once: the copy smallest at a good quality, titled by whichever copy says a title
        let mut songs: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
        for f in v["files"].as_array().ok_or(Trouble::Missing)? {
            if f["private"].as_str() == Some("true") { continue; }
            let of = f["original"].as_str().or(f["name"].as_str()).unwrap_or_default();
            songs.entry(of.into()).or_default().push(f);
        }
        let rank = |f: &Value| Some(match f["format"].as_str()? { "VBR MP3" => (0, "audio/mpeg"), "MP3" => (1, "audio/mpeg"), "128Kbps MP3" => (2, "audio/mpeg"), "Ogg Vorbis" => (3, "audio/ogg"), "64Kbps MP3" => (4, "audio/mpeg"), "Flac" | "FLAC" => (5, "audio/flac"), _ => return None });
        let mut songs: Vec<(u64, Song)> = songs.into_iter().filter_map(|(of, copies)| {
            let (f, mime) = copies.iter().filter_map(|f| rank(f).map(|r| (r, *f))).min_by_key(|(r, _)| r.0).map(|((_, m), f)| (f, m))?;
            let name = f["name"].as_str().filter(|n| ok_file(n))?;
            let bytes = number(&f["size"]) as u64;
            if bytes == 0 || bytes > crate::music_remote::MOST_SIZE { return None; }
            let any = |k: &str| copies.iter().map(|c| text(&c[k])).find(|t| !t.is_empty()).unwrap_or_default();
            // no title: the file's own name, without its number and ending
            let title = Some(any("title")).filter(|t| !t.is_empty()).unwrap_or_else(|| {
                let stem = of.rsplit('/').next().unwrap_or(&of);
                let stem = stem.rsplit_once('.').map_or(stem, |p| p.0).replace('_', " ");
                let bare = stem.trim_start_matches(|c: char| c.is_ascii_digit() || " -.".contains(c));
                if bare.is_empty() { stem } else { bare.into() }
            });
            let track = any("track").split('/').next().and_then(|t| t.trim().parse().ok()).unwrap_or(u64::MAX);
            let by = Some(any("artist")).filter(|t| !t.is_empty()).or(Some(any("creator"))).filter(|t| !t.is_empty()).unwrap_or_else(|| found.by.clone());
            Some((track, Song { id: name.into(), title, by, seconds: copies.iter().find_map(|c| seconds(&c["length"])), bytes, mime: mime.into() }))
        }).collect();
        songs.sort_by(|a, b| (a.0, &a.1.id).cmp(&(b.0, &b.1.id)));
        songs.truncate(MOST_SONGS);
        if songs.is_empty() { return Err(Trouble::Missing); }
        // the server that has the item, as the Archive says with it: only one of its own, and a plain path
        let (host, dir) = (text(&v["d1"]), text(&v["dir"]));
        let plain_path = |s: &str| !s.contains("..") && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c));
        let near = (host.ends_with(".archive.org") && !host.contains('/') && plain_path(&host) && dir.starts_with('/') && plain_path(&dir) && dir.ends_with(&format!("/{id}")))
            .then(|| format!("https://{host}{dir}"));
        Ok(Page { found, songs: songs.into_iter().map(|s| s.1).collect(), near })
    }

    fn artist(&self, ask: &dyn Ask, name: &str) -> Result<Vec<Found>, Trouble> {
        let who = plain(name);
        let words: Vec<&str> = who.split(' ').filter(|w| !w.is_empty()).take(8).collect();
        if words.is_empty() { return Err(Trouble::Missing); }
        let docs = self.docs(ask.get(&self.address(&format!(" AND creator:({})", words.join(" AND ")), "publicdate desc", 100), super::MOST_ANSWER)?, 0)?;
        Ok(docs.into_iter().map(|d| d.found).filter(|f| plain(&f.by) == who).collect())
    }

    fn stream(&self, page: &Page, song: &Song) -> Option<Stream> {
        let url = file_url(&page.found.id, &song.id)?;
        let file = url.strip_prefix(&format!("https://archive.org/download/{}", page.found.id))?;
        Some(Stream::File { near: page.near.as_ref().map(|n| format!("{n}{file}")), bytes: song.bytes, url })
    }

    fn cover(&self, id: &str) -> Option<String> { ok_id(id).then(|| format!("https://archive.org/services/img/{id}")) }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Table;
    use super::*;
    use serde_json::json;

    const ON: Archive = Archive { noncommercial: false };

    #[test]
    fn a_title_is_cleaned_of_the_labels_number_and_the_makers_name() {
        for (title, creator, want) in [
            ("[TFN121] I Killed Techno! - Nevermind Nirvana", "I Killed Techno!", Some(("Nevermind Nirvana", "I Killed Techno!"))),
            ("Thomas Park- High Fidelity Shortwave [treetrunk 292]", "Thomas Park", Some(("High Fidelity Shortwave", "Thomas Park"))),
            ("VA-HotOrNot 1 [onmp163]", "VA", Some(("HotOrNot 1", "Various Artists"))),
            ("Various Artists - 100 Years of Noise - Part 1", "Various Artists", Some(("100 Years of Noise - Part 1", "Various Artists"))),
            ("RTSW13: Neonicle - Synthetic Voodoo Night", "", Some(("Synthetic Voodoo Night", "Neonicle"))),
            ("SR120 - Alex Kubotha - Tubal Cain", "Alex Kubotha", Some(("Tubal Cain", "Alex Kubotha"))),
            ("Small Hours (2009)", "Theo Brandt Trio", Some(("Small Hours (2009)", "Theo Brandt Trio"))),
            ("Night Beach [remixes]", "Anna", Some(("Night Beach [remixes]", "Anna"))),
            ("Harbour Lights [Disc 2]", "Anna", Some(("Harbour Lights [Disc 2]", "Anna"))),
            ("Wind-up", "Anna", Some(("Wind-up", "Anna"))),
            ("夜の歌", "2026", Some(("夜の歌", ""))),
            ("DCRPS018", "", None), ("[csr004]", "Anna", None), ("the_item", "Anna", None), ("", "Anna", None), ("Anna - ", "Anna", Some(("Anna -", "Anna"))),
        ] {
            let got = named(title, creator, "the-item");
            assert_eq!(got.as_ref().map(|(t, b)| (t.as_str(), b.as_str())), want, "{title}");
        }
    }

    #[test]
    fn only_what_its_maker_gave_freely_is_taken() {
        for (url, on, all) in [
            ("https://creativecommons.org/licenses/by-sa/4.0/", true, true), ("http://creativecommons.org/licenses/by/2.5/scotland/", true, true),
            ("http://creativecommons.org/publicdomain/zero/1.0/", true, true), ("http://creativecommons.org/licenses/publicdomain/", true, true),
            ("http://creativecommons.org/licenses/by-nc-nd/3.0/", false, true), ("http://creativecommons.org/licenses/sampling+/1.0/", false, false),
            ("https://example.test/mine", false, false), ("", false, false),
        ] {
            assert_eq!(ON.free(url).is_some(), on, "{url}");
            assert_eq!(Archive { noncommercial: true }.free(url).is_some(), all, "{url}");
        }
    }

    fn doc(id: &str, title: &str, by: &str, label: &str, fav: u64) -> Value {
        json!({ "identifier": id, "title": title, "creator": by, "licenseurl": "http://creativecommons.org/licenses/by/3.0/", "collection": [label, "netlabels", "fav-x"],
            "publicdate": "2012-01-01T00:00:00Z", "downloads": 1000, "month": 10, "week": 2, "num_favorites": fav })
    }
    fn answer(docs: Vec<Value>) -> String { json!({ "response": { "docs": docs } }).to_string() }

    #[test]
    fn popular_is_what_people_kept_not_what_a_program_played() {
        let mut played = doc("bot", "Played By Bots", "Nobody", "l1", 0);
        for (k, n) in [("downloads", 85_000), ("month", 84_900), ("week", 40_000)] { played[k] = json!(n); }
        let mut speech = doc("talk", "Evening Talk", "Someone", "l2", 90);
        speech["subject"] = json!("Spoken Word; evening");
        let mut nc = doc("nc", "Not For Us", "Else", "l3", 90);
        nc["licenseurl"] = json!("http://creativecommons.org/licenses/by-nc/3.0/");
        let t = Table::new([("advancedsearch", answer(vec![played, speech, nc, doc("DCRPS018", "DCRPS018", "Anna", "l4", 80), doc("a1", "One", "Anna", "l5", 30),
            doc("a2", "Two", "Anna", "l5", 29), doc("b1", "Three", "Ben", "l5", 28), doc("c1", "Four", "Cleo", "l5", 27), doc("../x", "Five", "Dee", "l6", 90), doc("d1", "Six", "", "l7", 90)]))]);
        let row = ON.row(&t, "popular", 1_766_000_000).unwrap();
        // not the talk, the code, the closed licence, the odd name or the nameless; one of Anna's, two of one label
        assert_eq!(row.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["a1", "b1", "bot"]);
        assert_eq!((row[0].licence.as_str(), row[0].link.as_str()), ("CC BY", "https://archive.org/details/a1"));
        assert_eq!(ON.row(&t, "nothing", 0), Err(Trouble::Missing));
    }

    #[test]
    fn a_long_word_that_finds_nothing_is_asked_again_with_two_letters_wrong() {
        let t = Table::new([("bethofen~2", answer(vec![doc("b", "Beethoven", "Godalni Kvartet", "a", 1)])), ("advancedsearch", answer(vec![]))]);
        assert_eq!(ON.search(&t, "bethofen").unwrap()[0].id, "b");
        assert_eq!(t.asked().len(), 2);
        assert!(ON.search(&t, "nigt").unwrap().is_empty());
        assert_eq!(t.asked().len(), 3, "a short word is asked for once");
    }

    #[test]
    fn a_search_asks_for_the_word_half_typed_and_the_word_mistyped() {
        let t = Table::new([("advancedsearch", answer(vec![doc("x", "Killing Camper", "Van Beethoven Fans", "a", 9), doc("b", "Beethoven", "Godalni Kvartet", "a", 1)]))]);
        let got = ON.search(&t, "  Bethoven) OR mediatype:(movies ").unwrap();
        assert_eq!(got.len(), 2);
        let got = ON.search(&t, "bethoven").unwrap();
        assert_eq!(got[0].id, "b", "the best match first, not the most played");
        let asked = t.asked();
        assert!(asked[1].contains("bethoven%20OR%20bethoven%2A%20OR%20bethoven~1"), "{}", asked[1]);
        // what was typed stays words: it opens no other part of the question
        assert!(!asked[0].contains("mediatype%3A%28") && asked[0].contains("title%3A%28or%29"), "{}", asked[0]);
        assert!(ON.search(&t, " !? ").unwrap().is_empty());
        assert_eq!(t.asked().len(), 2, "nothing to look for: nothing asked");
    }

    #[test]
    fn an_album_lists_each_recording_once_in_order_and_only_its_own_files() {
        let mut m = doc("a1", "One", "Anna", "l", 1);
        let files = json!([
            { "name": "02_second.wav", "source": "original", "format": "WAVE", "size": "90000000", "track": "2" },
            { "name": "02_second.mp3", "source": "derivative", "original": "02_second.wav", "format": "VBR MP3", "size": "4000", "length": "04:29" },
            { "name": "02_second_64kb.mp3", "source": "derivative", "original": "02_second.wav", "format": "64Kbps MP3", "size": "1000" },
            { "name": "01.mp3", "format": "VBR MP3", "size": "5000", "length": "61.5", "title": "First", "track": "1/2", "artist": "Ben" },
            { "name": "03.mp3", "format": "VBR MP3", "size": "0", "title": "Empty" }, { "name": "../04.mp3", "format": "VBR MP3", "size": "9", "title": "Out" },
            { "name": "05.mp3", "format": "VBR MP3", "size": "9", "title": "Hidden", "private": "true" }, { "name": "cover.png", "format": "PNG", "size": "9" } ]);
        let page = |m: &Value| { let t = Table::new([("metadata/", json!({ "metadata": m, "files": files }).to_string())]); ON.album(&t, "a1") };
        let p = page(&m).unwrap();
        assert_eq!(p.songs.iter().map(|s| (s.title.as_str(), s.by.as_str(), s.seconds, s.id.as_str())).collect::<Vec<_>>(),
            [("First", "Ben", Some(61), "01.mp3"), ("second", "Anna", Some(269), "02_second.mp3")]);
        assert_eq!(ON.stream(&p, &p.songs[0]), Some(Stream::File { url: "https://archive.org/download/a1/01.mp3".into(), near: None, bytes: 5000 }));
        // lent, not given; or its licence closed since the search: not played
        m["access-restricted-item"] = json!("true");
        assert_eq!(page(&m), Err(Trouble::Missing));
        let mut m = doc("a1", "One", "Anna", "l", 1);
        m["licenseurl"] = json!("http://creativecommons.org/licenses/by-nc-nd/3.0/");
        assert_eq!(page(&m), Err(Trouble::Missing));
        assert_eq!(ON.album(&Table::new([]), "../x"), Err(Trouble::Missing));
        assert_eq!(ON.cover("../x"), None);
    }
}
