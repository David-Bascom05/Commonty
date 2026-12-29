use commonty_movies_core::access::{can_delete, can_see, can_write, Library as Lib, Members, Rung};
use commonty_movies_core::library::{plan, sidecar, Incoming, Kind, Library, Title, Video};
use commonty_movies_core::meta::{self, Details, Found, DAY};
use commonty_movies_core::name::{parse, parse_in, Parsed};
use commonty_movies_core::placement::{choose, BoxFacts, Placement, Viewer};
use commonty_movies_core::progress::{later, personal, Place, Record, Records};
use proptest::prelude::*;
use std::collections::BTreeMap;

fn p(title: &str, year: Option<u32>, s: Option<u32>, e: Option<u32>, et: &str) -> Parsed {
    Parsed { title: title.into(), year, season: s, episode: e, episode_title: et.into() }
}

#[test]
fn names_as_the_old_page_read_them() {
    assert_eq!(parse("Charade (1963).mkv"), p("Charade", Some(1963), None, None, ""));
    assert_eq!(parse("Bonanza.S01E04.The.Paiute.War.1080p.mkv"), p("Bonanza", None, Some(1), Some(4), "The Paiute War"));
    assert_eq!(parse("The.Third.Man.1949.1080p.BluRay.x264.mkv"), p("The Third Man", Some(1949), None, None, ""));
    assert_eq!(parse("Detectorists 3x01.mp4"), p("Detectorists", None, Some(3), Some(1), ""));
    assert_eq!(parse("1917 (2019).mp4"), p("1917", Some(2019), None, None, ""));
    assert_eq!(parse("2001 A Space Odyssey (1968).mkv"), p("2001 A Space Odyssey", Some(1968), None, None, ""));
    assert_eq!(parse("Arrival.2016.2160p.UHD.BluRay.x265.mkv").title, "Arrival");
    assert_eq!(parse("Slow_Horses_S02E10_720p_HDTV.mkv"), p("Slow Horses", None, Some(2), Some(10), ""));
    assert_eq!(parse("Heat.mkv"), p("Heat", None, None, None, ""));
    assert_eq!(parse("grandad holiday 1987.avi"), p("grandad holiday", Some(1987), None, None, ""));
}

#[test]
fn folders_give_the_show_and_season() {
    assert_eq!(parse_in(&["Shows", "Bonanza", "Season 2"], "04 - The Ape.mkv"), p("Bonanza", None, Some(2), Some(4), "The Ape"));
    assert_eq!(parse_in(&["Bonanza (1959)", "S01"], "bonanza.s01e02.mkv").title, "Bonanza");
    assert_eq!(parse_in(&["Bonanza (1959)", "S01"], "bonanza.s01e02.mkv").year, Some(1959));
    // a film in a folder stays a film
    assert_eq!(parse_in(&["Movies"], "Heat (1995).mkv"), p("Heat", Some(1995), None, None, ""));
}

#[test]
fn an_episode_whose_name_has_no_show_is_of_its_folders() {
    // as people keep them
    assert_eq!(parse_in(&["Bonanza", "Season 1"], "S01E01.mkv"), p("Bonanza", None, Some(1), Some(1), ""));
    assert_eq!(parse_in(&["Bonanza"], "S01E01.mkv"), p("Bonanza", None, Some(1), Some(1), ""));
    assert_eq!(parse_in(&["Bonanza (1959)"], "1x01.mkv"), p("Bonanza", Some(1959), Some(1), Some(1), ""));
    assert_eq!(parse_in(&["Shows", "Bonanza"], "S01E02 A Rose for Lotta.mkv"), p("Bonanza", None, Some(1), Some(2), "A Rose for Lotta"));
    assert_eq!(parse_in(&["Bonanza"], "s02e10.1080p.mkv"), p("Bonanza", None, Some(2), Some(10), ""));
    assert_eq!(parse_in(&["Bonanza", "Season 1", "Disc 2"], "S01E05.mkv").title, "Bonanza");
    assert_eq!(parse_in(&["Bonanza", "Specials"], "S00E01.mkv"), p("Bonanza", None, Some(0), Some(1), ""));
    assert_eq!(parse_in(&["Bonanza", "Season 1 1080p"], "S01E01.mkv").title, "Bonanza");
    assert_eq!(parse_in(&["Bonanza.S01.1080p.WEB-DL"], "S01E01.mkv").title, "Bonanza");
    assert_eq!(parse_in(&["Bonanza (1959) - Season 2"], "S02E01.mkv"), p("Bonanza", Some(1959), Some(2), Some(1), ""));
    // a name that says its show keeps it, whatever folder it lies in
    assert_eq!(parse_in(&["Westerns"], "Bonanza S01E01.mkv").title, "Bonanza");
    // a folder that only holds films and shows names none
    assert_eq!(parse_in(&["Downloads"], "S01E01.mkv").title, "S01E01");
    assert_eq!(parse_in(&["TV", "Season 1"], "Bonanza S01E01.mkv").title, "Bonanza");
}

