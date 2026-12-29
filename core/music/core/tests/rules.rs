//! Property tests for the rules: rights in a shared library (T4), private
//! names (T3), history merging, grouping and matching.
use commonty_music_core::access::{Library, Rung};
use commonty_music_core::entry::{Track, TrackRef};
use commonty_music_core::group;
use commonty_music_core::history::{self, Play};
use commonty_music_core::names::{Library as Lib, Personal, PERSONAL_PREFIX};
use commonty_music_core::rights::{self, Action, Holders, Rights, Role, Standing, Version};
use commonty_music_core::tags::{Codec, Container, Tags};
use proptest::prelude::*;

fn role() -> impl Strategy<Value = Option<Role>> {
    prop_oneof![Just(None), Just(Some(Role::Owner)), Just(Some(Role::Admin)), Just(Some(Role::Member)), Just(Some(Role::Guest))]
}

fn rung() -> impl Strategy<Value = Option<Rung>> {
    prop_oneof![Just(None), Just(Some(Rung::Read)), Just(Some(Rung::Write)), Just(Some(Rung::Owner))]
}

fn holders() -> impl Strategy<Value = Holders> {
    prop_oneof![
        Just(Holders::Managers),
        Just(Holders::Everyone),
        proptest::collection::btree_set("[a-c]", 0..3).prop_map(Holders::Named)
    ]
}

fn rights_s() -> impl Strategy<Value = Rights> {
    (holders(), holders(), holders()).prop_map(|(add, edit, delete)| Rights { add, edit, delete })
}

/// Each writer's standing at each position, drawn once.
fn world() -> impl Strategy<Value = Vec<(Option<Role>, Option<Rung>, Rights)>> {
    proptest::collection::vec((role(), rung(), rights_s()), 3 * 4)
}

fn writer_index(w: &str) -> usize {
    (w.as_bytes()[0] - b'a') as usize
}

fn versions() -> impl Strategy<Value = Vec<Version<u8>>> {
    proptest::collection::vec(("[a-c]", 0u64..4, 0u64..4, any::<bool>(), any::<u8>()), 0..12)
        .prop_map(|v| v.into_iter().map(|(w, p, i, t, b)| Version { writer: w, position: p, ingested: i, trashed: t, body: b }).collect())
}

