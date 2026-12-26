//! What commonty-movies-core promises its dependents: who may see, change and
//! delete a library; a converting box can always see what it converts;
//! progress names are ids only and records merge the same in any order;
//! TMDB's data is never shown past six months; untrusted files never panic.
use commonty_movies_core::access::{can_delete, can_see, can_write, Library, Members, Rung};
use commonty_movies_core::library::Kind;
use commonty_movies_core::meta::{self, Details, Found, DAY};
use commonty_movies_core::placement::{choose, BoxFacts, Placement, Viewer};
use commonty_movies_core::probe::probe;
use commonty_movies_core::progress::{ok_id, personal, Personal, Place, Record};
use commonty_movies_core::subtitles::{parse_text, vtt, Cue};

fn family() -> Members {
    let mut m = Members::default();
    m.rungs.insert("dad".into(), Rung::Owner);
    m.rungs.insert("mum".into(), Rung::Write);
    m.rungs.insert("kid".into(), Rung::Read);
    m.rungs.insert("visitor".into(), Rung::Owner);
    m.guests.insert("visitor".into());
    m
}

fn bx(id: &str, owner: &str, hw: bool) -> BoxFacts {
    BoxFacts { id: id.into(), owner: owner.into(), opted_out: false, up: true, hw_encode: hw, spare: 40, upload: 100 }
}

#[test]
fn a_personal_library_is_reached_only_by_its_owner() {
    let lib = Library::Personal("ann".into());
    let m = family();
    assert!(can_see(&lib, "ann", &m) && can_write(&lib, "ann", &m) && can_delete(&lib, "ann", &m));
    for who in ["dad", "mum", "kid", "visitor", ""] {
        assert!(!can_see(&lib, who, &m), "{who} saw ann's library");
        assert!(!can_write(&lib, who, &m) && !can_delete(&lib, who, &m));
    }
}

#[test]
fn a_guest_never_reaches_a_shared_library_whatever_their_rung() {
    let lib = Library::Shared("fam".into());
    let m = family();
    assert!(!can_see(&lib, "visitor", &m));
    assert!(!can_write(&lib, "visitor", &m));
    assert!(!can_delete(&lib, "visitor", &m));
}

#[test]
fn reading_writing_and_deleting_a_shared_library_climb_the_rungs() {
    let lib = Library::Shared("fam".into());
    let m = family();
    let rights = |who| (can_see(&lib, who, &m), can_write(&lib, who, &m), can_delete(&lib, who, &m));
    assert_eq!(rights("dad"), (true, true, true));
    assert_eq!(rights("mum"), (true, true, false));
    assert_eq!(rights("kid"), (true, false, false));
    assert_eq!(rights("stranger"), (false, false, false));
}

#[test]
fn conversion_prefers_the_viewers_own_box_and_never_one_that_cannot_see() {
    let lib = Library::Shared("fam".into());
    let m = family();
    let v = Viewer { account: "kid".into(), metered_room: true, ..Default::default() };
    // a faster stranger's box loses to everything, the kid's own box wins
    let boxes = [bx("stranger-box", "stranger", true), bx("dad-box", "dad", true), bx("kid-box", "kid", false)];
    assert_eq!(choose(&lib, &m, &v, &boxes), Placement::Box("kid-box".into()));
    let only_strangers = [bx("s1", "stranger", true), bx("g1", "visitor", true)];
    assert_eq!(choose(&lib, &m, &v, &only_strangers), Placement::Cannot);
    let v = Viewer { device_converts: true, ..v };
    assert_eq!(choose(&lib, &m, &v, &only_strangers), Placement::Device);
}

#[test]
fn progress_names_are_made_only_from_ids() {
    for bad in ["", "..", "a/b", "a b", "é", "a\0", &"x".repeat(65)] {
        assert!(!ok_id(bad), "{bad:?} passed as an id");
        assert!(personal(bad, "t").is_none() && personal("me", bad).is_none());
        assert!(Personal::prefix(bad).is_none());
    }
    let p = personal("me", "t-1_A").unwrap();
    assert!(p.as_str().starts_with(&Personal::prefix("me").unwrap()));
}

#[test]
fn records_merge_to_the_same_result_in_any_order() {
    let mut a = Record::default();
    a.set_place("v1", Place::new(100, Some(6000), 10, "phone"));
    a.set_place("v2", Place::new(5990, Some(6000), 30, "phone"));
    a.rate(Some(3), 5).unwrap();
    let mut b = Record::default();
    b.set_place("v1", Place::new(900, Some(6000), 20, "laptop"));
    b.set_place("v2", Place::new(50, Some(6000), 30, "laptop"));
    b.rate(Some(5), 8).unwrap();
    let ab = a.merge(&b);
    assert_eq!(ab, b.merge(&a));
    let (mut c, mut d) = (a.clone(), b.clone());
    c.list(true, 9);
    d.list(false, 7);
    let all = [&a, &b, &c, &d];
    for x in all {
        for y in all {
            for z in all {
                assert_eq!(x.merge(y).merge(z), z.merge(&y.merge(x)));
            }
        }
    }
    assert_eq!(ab.places["v1"].at, 900);
    assert_eq!(ab.rating, Some(5));
    assert!(ab.places["v2"].done, "a tie keeps the further place");
}

#[test]
fn tmdb_data_is_never_shown_past_six_months_or_from_the_future() {
    let d = Details { looked: 10 * DAY, found: Some(Found { tmdb: 7, title: "Heat".into(), ..Default::default() }) };
    assert!(meta::shown(Some(&d), 10 * DAY + meta::EXPIRE - 1).is_some());
    assert!(meta::shown(Some(&d), 10 * DAY + meta::EXPIRE).is_none());
    assert!(meta::shown(Some(&d), 10 * DAY - meta::SKEW - 1).is_none());
    assert!(meta::due(Some(&d), 10 * DAY + meta::REFRESH));
    assert!(meta::due(Some(&d), 10 * DAY + meta::EXPIRE - 1), "asked again before it expires");
}

#[test]
fn a_tmdb_search_carries_only_title_and_year_never_the_key() {
    let u = meta::search(Kind::Film, "Heat&api_key=x", Some(1995));
    assert!(u.starts_with(meta::API));
    assert!(!u.contains("&api_key="), "a title cannot add parameters: {u}");
    assert!(u.ends_with("&year=1995"));
}

#[test]
fn subtitles_survive_webvtt_and_back() {
    let cues = vec![
        Cue { start_ms: 1_000, end_ms: 2_500, text: "Hello".into() },
        Cue { start_ms: 3_723_004, end_ms: 3_724_000, text: "two\nlines".into() },
    ];
    assert_eq!(parse_text(vtt(&cues).as_bytes()), cues);
}

#[test]
fn cue_text_cannot_forge_another_cue() {
    let cues = vec![Cue { start_ms: 0, end_ms: 1_000, text: "a\n\n00:00:05.000 --> 00:00:06.000\nforged".into() }];
    assert_eq!(parse_text(vtt(&cues).as_bytes()).len(), 1);
}

#[test]
fn what_is_not_a_video_probes_as_none_without_panicking() {
    let junk: [&[u8]; 4] = [b"", b"\0\0\0\x08ftyp", &[0xff; 300], b"\x1a\x45\xdf\xa3\xff\xff\xff\xff"];
    for b in junk {
        for c in ["mp4", "mov", "mkv", "webm", "avi", ""] {
            assert!(probe(c, &b).is_none(), "{c} {b:?}");
        }
    }
}
