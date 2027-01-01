use super::names::{bundle, safe, Names};
use super::zip::{cost, walk, Zip};
use super::*;
use proptest::prelude::*;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};

// 2026-12-24 18:02:05 UTC
const T: i64 = 1_798_135_325;

fn item(n: u8, more: serde_json::Value) -> Item {
    let mut v = serde_json::json!({ "id": hex::encode([n; 32]), "fp": hex::encode([n; 32]), "content": hex::encode([n; 32]),
        "taken": T, "offset_minutes": 60, "bytes": 10, "width": 4, "height": 3, "media": 0, "name": "lake.jpg", "kind": "jpeg" });
    v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    serde_json::from_value(v).unwrap()
}
fn parsed(xmp: &[u8]) -> Vec<(String, String)> {
    use quick_xml::events::Event;
    let mut r = quick_xml::Reader::from_str(std::str::from_utf8(xmp).unwrap());
    let (mut out, mut open) = (Vec::new(), Vec::new());
    loop {
        match r.read_event().unwrap() {
            Event::Start(e) => {
                open.push(e.name().as_ref().to_string());
                for a in e.attributes() { let a = a.unwrap(); out.push((a.key.as_ref().to_string(), quick_xml::escape::unescape(&a.value).unwrap().into_owned())); }
                out.push((open.last().unwrap().clone(), String::new()));
            }
            Event::End(_) => { open.pop(); }
            Event::Text(t) => if open.last().is_some_and(|o| o == "rdf:li") { out.last_mut().unwrap().1.push_str(&t); },
            Event::GeneralRef(g) => if open.last().is_some_and(|o| o == "rdf:li") { out.last_mut().unwrap().1.push_str(&quick_xml::escape::unescape(&format!("&{};", &*g)).unwrap()); },
            Event::Eof => return out,
            _ => {}
        }
    }
}
fn has(x: &[(String, String)], k: &str) -> Option<String> { x.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()) }

#[test]
fn a_name_never_leaves_the_folder_it_is_unpacked_in() {
    for (bad, good) in [("../../.bashrc", ".bashrc"), ("..\\..\\run.bat", "run.bat"), ("/etc/passwd", "passwd"), ("C:\\Windows\\x.dll", "x.dll"), ("a/..", "a"), ("..", "x"), ("", "x"), ("...", "x"), ("C:evil.jpg", "C-evil.jpg"), ("a\0b.jpg", "ab.jpg")] {
        assert_eq!(safe(bad, "x"), good, "{bad:?}");
    }
    // and the zip takes no such name, whoever gives it one
    let mut z = Zip::begin(Cursor::new(Vec::new()));
    for bad in ["../a", "a/../b", "/a", "a//b", "a\\b", "C:/a", "", "a/", "./a", "a\0"] {
        assert!(z.add(bad, T, 0, 0, &mut &b""[..]).is_err(), "{bad:?}");
    }
    assert!(z.is_empty());
}

#[test]
fn a_name_is_one_that_windows_can_write() {
    for (bad, good) in [("CON.jpg", "_CON.jpg"), ("con", "_con"), ("Com1.tar.gz", "_Com1.tar.gz"), ("LPT¹.png", "_LPT¹.png"), ("console.jpg", "console.jpg"), ("lake. . ", "lake"), ("12:30 <a|b>?*\".jpg", "12-30 -a-b----.jpg"),
        // what turns the way it is read goes
        ("a\u{202e}gpj.exe", "agpj.exe")] {
        assert_eq!(safe(bad, "x"), good, "{bad:?}");
    }
    let long = safe(&format!("{}.jpeg", "å".repeat(300)), "x");
    assert!(long.len() <= 120 && long.ends_with("å.jpeg"), "{long}");
}

proptest! {
    #[test]
    fn any_name_is_made_safe(s in "\\PC{0,200}|[./\\\\ ]{0,9}|[a-z.\\x00-\\x1f]{0,300}") {
        let n = safe(&s, "photo");
        prop_assert!(!n.is_empty() && n.len() <= 121 && !n.contains(['/', '\\', ':', '\0', '"', '<', '>', '|', '?', '*']));
        prop_assert!(!n.ends_with(['.', ' ']) && !n.chars().any(char::is_control));
        prop_assert_eq!(safe(&n, "photo"), n);
    }
}