#[test]
fn a_shows_folder_of_bare_episodes_is_one_show() {
    let of = |folders: &[&str], name: &str| Incoming { folders: folders.iter().map(|f| f.to_string()).collect(), name: name.into() };
    let files = [of(&["Bonanza"], "S01E02 Death on Sun Mountain.mkv"), of(&["Bonanza"], "S01E01 A Rose for Lotta.mkv"), of(&["Bonanza", "Season 2"], "S02E01.mkv"),
        of(&["Maverick (1957)"], "1x01.mkv")];
    let pl = plan(&files, false);
    assert_eq!(pl.iter().map(|t| (t.name.as_str(), t.year, t.files.clone())).collect::<Vec<_>>(), [("Bonanza", None, vec![1, 0, 2]), ("Maverick", Some(1957), vec![3])]);
}

#[test]
fn import_groups_films_and_episodes() {
    let files: Vec<Incoming> = [
        (vec!["Slow Horses", "Season 1"], "Slow.Horses.S01E02.mkv"),
        (vec!["Slow Horses", "Season 1"], "Slow.Horses.S01E01.mkv"),
        (vec![], "Arrival (2016).mkv"),
        (vec![], "Arrival (2016).srt"),
        (vec![], "Heat (1995).mkv"),
        (vec![], "Heat (1995) Director's.mkv"),
    ].into_iter().map(|(f, n)| Incoming { folders: f.into_iter().map(String::from).collect(), name: n.into() }).collect();
    let pl = plan(&files, false);
    assert_eq!(pl.len(), 3);
    let show = pl.iter().find(|t| t.kind == Kind::Show).unwrap();
    assert_eq!(show.name, "Slow Horses");
    assert_eq!(show.files, vec![1, 0]);
    let heat = pl.iter().find(|t| t.name == "Heat").unwrap();
    assert_eq!(heat.files.len(), 2);
    assert_eq!(sidecar("Arrival (2016).en.srt"), Some(("Arrival (2016)".into(), "en".into())));
    assert_eq!(sidecar("Arrival (2016).srt"), Some(("Arrival (2016)".into(), String::new())));
    assert_eq!(sidecar("Arrival.mkv"), None);
    // as releases and tools name them: a language's name, flags after it
    assert_eq!(sidecar("Arrival (2016).English.srt"), Some(("Arrival (2016)".into(), "eng".into())));
    assert_eq!(sidecar("Arrival (2016).en.forced.srt"), Some(("Arrival (2016)".into(), "en".into())));
    assert_eq!(sidecar("Arrival (2016).eng.SDH.srt"), Some(("Arrival (2016)".into(), "eng".into())));
    assert_eq!(sidecar("Arrival (2016).hi.srt"), Some(("Arrival (2016)".into(), "hi".into())), "hi alone is Hindi");
    assert_eq!(sidecar("Arrival (2016).en.hi.srt"), Some(("Arrival (2016)".into(), "en".into())), "hi after a language is the flag");
    assert_eq!(sidecar("Arrival (2016).fr.ass"), Some(("Arrival (2016)".into(), "fr".into())));
    assert_eq!(sidecar("Mr. Robot S01E01.srt"), Some(("Mr. Robot S01E01".into(), String::new())), "a dot in a name is not a language");
    assert_eq!(sidecar("Dr.No.1962.srt"), Some(("Dr.No.1962".into(), String::new())));
}

