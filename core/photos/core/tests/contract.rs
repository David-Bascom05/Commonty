//! What Photos' rules promise the store, the codecs and the app: a kept
//! original rebuilds byte for byte or errs, fingerprints are per account,
//! the timeline's index and packs read back as written and refuse damage,
//! and the library never loses or merges an entry by itself.
use commonty_photos_core::fingerprint;
use commonty_photos_core::index::{self, Entry, Media};
use commonty_photos_core::kept::{self, Codec, Kind, STORED};
use commonty_photos_core::library::{Item, Keep, Library, View, DAY};
use commonty_photos_core::pack::{self, Size};
use commonty_photos_core::recipe::{Rect, Recipe};

// a PNG-kind codec that drops trailing zeros and puts them back
struct Zeros;
impl Codec for Zeros {
    fn id(&self) -> u8 { 7 }
    fn kind(&self) -> Kind { Kind::Png }
    fn shrink(&self, o: &[u8]) -> Option<Vec<u8>> {
        let n = o.iter().rev().take_while(|b| **b == 0).count();
        (n > 0).then(|| [&o[..o.len() - n], &(n as u32).to_be_bytes()[..]].concat())
    }
    fn restore(&self, s: &[u8]) -> Result<Vec<u8>, String> {
        let (body, n) = s.split_at(s.len().checked_sub(4).ok_or("short")?);
        let mut v = body.to_vec();
        v.resize(v.len() + u32::from_be_bytes(n.try_into().unwrap()) as usize, 0);
        Ok(v)
    }
}

fn png() -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\nIHDR".to_vec();
    v.resize(600, 0);
    v
}

fn item(i: u8, taken: i64) -> Item {
    Item {
        id: [i; 32], fp: [i; 32], content: fingerprint::text(&[i; 32]), taken, offset_minutes: 0, bytes: 10, width: 4, height: 3,
        media: 0, duration_ms: 0, name: format!("IMG_{i}.JPG"), kind: "jpeg".into(), camera: None, place: None, caption: None,
        screenshot: false, favourite: false, hidden: false, trashed: None, edits: None, from: None, changed: 0, dated: false, other: Default::default(),
    }
}

#[test]
fn a_kept_original_rebuilds_byte_for_byte_whether_shrunk_or_stored() {
    let original = png();
    let small = kept::keep(&original, &[&Zeros]);
    assert_eq!(kept::head(&small).unwrap(), (7, original.len() as u64));
    assert_eq!(kept::restore(&small, &[&Zeros]).unwrap(), original);
    let plain = kept::keep(&original, &[]);
    assert_eq!(kept::head(&plain).unwrap().0, STORED);
    assert_eq!(kept::restore(&plain, &[]).unwrap(), original);
    // a header written ahead of streamed bytes is the same header keep writes
    let hash = *blake3::hash(&original).as_bytes();
    assert_eq!(kept::stored_head(original.len() as u64, &hash), plain[..kept::HEAD]);
}

#[test]
fn a_damaged_or_unknown_kept_form_is_an_error_never_a_near_copy() {
    let mut k = kept::keep(&png(), &[&Zeros]);
    assert!(kept::restore(&k, &[]).is_err(), "a device without the codec says so");
    let last = k.len() - 1;
    k[last] ^= 1;
    assert!(kept::restore(&k, &[&Zeros]).is_err());
    assert!(kept::restore(b"", &[]).is_err());
    assert!(kept::head(b"CPK1").is_err());
}

#[test]
fn fingerprints_are_per_account_and_the_same_read_in_parts() {
    let (a, b) = (fingerprint::key(&[1; 32]), fingerprint::key(&[2; 32]));
    let photo = b"one photo";
    assert_ne!(fingerprint::of(&a, photo), fingerprint::of(&b, photo));
    let mut h = fingerprint::Hasher::new(&a);
    h.update(&photo[..3]);
    h.update(&photo[3..]);
    assert_eq!(h.finish(), fingerprint::of(&a, photo));
    let text = fingerprint::text(&h.finish());
    assert_eq!(fingerprint::parse(&text), Some(h.finish()));
    assert_eq!(fingerprint::parse(&text.to_uppercase()), None);
    assert_eq!(fingerprint::parse(&text[1..]), None);
}