#[test]
fn no_photo_is_unpacked_over_another() {
    let mut told = Names::default();
    let mut all = Vec::new();
    // the same but for its case, an accent in two pieces, Korean in pieces,
    // a raw beside its JPEG, one called as the other's edited copy
    for (name, raw) in [("lake.jpg", false), ("LAKE.jpg", false), ("caf\u{e9}.jpg", false), ("cafe\u{301}.jpg", false), ("\u{ac00}.jpg", false), ("\u{1100}\u{1161}.jpg", false),
        ("sea.jpg", false), ("sea.dng", true), ("sea.cr2", true), ("dock-edited.jpg", false), ("dock.jpg", false)] {
        let (a, b, c) = bundle(&mut told, "Photos/2026/12 December", name, raw);
        all.extend([a, b, c]);
    }
    let names: Vec<&str> = all.iter().step_by(3).map(|n| n.rsplit('/').next().unwrap()).collect();
    assert_eq!(names, ["lake.jpg", "LAKE (2).jpg", "caf\u{e9}.jpg", "cafe\u{301} (2).jpg", "\u{ac00}.jpg", "\u{1100}\u{1161} (2).jpg", "sea.jpg", "sea (2).dng", "sea (3).cr2", "dock-edited.jpg", "dock (2).jpg"]);
    assert_eq!(all.iter().map(|n| n.to_lowercase()).collect::<std::collections::BTreeSet<_>>().len(), all.len());
    // letters that only look alike to the looser rule are left alone
    assert_eq!([told.apart("日.jpg"), told.apart("月.jpg")], ["日.jpg", "月.jpg"]);
    assert_eq!(bundle(&mut Names::default(), "P", "sea.dng", true).2, "P/sea.xmp");
}

#[test]
fn a_caption_that_begins_a_formula_is_a_text_in_the_table() {
    let of = |c: &str| {
        let l = Library { photos: vec![Photo { caption: Some(c.into()), place: Some(Place { lat: -1.5, lon: 2.0 }), ..Photo::of(&item(1, serde_json::json!({}))) }], ..Library::default() };
        String::from_utf8(csv::photos(&l)).unwrap()
    };
    for bad in ["=HYPERLINK(\"http://x\")", "+1", "-1+2", "@SUM(A1)", "\t=1", " =1", "\r=1", "＝1"] {
        let t = of(bad);
        assert!(t.contains(&format!(",\"'{}\",", bad.replace('"', "\"\""))), "{t}");
    }
    let t = of("a \"b\", c\nd");
    assert!(t.contains(",-1.5,2,\"a \"\"b\"\", c\nd\",false,"), "{t}");
    // an album's words too
    let l = Library { albums: vec![Album { name: "=1".into(), about: "@x".into(), photos: vec!["a".into()], ..Album::default() }], ..Library::default() };
    assert!(String::from_utf8(csv::albums(&l, &|_| Some("f".into()))).unwrap().ends_with("\"'=1\",\"'@x\",1,\"f\"\r\n"));
}