proptest! {
    /// T4: whatever the fold ends on was written by someone who held every
    /// right its change needed then; an ignored version changed nothing.
    #[test]
    fn fold_takes_only_the_entitled(w in world(), vs in versions()) {
        let standing = |who: &str, pos: u64| {
            let (role, rung, rights) = w[writer_index(who) * 4 + pos as usize].clone();
            Standing { role, rung, rights }
        };
        let lib = Library::Shared("fam".into());
        let f = rights::fold(&lib, &vs, standing);
        // replay: each taken version needs its actions allowed against the state before it
        let mut cur: Option<&Version<u8>> = None;
        let mut ignored = 0;
        for v in &vs {
            let acts = rights::actions(cur.map(|c| c.trashed), v.trashed);
            let placed = v.position <= v.ingested && v.position >= cur.map_or(0, |c| c.position);
            let s = standing(&v.writer, v.position);
            let then = standing(&v.writer, v.ingested);
            if placed && acts.iter().all(|a| rights::may(*a, &v.writer, &s) && rights::may(*a, &v.writer, &then)) {
                prop_assert!(v.position >= cur.map_or(0, |c| c.position));
                for x in [&s, &then] {
                    prop_assert!(x.rung >= Some(Rung::Write));
                    prop_assert!(!matches!(x.role, None | Some(Role::Guest)));
                }
                cur = Some(v);
            } else {
                ignored += 1;
            }
        }
        prop_assert_eq!(f.current.as_ref(), cur);
        prop_assert_eq!(f.ignored.len(), ignored);
    }

    /// A writer whose right was taken away at position `cut` names an older
    /// position, when they still had it: the version is ignored, because the
    /// record at ingest (after the cut) refuses them.
    #[test]
    fn revoked_writer_naming_old_position_is_ignored(cut in 1u64..10, named in 0u64..10, extra in 0u64..10, trashed in any::<bool>()) {
        let named = named.min(cut - 1);
        let ingested = cut + extra;
        let r = Rights { add: Holders::Everyone, edit: Holders::Everyone, delete: Holders::Everyone };
        let standing = |who: &str, pos: u64| {
            let role = if who == "admin" { Some(Role::Admin) } else if pos < cut { Some(Role::Member) } else { None };
            Standing { role, rung: role.map(|_| Rung::Write), rights: r.clone() }
        };
        let lib = Library::Shared("fam".into());
        let first = Version { writer: "admin".to_string(), position: 0, ingested: 0, trashed: false, body: 1u8 };
        let late = Version { writer: "gone".to_string(), position: named, ingested, trashed, body: 2u8 };
        let f = rights::fold(&lib, &[first.clone(), late], standing);
        prop_assert_eq!(f.current, Some(first));
        prop_assert_eq!(f.ignored.len(), 1);
        prop_assert_eq!(f.ignored[0].writer.as_str(), "gone");
    }

    /// Owners and admins with Write may everything, whatever the rights.
    #[test]
    fn managers_hold_every_right(r in rights_s(), who in "[a-z]{1,4}") {
        for role in [Role::Owner, Role::Admin] {
            let s = Standing { role: Some(role), rung: Some(Rung::Write), rights: r.clone() };
            for a in [Action::Add, Action::Edit, Action::Trash, Action::Restore] {
                prop_assert!(rights::may(a, &who, &s));
            }
        }
    }

    /// History lines merge to the same set whatever order the copies come in,
    /// and merging is idempotent.
    #[test]
    fn history_merge_is_a_set(a in plays(), b in plays()) {
        let ab = history::merge(&a, &b);
        let ba = history::merge(&b, &a);
        prop_assert_eq!(&ab, &ba);
        prop_assert_eq!(history::merge(&ab, &ab), ab.clone());
        prop_assert!(ab.windows(2).all(|w| w[0].at <= w[1].at));
        let back = history::decode(&history::encode(&ab)).unwrap();
        prop_assert_eq!(back, ab);
    }

    #[test]
    fn month_is_a_name(at in -10_000_000_000i64..10_000_000_000) {
        let m = history::month(at);
        prop_assert!(commonty_music_core::names::ok_month(&m), "{}", m);
    }

    /// The text helpers take any input.
    #[test]
    fn text_never_panics(s in ".{0,200}") {
        let _ = commonty_music_core::text::plain(&s);
        let _ = commonty_music_core::text::bare_title(&s);
        let _ = commonty_music_core::lyrics::parse_lrc(&s);
        let _ = commonty_music_core::text::base64(&s);
        let _ = commonty_music_core::text::likeness(&s, "abc");
    }
}

fn plays() -> impl Strategy<Value = Vec<Play>> {
    proptest::collection::vec((0i64..1000, "[ab]", "[xyz]", 0u32..400, "[pq]"), 0..20).prop_map(|v| {
        v.into_iter().map(|(at, s, id, secs, d)| Play { at, track: TrackRef::new(&s, &id), secs, device: d }).collect()
    })
}

/// T3: no library name is a personal one, and every personal name is.
#[test]
fn personal_and_library_names_never_meet() {
    let lib = [Lib::track("t1"), Lib::lyrics("t1"), Lib::art("a1"), Lib::original(&"ab".repeat(16)), Lib::small(&"cd".repeat(16))];
    for n in lib.into_iter().flatten().chain([Lib::settings()]) {
        assert!(!n.as_str().starts_with(PERSONAL_PREFIX), "{}", n.as_str());
    }
    let mine = [Personal::playlist("p1"), Personal::marks("me"), Personal::history("dev", "2026-01")];
    for n in mine.into_iter().flatten().chain([Personal::podcasts(), Personal::stations(), Personal::settings(), Personal::queue()]) {
        assert!(n.as_str().starts_with(PERSONAL_PREFIX));
        assert!(Lib::parse(n.as_str()).is_none());
    }
}

fn track(id: &str, tags: Tags, len: u64, added: i64) -> Track {
    Track {
        id: id.into(),
        original: "ab".repeat(16),
        size: 1,
        container: Container::Flac,
        codec: Codec::Flac,
        rate: 44_100,
        channels: 2,
        depth: Some(16),
        length_ms: Some(len),
        bitrate: None,
        delay: 0,
        padding: 0,
        read: tags,
        edited: Tags::default(),
        small: None,
        art: Some(format!("art-{id}")),
        lyrics: false,
        loud: None,
        added,
    }
}