#[test]
fn the_timeline_index_reads_back_newest_first_and_refuses_damage() {
    let e = |i: u8, taken: i64| Entry { id: [i; 32], taken, offset_minutes: 0, bytes: 1, width: 2, height: 3, media: Media::Photo, flags: index::FAVOURITE, sure: Default::default(), duration_ms: 0 };
    // 2026-12-01 and 2026-11-15, UTC
    let (dec, nov) = (1_796_083_200, 1_794_700_800);
    let entries = [e(1, nov), e(2, dec), e(3, dec + 60)];
    let (summary, shards) = index::build(&entries);
    let months = index::read_summary(&summary).unwrap();
    assert_eq!(months.iter().map(|m| (m.month, m.count)).collect::<Vec<_>>(), [(202612, 2), (202611, 1)]);
    assert_eq!(shards[0].0, 202612);
    assert_eq!(index::read_shard(&shards[0].1).unwrap(), [e(3, dec + 60), e(2, dec)]);
    let mut cut = shards[0].1.clone();
    cut.pop();
    assert!(index::read_shard(&cut).is_err());
    assert!(index::read_summary(&shards[0].1).is_err(), "a shard is not a summary");
}

#[test]
fn a_month_is_where_the_photo_was_taken_not_utc() {
    // 2026-12-01 00:30 UTC is still November five hours west
    let e = Entry { id: [0; 32], taken: 1_796_085_000, offset_minutes: -300, bytes: 0, width: 0, height: 0, media: Media::Photo, flags: 0, sure: Default::default(), duration_ms: 0 };
    assert_eq!(e.month(), 202611);
    assert_eq!(Entry { offset_minutes: 0, ..e }.month(), 202612);
}

#[test]
fn a_pack_holds_each_picture_at_its_place_and_its_ids_read_from_the_head() {
    let p = pack::build(&[([1; 32], b"abc"), ([2; 32], b"de")]);
    let t = pack::table(&p).unwrap();
    assert_eq!(&p[t[0].1.clone()], b"abc");
    assert_eq!(&p[t[1].1.clone()], b"de");
    let head = &p[..pack::table_len(&p[..8]).unwrap()];
    assert_eq!(pack::ids(head).unwrap(), [[1; 32], [2; 32]]);
    assert!(pack::table(&p[..p.len() - 1]).is_err(), "a cut pack is refused");
    let plan = pack::plan(202612, Size::Grid, &[([1; 32], 3 << 20), ([2; 32], 3 << 20)]);
    assert_eq!(plan.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["photos/packs/g/202612-0", "photos/packs/g/202612-1"]);
}

#[test]
fn an_upload_reuses_stored_bytes_only_when_read_back_identical() {
    let mut lib = Library::default();
    lib.add(item(1, 0)).unwrap();
    let fp = [1; 32];
    assert_eq!(lib.place(&fp, 10, |_| Ok(true)), Keep::Same(fingerprint::text(&fp)));
    // a fingerprint alone, a "no" or an unreadable copy is never enough
    let fresh = format!("{}-1", fingerprint::text(&fp));
    assert_eq!(lib.place(&fp, 10, |_| Ok(false)), Keep::New(fresh.clone()));
    assert_eq!(lib.place(&fp, 10, |_| Err("unreadable".into())), Keep::New(fresh));
    assert_eq!(lib.place(&fp, 11, |_| Ok(true)), Keep::New(format!("{}-1", fingerprint::text(&fp))));
}

#[test]
fn entries_are_never_merged_and_only_trash_ever_leaves() {
    let mut lib = Library::default();
    lib.add(item(1, 0)).unwrap();
    assert!(lib.add(item(1, 5)).is_err(), "an id is taken once");
    lib.add(Item { content: item(1, 0).content, ..item(2, 0) }).unwrap();
    assert_eq!(lib.identical_to(&[1; 32]), [[2; 32]]);
    lib.album_new("a", "Trip", 0).unwrap();
    lib.album_add("a", &[[1; 32], [2; 32]]).unwrap();
    lib.trash(&[1; 32], 100).unwrap();
    assert!(lib.purge(100 + DAY, false).is_empty(), "Trash keeps its days");
    let gone = lib.purge(100 + i64::from(lib.trash_days) * DAY, false);
    assert_eq!(gone.iter().map(|i| i.id).collect::<Vec<_>>(), [[1; 32]]);
    assert_eq!(lib.albums["a"].items, [[2; 32]]);
    // the shared bytes are still referred to by the other entry
    assert!(lib.unreferenced(&[gone[0].content.clone()]).is_empty());
}

#[test]
fn views_show_each_entry_where_it_belongs() {
    let mut lib = Library::default();
    for i in 1..=4 { lib.add(item(i, i64::from(i))).unwrap(); }
    lib.favourite(&[1; 32], true).unwrap();
    lib.hide(&[2; 32], true).unwrap();
    lib.trash(&[3; 32], 0).unwrap();
    let ids = |v| lib.entries(v).iter().map(|e| e.id[0]).collect::<Vec<_>>();
    assert_eq!(ids(View::Timeline), [1, 4]);
    assert_eq!(ids(View::Favourites), [1]);
    assert_eq!(ids(View::Hidden), [2]);
    assert_eq!(ids(View::Trash), [3]);
    assert!(lib.favourite(&[9; 32], true).is_err());
}