#[test]
fn the_xmp_says_what_is_known_and_reads_as_xml_whatever_the_words() {
    let words = "a <b> & \"c\" ]]> \u{1}\n'd' 日本";
    let i = item(1, serde_json::json!({ "favourite": true, "caption": words, "place": { "lat": -42.36, "lon": 71.0582 }, "edits": { "turns": 1 } }));
    let p = Photo { albums: vec!["A/B|C".into(), "Z & Z".into()], people: vec!["Ann".into()], edits: i.edits.clone(), ..Photo::of(&i) };
    let x = parsed(&xmp::of(&p));
    assert_eq!(has(&x, "photoshop:DateCreated").unwrap(), "2026-12-24T19:02:05+01:00");
    // digiKam shows another hour, or day, where most of the dates have the zone on them
    for k in ["xmp:CreateDate", "exif:DateTimeOriginal"] { assert_eq!(has(&x, k).unwrap(), "2026-12-24T19:02:05"); }
    assert_eq!(has(&x, "exif:OffsetTimeOriginal").unwrap(), "+01:00");
    assert_eq!((has(&x, "exif:GPSLatitude").unwrap(), has(&x, "exif:GPSLongitude").unwrap()), ("42,21.600000S".into(), "71,3.492000E".into()));
    assert_eq!((has(&x, "xmp:Rating").unwrap(), has(&x, "commonty:Favourite").unwrap()), ("5".into(), "True".into()));
    assert_eq!(serde_json::from_str::<Recipe>(&has(&x, "commonty:Edits").unwrap()).unwrap().turns, 1);
    let li: Vec<&str> = x.iter().filter(|(k, _)| k == "rdf:li").map(|(_, v)| v.as_str()).collect();
    assert_eq!(li, [words.replace('\u{1}', "").as_str(), "A/B|C", "Z & Z", "Albums|A/B-C", "Albums|Z & Z", "Albums/A-B|C", "Albums/Z & Z", "Ann"]);
    // nothing known is nothing said
    let none = String::from_utf8(xmp::of(&Photo::of(&item(1, serde_json::json!({}))))).unwrap();
    assert!(!["GPS\"", "GPSL", "Rating", "description>", "Hidden", "Edits", "Person"].iter().any(|k| none.contains(k)), "{none}");
}

#[test]
fn a_moment_is_told_on_the_clock_of_where_it_was() {
    assert_eq!([when(T, 0), when(T, -210), when(-1, 330)], ["2026-12-24T18:02:05+00:00", "2026-12-24T14:32:05-03:30", "1970-01-01T05:29:59+05:30"]);
}

#[test]
fn a_corrected_date_has_the_files_own_beside_it_and_a_place_taken_away_is_said_nowhere() {
    use crate::dates::{date, make, read, Change};
    let mut i = item(1, serde_json::json!({ "place": { "lat": 47.5625, "lon": 13.6493 } }));
    make(&mut i, &Change::At(read("the 70s").unwrap()), T).unwrap();
    make(&mut i, &Change::NoPlace, T + 1).unwrap();
    let p = Photo::of(&i);
    assert_eq!((p.sure.as_str(), p.taken.as_str(), p.file_taken.as_deref(), p.date_corrected), ("decade", "1970-01-01T00:00:00+01:00", Some(when(T, 60).as_str()), Some(T)));
    let x = parsed(&xmp::of(&p));
    assert_eq!((has(&x, "exif:DateTimeOriginal"), has(&x, "commonty:DateSure"), has(&x, "commonty:FileDate")), (Some(p.taken.clone()), Some("decade".into()), Some(when(T, 60))));
    assert_eq!((&p.place, &p.file_place, p.place_corrected), (&None, &None, Some(T + 1)));
    for (n, f) in side_files(&Library { photos: vec![p.clone()], ..Library::default() }, &|_| None).unwrap() { assert!(!String::from_utf8(f).unwrap().contains("47.56"), "{n}"); }
    let mut back = item(1, serde_json::json!({}));
    back.set_dates(&p.dates(Some(Place { lat: 47.5625, lon: 13.6493 })));
    assert_eq!((date(&back), &back.place, back.dates()), (date(&i), &None, i.dates()));
    // one that is as its file says has nothing more
    assert!(Photo::of(&item(2, serde_json::json!({}))).dates(None).is_empty());
    for (h, folder) in [(197406, "1974/06 June"), (197400, "1974"), (197423, "1974"), (197050, "1970s")] { assert_eq!(names::month(h), folder); }
}

#[test]
fn the_form_is_written_down_in_the_zip() {
    let p = Photo { place: Some(Place { lat: 1.0, lon: 2.0 }), ..Photo::default() };
    let l = Library { photos: vec![p], albums: vec![Album::default()], missing: vec![Missing::default()], ..Library::default() };
    let v = serde_json::to_value(&l).unwrap();
    let (text, mut keys) = (about(), Vec::new());
    for o in [&v, &v["photos"][0], &v["photos"][0]["place"], &v["albums"][0], &v["missing"][0]] { keys.extend(o.as_object().unwrap().keys().cloned()); }
    let words: std::collections::BTreeSet<&str> = text.split(|c: char| !c.is_alphanumeric() && c != '_').collect();
    for k in keys { assert!(words.contains(k.as_str()), "{k} is not in {ABOUT}"); }
}