fn video(id: &str, title: &str, s: Option<u32>, e: Option<u32>, added: i64) -> Video {
    Video { id: id.into(), content: format!("c{id}"), name: format!("{id}.mkv"), size: 1, duration_ms: 3_000_000, container: "mkv".into(),
        tracks: vec![], parsed: Parsed::default(), title: title.into(), from: None, season: s, episode: e, added, copy: None, subtitles: vec![], unread: vec![], trashed: None, other: Default::default() }
}
fn title(id: &str, kind: Kind, name: &str) -> Title {
    Title { id: id.into(), kind, name: name.into(), year: None, tmdb: None, unmatched: false, added: 0, main: None, still: None, trashed: None, other: Default::default() }
}
fn lib() -> Library {
    let mut l = Library::default();
    l.titles.insert("show".into(), title("show", Kind::Show, "Severance"));
    l.titles.insert("film".into(), title("film", Kind::Film, "Arrival"));
    for (i, (s, e)) in [(1, 2), (1, 1), (2, 1), (1, 3)].into_iter().enumerate() {
        l.videos.insert(format!("e{s}{e}"), video(&format!("e{s}{e}"), "show", Some(s), Some(e), i as i64));
    }
    l.videos.insert("f".into(), video("f", "film", None, None, 10));
    l
}

#[test]
fn episodes_seasons_and_next() {
    let l = lib();
    let ids: Vec<&str> = l.episodes("show").iter().map(|v| v.id.as_str()).collect();
    assert_eq!(ids, ["e11", "e12", "e13", "e21"]);
    assert_eq!(l.seasons("show"), [1, 2]);
    let mut places = BTreeMap::new();
    assert_eq!(l.next_episode("show", &places).unwrap().id, "e11");
    places.insert("e12".to_string(), Place::new(3000, Some(3000), 5, "a"));
    assert_eq!(l.next_episode("show", &places).unwrap().id, "e13");
    places.insert("e11".to_string(), Place::new(600, Some(3000), 9, "a"));
    assert_eq!(l.next_episode("show", &places).unwrap().id, "e11");
    assert_eq!(l.after(&l.videos["e13"]).unwrap().id, "e21");
    assert_eq!(l.film_file("film").unwrap().id, "f");
    assert_eq!(l.recent(1)[0].id, "film");
}

#[test]
fn continuing_newest_first_one_per_title() {
    let l = lib();
    let mut r = Records::new();
    let mut show = Record::default();
    show.set_place("e11", Place::new(600, Some(3000), 100, "a"));
    show.set_place("e12", Place::new(900, Some(3000), 300, "a"));
    r.insert("show".into(), show);
    let mut film = Record::default();
    film.set_place("f", Place::new(20, Some(6000), 500, "a"));
    r.insert("film".into(), film.clone());
    let c = l.continuing(&r);
    assert_eq!(c.len(), 1, "a film barely begun is not continuing");
    assert_eq!(c[0].video.unwrap().id, "e12");
    film.set_place("f", Place::new(1200, Some(6000), 500, "a"));
    r.insert("film".into(), film);
    let c = l.continuing(&r);
    assert_eq!(c.iter().map(|s| s.title.id.as_str()).collect::<Vec<_>>(), ["film", "show"]);
}

#[test]
fn trash_and_restore() {
    let mut l = lib();
    l.trash_title("film", 100).unwrap();
    assert!(l.films().is_empty());
    assert!(l.expired(100 + 30 * DAY, 30).iter().any(|v| v.id == "f"));
    assert!(l.refers("cf"));
    l.restore_title("film").unwrap();
    assert_eq!(l.films().len(), 1);
}

#[test]
fn done_rule_and_resume() {
    assert!(Place::new(5800, Some(6000), 0, "").done, "under two minutes left");
    assert!(Place::new(5000, Some(5200), 0, "").done);
    assert!(!Place::new(3000, Some(6000), 0, "").done);
    assert!(!Place::new(3000, None, 0, "").done);
    assert_eq!(Place::new(3000, Some(6000), 0, "").resume_from(true), 3000);
    assert_eq!(Place::new(3000, Some(6000), 0, "").resume_from(false), 0);
    assert_eq!(Place::new(10, Some(6000), 0, "").resume_from(true), 0);
    assert_eq!(Place::new(5900, Some(6000), 0, "").resume_from(true), 0);
}

#[test]
fn ratings_one_to_five_and_merge() {
    let mut a = Record::default();
    assert!(a.rate(Some(6), 1).is_err());
    a.rate(Some(4), 10).unwrap();
    let mut b = Record::default();
    b.rate(Some(2), 20).unwrap();
    b.listed = true;
    assert_eq!(a.merge(&b).rating, Some(2));
    assert_eq!(b.merge(&a).rating, Some(2));
}