fn t(title: &str, artist: &str, album: Option<&str>, n: Option<u16>) -> Tags {
    Tags { title: Some(title.into()), artists: vec![artist.into()], album: album.map(Into::into), track: n, ..Default::default() }
}

#[test]
fn albums_group_and_order() {
    let a = track("a", t("Two", "The Band", Some("Record"), Some(2)), 100_000, 1);
    let b = track("b", t("One", "the band", Some("RECORD"), Some(1)), 200_000, 2);
    let mut c = track("c", t("Hit", "Someone", Some("Hits"), None), 50_000, 3);
    c.read.compilation = true;
    let loose = track("d", t("Demo", "The Band", None, None), 10_000, 4);
    let g = group::group([&a, &b, &c, &loose]);
    assert_eq!(g.albums.len(), 2);
    let rec = g.albums.values().find(|x| x.title == "Record").unwrap();
    assert_eq!(rec.tracks, vec!["b", "a"]);
    assert_eq!(rec.length_ms, 300_000);
    assert_eq!(rec.art.as_deref(), Some("art-b"));
    let hits = g.albums.values().find(|x| x.title == "Hits").unwrap();
    assert_eq!(hits.artist, group::VARIOUS);
    assert_eq!(g.loose, vec!["d"]);
    let band = g.artists.get("n:the band").unwrap();
    assert_eq!(band.tracks, vec!["a", "b", "d"]);
    // a MusicBrainz release keeps an album together whatever its name says
    let mut x = track("x", t("A", "Z", Some("Name one"), Some(1)), 1, 1);
    let mut y = track("y", t("B", "Z", Some("Name two"), Some(2)), 1, 1);
    x.read.mb_release = Some("11111111-2222-3333-4444-555555555555".into());
    y.read.mb_release = x.read.mb_release.clone();
    assert_eq!(group::group([&x, &y]).albums.len(), 1);
    assert_eq!(group::sort_name("The Beatles"), "beatles");
}

#[test]
fn edits_win_over_tags() {
    let mut a = track("a", t("Wrong", "Who", Some("Al"), Some(1)), 1, 1);
    a.edited.title = Some("Right".into());
    assert_eq!(a.tags().title.as_deref(), Some("Right"));
    assert_eq!(a.tags().artists, vec!["Who"]);
}

#[test]
fn small_copies_wanted() {
    let mut a = track("a", Tags::default(), 1, 1);
    assert!(a.wants_small());
    a.codec = Codec::Mp3;
    a.bitrate = Some(320);
    assert!(a.wants_small());
    a.bitrate = Some(128);
    assert!(!a.wants_small());
    a.bitrate = None;
    assert!(!a.wants_small());
}

#[test]
fn recent_most_and_recap() {
    let r = |id: &str| TrackRef::new("me", id);
    let p = |at: i64, id: &str| Play { at, track: r(id), secs: 200, device: "d".into() };
    let plays = vec![p(10, "a"), p(20, "b"), p(30, "a"), p(40, "c"), p(50, "a"), p(60, "b")];
    assert_eq!(history::recent(&plays, 2), vec![r("b"), r("a")]);
    assert_eq!(history::most_played(&plays, 0, 100, 2), vec![(r("a"), 3), (r("b"), 2)]);
    let a = track("a", Tags { genres: vec!["Jazz".into()], ..t("A", "X", Some("Al"), Some(1)) }, 1, 1);
    let b = track("b", Tags { genres: vec!["Jazz".into()], ..t("B", "Y", Some("Al2"), Some(1)) }, 1, 1);
    let c = track("c", t("C", "X", Some("Al"), Some(2)), 1, 1);
    let lib: std::collections::HashMap<TrackRef, &Track> = [(r("a"), &a), (r("b"), &b), (r("c"), &c)].into();
    let rc = history::recap(&plays, 1970, &lib);
    assert_eq!((rc.plays, rc.minutes, rc.days), (6, 20, 1));
    assert_eq!(rc.artists[0], ("X".to_string(), 4));
    assert_eq!(rc.genres[0], ("Jazz".to_string(), 5));
    // c shares an artist with a; b shares a genre and is played next to it
    let like = history::more_like(&r("a"), &plays, &lib, 5);
    assert_eq!(like.len(), 2);
    assert!(!like.contains(&r("a")));
}