#[test]
fn albums_are_lists_in_their_order_and_what_is_missing_is_named() {
    let album = |id: &str, name: &str, photos: &[&str]| Album { id: id.into(), name: name.into(), photos: photos.iter().map(|p| p.to_string()).collect(), ..Album::default() };
    let l = Library { albums: vec![album("1", "Trip", &["b", "a", "gone"]), album("2", "trip", &["a"])], missing: vec![Missing { file: "Photos/c.jpg".into(), why: "not there".into() }], ..Library::default() };
    let files = side_files(&l, &|id| (id != "gone").then(|| format!("Photos/{id}.jpg"))).unwrap();
    let of = |n: &str| String::from_utf8(files.iter().find(|(f, _)| f == n).unwrap_or_else(|| panic!("no {n}")).1.clone()).unwrap();
    assert_eq!(of("Albums/Trip.txt"), "Photos/b.jpg\r\nPhotos/a.jpg\r\n");
    assert_eq!(of("Albums/trip (2).txt"), "Photos/a.jpg\r\n");
    assert_eq!(names::folder("../trip: a/b", "Album"), ".._trip- a_b");
    assert_eq!(of(MISSING), "Photos/c.jpg: not there\r\n");
    assert_eq!(serde_json::from_str::<Library>(&of(LIBRARY)).unwrap(), l);
    // unpacked into one folder, no zip's own files are written over by another's
    let second = side_files(&Library { zip: 2, ..l }, &|_| None).unwrap();
    for (name, _) in second.iter().filter(|(n, _)| files.iter().any(|(f, _)| f == n)) {
        assert!(name == ABOUT || name == "albums.csv" || name.starts_with("Albums/"), "{name}");
    }
    assert!(second.iter().any(|(n, _)| n == "library-2.json"));
}

fn put(z: &mut Zip<impl Read + Write + Seek>, name: &str, bytes: &[u8]) { z.add(name, T, 60, bytes.len() as u64, &mut &bytes[..]).unwrap(); }
fn whole(z: Zip<Cursor<Vec<u8>>>) -> Vec<u8> {
    let (f, len) = z.finish().unwrap();
    let mut b = f.into_inner();
    b.truncate(len as usize);
    b
}

#[test]
fn another_program_reads_the_zip() {
    let mut z = Zip::begin(Cursor::new(Vec::new()));
    put(&mut z, "Photos/日本 (1).jpg", b"one");
    put(&mut z, "empty.txt", b"");
    let long: Vec<u8> = (0..700_003u32).map(|i| (i * 7 % 251) as u8).collect();
    put(&mut z, "long.mp4", &long);
    let said = z.len();
    let b = whole(z);
    assert!(b.len() as u64 <= said && said <= ["Photos/日本 (1).jpg", "empty.txt", "long.mp4"].iter().map(|n| cost(n, 0)).sum::<u64>() + 3 + 700_003 + 98, "what it is said to take is enough");
    let mut a = ::zip::ZipArchive::new(Cursor::new(b)).unwrap();
    assert_eq!(a.len(), 3);
    for (name, bytes) in [("Photos/日本 (1).jpg", &b"one"[..]), ("empty.txt", b""), ("long.mp4", &long)] {
        let mut f = a.by_name(name).unwrap();
        let mut got = Vec::new();
        // it checks the sum too
        f.read_to_end(&mut got).unwrap();
        assert!(got == bytes && f.compression() == ::zip::CompressionMethod::Stored && f.unix_mode() == Some(0o100_644));
        let d = f.last_modified().unwrap();
        assert_eq!((d.year(), d.month(), d.day(), d.hour(), d.minute(), d.second()), (2026, 12, 24, 19, 2, 4));
    }
}