#[test]
fn progress_names_are_personal_and_ids_only() {
    assert_eq!(personal("me", "abc").unwrap().as_str(), "movies/p/me/abc");
    assert!(personal("../x", "abc").is_none());
    assert!(personal("me", "a/b").is_none());
}

#[test]
fn tmdb_five_and_six_months() {
    let d = Details { looked: 1000, found: Some(Found { tmdb: 1, title: "Arrival".into(), ..Default::default() }) };
    assert!(!meta::due(Some(&d), 1000 + 149 * DAY));
    assert!(meta::due(Some(&d), 1000 + 150 * DAY));
    assert!(meta::shown(Some(&d), 1000 + 179 * DAY).is_some());
    assert!(meta::shown(Some(&d), 1000 + 180 * DAY).is_none());
    assert!(meta::credit([&d], 1000));
    assert!(!meta::credit([&d], 1000 + 200 * DAY));
    // a look-up from the device's future: unknown age, asked again, not shown
    assert!(meta::due(Some(&d), 1000 - 2 * DAY));
    assert!(meta::shown(Some(&d), 1000 - 2 * DAY).is_none());
    assert!(meta::due(None, 0));
    let nothing = Details { looked: 1000, found: None };
    assert!(!meta::due(Some(&nothing), 1000 + DAY));
}

#[test]
fn tmdb_asks_title_and_year_only() {
    assert_eq!(meta::search(Kind::Film, "Paris, Texas", Some(1984)), "https://api.themoviedb.org/3/search/movie?query=Paris%2C%20Texas&include_adult=false&year=1984");
    assert_eq!(meta::search(Kind::Show, "Bonanza", None), "https://api.themoviedb.org/3/search/tv?query=Bonanza&include_adult=false");
    let (u, h) = meta::with_key("https://x/a?b=1", "short");
    assert_eq!((u.as_str(), h), ("https://x/a?b=1&api_key=short", None));
    let long = "t".repeat(100);
    assert_eq!(meta::with_key("https://x/a", &long).1.unwrap(), format!("Bearer {long}"));
    assert_eq!(meta::image("/abc.jpg", "w500").unwrap(), "https://image.tmdb.org/t/p/w500/abc.jpg");
    assert!(meta::image("//evil.com/x", "w500").is_none());
    let body = serde_json::json!({ "results": [{ "id": 329865, "title": "Arrival", "release_date": "2016-11-10", "overview": "o", "poster_path": "/p.jpg", "backdrop_path": "" }] });
    let hit = meta::first_hit(Kind::Film, &body, None).unwrap();
    assert_eq!((hit.found.tmdb, hit.found.year, hit.poster_path.as_deref(), hit.backdrop_path), (329865, Some(2016), Some("/p.jpg"), None));
    assert!(meta::first_hit(Kind::Film, &serde_json::json!({ "results": [] }), None).is_none());
    let s = meta::episodes(&serde_json::json!({ "episodes": [{ "episode_number": 4, "name": "Woe's Hollow", "runtime": 54, "still_path": "/s.jpg" }] }));
    assert_eq!(s[&4].0.runtime, Some(54));
}

fn family() -> (Lib, Members) {
    let mut m = Members::default();
    m.rungs.insert("dad".into(), Rung::Owner);
    m.rungs.insert("kid".into(), Rung::Read);
    m.rungs.insert("mum".into(), Rung::Write);
    m.rungs.insert("guest".into(), Rung::Read);
    m.guests.insert("guest".into());
    (Lib::Shared("fam".into()), m)
}

#[test]
fn who_sees_a_library() {
    let (fam, m) = family();
    assert!(can_see(&fam, "kid", &m) && can_see(&fam, "fam", &m));
    assert!(!can_see(&fam, "guest", &m) && !can_see(&fam, "stranger", &m));
    assert!(!can_write(&fam, "kid", &m) && can_write(&fam, "mum", &m));
    assert!(!can_delete(&fam, "mum", &m) && can_delete(&fam, "dad", &m));
    let mine = Lib::Personal("dad".into());
    assert!(can_see(&mine, "dad", &m) && !can_see(&mine, "mum", &m));
}

fn bx(id: &str, owner: &str) -> BoxFacts {
    BoxFacts { id: id.into(), owner: owner.into(), opted_out: false, up: true, hw_encode: false, spare: 40, upload: 50 }
}