#[test]
fn a_bad_recipe_is_refused_and_an_empty_one_is_revert() {
    let mut lib = Library::default();
    lib.add(item(1, 0)).unwrap();
    for bad in [
        Recipe { turns: 4, ..Default::default() },
        Recipe { brightness: f32::NAN, ..Default::default() },
        Recipe { crop: Some(Rect { x: 0.5, y: 0.0, w: 0.6, h: 1.0 }), ..Default::default() },
        Recipe { trim: Some((5, 5)), ..Default::default() },
    ] {
        assert!(lib.edit(&[1; 32], Some(bad)).is_err());
    }
    lib.edit(&[1; 32], Some(Recipe { turns: 1, ..Default::default() })).unwrap();
    assert!(lib.get(&[1; 32]).unwrap().edits.is_some());
    lib.edit(&[1; 32], Some(Recipe::default())).unwrap();
    assert_eq!(lib.get(&[1; 32]).unwrap().edits, None);
}

#[test]
fn a_saved_library_reads_back_the_same() {
    let mut lib = Library::default();
    lib.add(item(1, 42)).unwrap();
    lib.album_new("a", "Trip", 7).unwrap();
    let json = serde_json::to_vec(&lib).unwrap();
    let back: Library = serde_json::from_slice(&json).unwrap();
    assert_eq!(back, lib);
}