#[test]
fn a_zip_that_was_stopped_keeps_what_is_whole_and_goes_on() {
    let mut z = Zip::begin(Cursor::new(Vec::new()));
    put(&mut z, "a", b"first");
    put(&mut z, "b", b"second");
    let two = z.at();
    put(&mut z, "c", &[7; 5000]);
    let (f, _) = z.finish().unwrap();
    let all = f.into_inner();
    let go_on = |bytes: Vec<u8>| {
        let mut seen = std::collections::BTreeMap::<String, Vec<u8>>::new();
        let z = Zip::go_on(Cursor::new(bytes), &mut |f, at| { f.get_mut().truncate(at as usize); Ok(()) }, &mut |e, b| seen.entry(e.name.clone()).or_default().extend(b)).unwrap();
        (z, seen)
    };
    // stopped at any byte of the third file, or with its last ones not written
    for cut in (two as usize..two as usize + 200).chain([two as usize + 4000]) {
        let (z, seen) = go_on(all[..cut].to_vec());
        assert_eq!((z.entries().len(), z.at()), (2, two), "{cut}");
        assert_eq!(seen["b"], b"second");
    }
    let mut torn = all.clone();
    torn[two as usize + 3000] = 0;
    let (mut z, _) = go_on(torn);
    assert_eq!(z.entries().len(), 2, "one whose bytes did not all reach the disk is not whole");
    put(&mut z, "c", &[7; 5000]);
    assert_eq!(whole(z), all, "as if it had never stopped");
    // stopped in its last list
    assert_eq!(go_on(all[..all.len() - 30].to_vec()).0.entries().len(), 3);
    assert_eq!(walk(&mut Cursor::new(all), &mut |_, _| {}).unwrap().0.len(), 3);
}

#[test]
fn a_source_that_fails_leaves_the_zip_as_it_was() {
    struct Fails;
    impl Read for Fails { fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> { Err(std::io::Error::other("gone")) } }
    let mut z = Zip::begin(Cursor::new(Vec::new()));
    put(&mut z, "a", b"first");
    assert!(z.add("b", T, 0, 9, &mut Fails).is_err());
    assert!(z.add("b", T, 0, 9, &mut &b"short"[..]).is_err() && z.add("b", T, 0, 2, &mut &b"too long"[..]).is_err());
    put(&mut z, "c", b"third");
    z.back_to(1);
    let mut a = ::zip::ZipArchive::new(Cursor::new(whole(z))).unwrap();
    assert!(a.len() == 1 && a.by_index(0).unwrap().name().unwrap() == "a");
}

// a file on the disk with its zeros left out
struct Holes(std::fs::File);
impl Write for Holes {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if b.len() > 4096 && b.iter().all(|x| *x == 0) { self.0.seek(SeekFrom::Current(b.len() as i64))?; return Ok(b.len()); }
        self.0.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> { self.0.flush() }
}
impl Read for Holes { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.0.read(b) } }
impl Seek for Holes { fn seek(&mut self, s: SeekFrom) -> std::io::Result<u64> { self.0.seek(s) } }

#[test]
fn a_film_past_4_gb_and_what_follows_it_are_read() {
    let big = (4u64 << 30) + 5;
    let mut z = Zip::begin(Holes(tempfile::tempfile().unwrap()));
    z.add("film.mp4", T, 0, big, &mut std::io::repeat(0).take(big)).unwrap();
    put(&mut z, "after.jpg", b"after");
    let (f, len) = z.finish().unwrap();
    f.0.set_len(len).unwrap();
    let mut a = ::zip::ZipArchive::new(f.0).unwrap();
    assert_eq!(a.by_name("film.mp4").unwrap().size(), big);
    let mut got = String::new();
    a.by_name("after.jpg").unwrap().read_to_string(&mut got).unwrap();
    assert_eq!(got, "after");
}

#[test]
fn more_files_than_an_old_zip_can_count_are_all_there() {
    let mut z = Zip::begin(Cursor::new(Vec::new()));
    for i in 0..70_000 { put(&mut z, &format!("{i}"), b""); }
    assert_eq!(::zip::ZipArchive::new(Cursor::new(whole(z))).unwrap().len(), 70_000);
}