#[test]
fn converting_only_on_permitted_boxes() {
    let (fam, m) = family();
    let v = Viewer { account: "kid".into(), others_running: 0, metered_room: true, device_converts: false };
    let boxes = vec![bx("stranger1", "stranger"), bx("dad1", "dad"), bx("kid1", "kid"), bx("org1", "fam")];
    assert_eq!(choose(&fam, &m, &v, &boxes), Placement::Box("kid1".into()), "the viewer's own first");
    assert_eq!(choose(&fam, &m, &v, &boxes[..2]), Placement::Box("dad1".into()));
    assert_eq!(choose(&fam, &m, &v, &[bx("dad1", "dad"), bx("org1", "fam")]), Placement::Box("org1".into()), "the library owner's next");
    assert_eq!(choose(&fam, &m, &v, &boxes[..1]), Placement::Cannot, "never a stranger's");
    let busy = Viewer { others_running: 1, ..v.clone() };
    assert_eq!(choose(&fam, &m, &busy, &boxes[..2]), Placement::Cannot, "one at once on others' boxes");
    let mut out = bx("dad1", "dad");
    out.opted_out = true;
    assert_eq!(choose(&fam, &m, &v, &[out]), Placement::Cannot);
    let device = Viewer { device_converts: true, ..v.clone() };
    assert_eq!(choose(&fam, &m, &device, &boxes[..1]), Placement::Device);
    let mine = Lib::Personal("kid".into());
    assert_eq!(choose(&mine, &m, &v, &boxes[..2]), Placement::Cannot, "a personal library: only its owner's boxes");
}

// saved while the clock was a year ahead: what the person does next, with the
// clock right again, still counts, here and on their other device
#[test]
fn what_is_done_after_a_clock_ran_ahead_counts_on_every_device() {
    let (ahead, now) = (1_800_000_000, 1_770_000_000);
    let mut here = Record::default();
    here.set_place("v", Place::new(600, Some(6000), ahead, "laptop"));
    here.rate(Some(2), ahead).unwrap();
    let other = here.clone();
    here.set_place("v", Place::new(300, Some(6000), now, "laptop"));
    here.rate(Some(5), now).unwrap();
    for r in [here.clone(), here.merge(&other), other.merge(&here)] {
        assert_eq!((r.places["v"].at, r.rating), (300, Some(5)));
    }
    here.list(true, now);
    assert!(other.merge(&here).listed);
    // both changed it while apart: they settle on the same one
    let (mut a, mut b) = (other.clone(), other);
    a.rate(Some(1), now).unwrap();
    b.rate(Some(4), now).unwrap();
    assert_eq!(a.merge(&b), b.merge(&a));
}

proptest! {
    #[test]
    fn parse_never_panics_and_keeps_a_title(s in ".{0,80}") {
        let r = parse(&s);
        prop_assert!(!r.title.is_empty() || s.trim().is_empty() || r.title == s);
    }

    #[test]
    fn later_is_order_free(a in (0u32..10_000, 0i64..1000, any::<bool>()), b in (0u32..10_000, 0i64..1000, any::<bool>())) {
        let pa = Place { at: a.0, of: None, when: a.1, device: "x".into(), done: a.2 };
        let pb = Place { at: b.0, of: None, when: b.1, device: "y".into(), done: b.2 };
        prop_assert_eq!(later(&pa, &pb), later(&pb, &pa));
    }

    #[test]
    fn a_chosen_box_can_always_see_the_library(owners in proptest::collection::vec(0usize..6, 0..8), viewer in 0usize..6, shared in any::<bool>()) {
        let names = ["dad", "kid", "mum", "guest", "stranger", "fam"];
        let (fam, m) = family();
        let lib = if shared { fam } else { Lib::Personal(names[viewer].into()) };
        let boxes: Vec<BoxFacts> = owners.iter().enumerate().map(|(i, &o)| bx(&format!("b{i}"), names[o])).collect();
        let v = Viewer { account: names[viewer].into(), others_running: 0, metered_room: true, device_converts: false };
        if let Placement::Box(id) = choose(&lib, &m, &v, &boxes) {
            let b = boxes.iter().find(|b| b.id == id).unwrap();
            prop_assert!(can_see(&lib, &b.owner, &m));
        }
    }
}