// opacity is kept beside the entry (the store's marks.rs), never in it: an
// entry is what every version writes
#[test]
fn an_entry_holds_no_opacity() {
    let mut lib = Library::default();
    lib.items.insert(hex::encode([1; 32]), item(1, 1));
    let recipe = serde_json::from_str(r##"{"markup":[{"kind":"rect","rect":{"x":0.1,"y":0.1,"w":0.3,"h":0.7},"color":"#ff0000","width":0.01,"opacity":0.3}]}"##).unwrap();
    lib.edit(&[1; 32], Some(recipe)).unwrap();
    let stored = serde_json::to_string(lib.get(&[1; 32]).unwrap()).unwrap();
    assert!(stored.contains(r#""kind":"rect""#) && !stored.contains("opacity"), "{stored}");
}

// An edit outlives a version that does not know all of it (photos.md, Adjust)
#[test]
fn an_edit_keeps_what_this_version_does_not_know() {
    use commonty_photos_core::recipe::{Mark, Recipe};
    let text = r##"{"turns":1,"brightness":0.1,"lens":{"k":[0.1234567891234,2.0]},
        "tools":{"exposure":{"v":1,"amount":0.5},"glow":{"v":3,"how":{"far":0.30000000000000004}}},
        "markup":[{"kind":"stamp","at":{"x":0.5,"y":0.25},"set":"cats"},
                  {"kind":"text","at":{"x":0.1,"y":0.2},"text":"hi","color":"#ffffff","size":0.05,"font":"Serif"},
                  {"kind":"rect","rect":{"x":0.1,"y":0.2,"w":0.3,"h":0.4},"color":"#ff0000","width":0.01}]}"##;
    let r: Recipe = serde_json::from_str(text).unwrap();
    r.check().unwrap();
    let out = serde_json::to_value(&r).unwrap();
    assert_eq!(out["lens"], serde_json::json!({ "k": [0.123456789, 2] }));
    assert_eq!(out["tools"]["glow"], serde_json::json!({ "v": 3, "how": { "far": 0.3 } }));
    assert_eq!(out["markup"][0], serde_json::json!({ "kind": "stamp", "at": { "x": 0.5, "y": 0.25 }, "set": "cats" }));
    assert_eq!(out["markup"][1]["font"], "Serif");
    assert!(matches!(r.markup[2], Mark::Rect { .. }));
    let mut newer = r.newer();
    newer.sort();
    assert_eq!(newer, ["glow", "lens", "stamp", "text"]);
    // what is written is read as the same edit, and an entry keeps it too
    let again: Recipe = serde_json::from_str(&out.to_string()).unwrap();
    assert_eq!(again, r);
    assert_eq!(r.clone().solid().solid(), r.solid());
    // the plain edit says and needs nothing of it
    assert!(Recipe::default().newer().is_empty());
    assert!(!serde_json::to_string(&Recipe::default()).unwrap().contains("tools"));
}

#[test]
fn a_tool_is_held_to_its_limits_and_one_not_known_only_to_its_size() {
    use commonty_photos_core::recipe::Recipe;
    let with = |tools: serde_json::Value| serde_json::from_value::<Recipe>(serde_json::json!({ "tools": tools })).unwrap();
    with(serde_json::json!({ "exposure": { "v": 1, "amount": -5 } })).check().unwrap();
    with(serde_json::json!({ "exposure": { "v": 2, "curve": [1] } })).check().unwrap();
    for bad in [serde_json::json!({ "exposure": { "v": 1, "amount": 6 } }), serde_json::json!({ "exposure": { "v": 1 } }), serde_json::json!({ "exposure": { "v": 1, "amount": 1, "more": 1 } }),
        serde_json::json!({ "exposure": { "v": 0, "amount": 1 } }), serde_json::json!({ "A tool": { "v": 1 } }), serde_json::json!({ "glow": { "v": 1, "far": "x".repeat(300 << 10) } })] {
        assert!(with(bad.clone()).check().is_err(), "{}", &bad.to_string()[..60.min(bad.to_string().len())]);
    }
    // a mark of a kind that is known and does not read is refused, as before
    assert!(serde_json::from_str::<Recipe>(r#"{"markup":[{"kind":"pen","width":1}]}"#).is_err());
}

// what hides something and cannot be drawn is never passed over in silence
#[test]
fn what_is_hidden_in_a_newer_way_counts_as_hidden() {
    use commonty_photos_core::recipe::Recipe;
    for (text, uncovers) in [(r#"{"tools":{"cover":{"v":1,"hides":true}}}"#, true), (r#"{"markup":[{"kind":"veil","hides":true}]}"#, true),
        (r#"{"markup":[{"kind":"cover","rect":{"x":0,"y":0,"w":1,"h":1}}]}"#, false), (r#"{"markup":[{"kind":"blur","rect":{"x":0,"y":0,"w":1,"h":1},"size":0.02,"locked":true}]}"#, false),
        (r#"{"markup":[{"kind":"blur","rect":{"x":0,"y":0,"w":1,"h":1},"size":0.02}]}"#, false)] {
        let r: Recipe = serde_json::from_str(text).unwrap();
        r.check().unwrap();
        assert_eq!((r.blurs(), r.uncovers()), (true, uncovers), "{text}");
    }
}

// words, stickers and covers (photos.md, Markup: the spec)
#[test]
fn what_is_put_on_a_photo_is_kept_as_it_came_and_one_that_does_not_read_is_refused() {
    use commonty_photos_core::recipe::{Mark, Recipe};
    let with = |m: serde_json::Value| serde_json::from_value::<Recipe>(serde_json::json!({ "markup": [m] }));
    let words = serde_json::json!({ "id": "a", "kind": "words", "at": { "x": 0.5, "y": 0.4, "turn": 10 }, "text": "Hi", "size": 0.1, "font": "anton", "locked": true });
    let r = with(words.clone()).unwrap();
    r.check().unwrap();
    assert!(matches!(r.markup[0], Mark::Put(_)) && r.newer().is_empty() && !r.blurs() && !r.uncovers());
    assert_eq!(serde_json::to_value(&r).unwrap()["markup"][0], words);
    assert_eq!(r.clone().solid(), r);
    // an ordinary mark held where it is is no newer one
    let held = with(serde_json::json!({ "kind": "rect", "rect": { "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.2 }, "color": "#ff0000", "width": 0.01, "locked": true })).unwrap();
    assert!(held.newer().is_empty() && serde_json::to_value(&held).unwrap()["markup"][0]["locked"] == true);
    // a cover hides, and an entry has it as versions that know none draw it
    let cover = with(serde_json::json!({ "kind": "cover", "rect": { "x": 0.25, "y": 0.5, "w": 0.5, "h": 0.25 } })).unwrap();
    assert!(cover.blurs() && !cover.uncovers());
    let solid = cover.solid();
    assert!(solid.markup.len() == 1 && matches!(solid.markup[0], Mark::Pen { .. } | Mark::Rect { .. }), "{solid:?}");
    assert_eq!(solid, with(serde_json::json!({ "kind": "blur", "rect": { "x": 0.25, "y": 0.5, "w": 0.5, "h": 0.25 }, "size": 0.01 })).unwrap().solid());
    for bad in [serde_json::json!({ "kind": "words", "text": "no place" }), serde_json::json!({ "kind": "cover" }), serde_json::json!({ "kind": "cover", "rect": { "x": 0, "y": 0, "w": 1, "h": 1 }, "color": 3 })] {
        assert!(with(bad.clone()).is_err(), "{bad}");
    }
    for bad in [serde_json::json!({ "kind": "cover", "rect": { "x": 0, "y": 0, "w": 1, "h": 1 }, "color": "red" }), serde_json::json!({ "kind": "cover", "rect": { "x": 0, "y": 0, "w": -1, "h": 1 } }),
        serde_json::json!({ "kind": "words", "at": { "x": 1e9, "y": 0 } }), serde_json::json!({ "kind": "sticker", "at": { "x": 0, "y": 0 }, "of": "x".repeat(20 << 10) })] {
        assert!(with(bad.clone()).is_ok_and(|r| r.check().is_err()), "{}", &bad.to_string()[..60]);
    }
}
