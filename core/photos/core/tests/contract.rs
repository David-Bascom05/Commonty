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
        screenshot: false, favourite: false, hidden: false, trashed: None, edits: None, made: None, from: None, changed: 0, dated: false,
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
    let e = |i: u8, taken: i64| Entry { id: [i; 32], taken, offset_minutes: 0, bytes: 1, width: 2, height: 3, media: Media::Photo, flags: index::FAVOURITE, duration_ms: 0 };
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
    let e = Entry { id: [0; 32], taken: 1_796_085_000, offset_minutes: -300, bytes: 0, width: 0, height: 0, media: Media::Photo, flags: 0, duration_ms: 0 };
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

// an entry with marks seen through, as this version writes it, and the same
// one after v0.14 made it a favourite (its own `joined::entry`)
const WRITTEN: &str = r##"{"id":"0101010101010101010101010101010101010101010101010101010101010101","fp":"0101010101010101010101010101010101010101010101010101010101010101","content":"0101010101010101010101010101010101010101010101010101010101010101","taken":1,"offset_minutes":0,"bytes":10,"width":4,"height":3,"media":0,"duration_ms":0,"name":"IMG_1.JPG","kind":"jpeg","camera":null,"place":null,"caption":null,"screenshot":false,"favourite":false,"hidden":false,"trashed":null,"edits":{"turns":0,"flip":false,"straighten":0.0,"crop":null,"brightness":0.0,"contrast":0.0,"warmth":0.0,"saturation":0.0,"trim":null,"markup":[{"kind":"rect","rect":{"x":0.1,"y":0.1,"w":0.3,"h":0.7},"color":"#ff0000","width":0.01},{"kind":"rect","rect":{"x":0.2,"y":0.1,"w":0.3,"h":0.7},"color":"#ff0000","width":0.01},{"kind":"rect","rect":{"x":0.1,"y":0.1,"w":0.3,"h":0.7},"color":"#ff0000","width":0.01}]},"made":{"turns":0,"flip":false,"straighten":0.0,"crop":null,"brightness":0.0,"contrast":0.0,"warmth":0.0,"saturation":0.0,"trim":null,"markup":[{"kind":"rect","rect":{"x":0.1,"y":0.1,"w":0.3,"h":0.7},"color":"#ff0000","width":0.01,"opacity":0.3},{"kind":"rect","rect":{"x":0.2,"y":0.1,"w":0.3,"h":0.7},"color":"#ff0000","width":0.01},{"kind":"rect","rect":{"x":0.1,"y":0.1,"w":0.3,"h":0.7},"color":"#ff0000","width":0.01,"opacity":0.6}]},"from":null,"changed":0}"##;
const BY_V0_14: &str = r##"{"bytes":10,"camera":null,"caption":null,"changed":1,"content":"0101010101010101010101010101010101010101010101010101010101010101","duration_ms":0,"edits":{"brightness":0.0,"contrast":0.0,"crop":null,"flip":false,"markup":[{"color":"#ff0000","kind":"rect","rect":{"h":0.699999988079071,"w":0.30000001192092896,"x":0.10000000149011612,"y":0.10000000149011612},"width":0.009999999776482582},{"color":"#ff0000","kind":"rect","rect":{"h":0.699999988079071,"w":0.30000001192092896,"x":0.20000000298023224,"y":0.10000000149011612},"width":0.009999999776482582},{"color":"#ff0000","kind":"rect","rect":{"h":0.699999988079071,"w":0.30000001192092896,"x":0.10000000149011612,"y":0.10000000149011612},"width":0.009999999776482582}],"saturation":0.0,"straighten":0.0,"trim":null,"turns":0,"warmth":0.0},"favourite":true,"fp":"0101010101010101010101010101010101010101010101010101010101010101","from":null,"height":3,"hidden":false,"id":"0101010101010101010101010101010101010101010101010101010101010101","kind":"jpeg","made":{"brightness":0.0,"contrast":0.0,"crop":null,"flip":false,"markup":[{"color":"#ff0000","kind":"rect","opacity":0.3,"rect":{"h":0.7,"w":0.3,"x":0.1,"y":0.1},"width":0.01},{"color":"#ff0000","kind":"rect","rect":{"h":0.7,"w":0.3,"x":0.2,"y":0.1},"width":0.01},{"color":"#ff0000","kind":"rect","opacity":0.6,"rect":{"h":0.7,"w":0.3,"x":0.1,"y":0.1},"width":0.01}],"saturation":0.0,"straighten":0.0,"trim":null,"turns":0,"warmth":0.0},"media":0,"name":"IMG_1.JPG","offset_minutes":0,"place":null,"screenshot":false,"taken":1,"trashed":null,"width":4}"##;

#[test]
fn marks_stay_as_solid_as_they_were_when_v0_14_writes_the_entry() {
    use commonty_photos_core::recipe::{Mark, Rect, Recipe};
    let mark = |x, opacity| Mark::Rect { rect: Rect { x, y: 0.1, w: 0.3, h: 0.7 }, color: "#ff0000".into(), width: 0.01, opacity };
    let recipe = Recipe { markup: vec![mark(0.1, Some(0.3)), mark(0.2, None), mark(0.1, Some(0.6))], ..Default::default() };
    let mut lib = Library::default();
    lib.items.insert(hex::encode([1; 32]), item(1, 1));
    lib.edit(&[1; 32], Some(recipe.clone())).unwrap();
    let mine = lib.get(&[1; 32]).unwrap();
    assert_eq!(mine.recipe().unwrap(), recipe);
    assert_eq!(serde_json::to_string(mine).unwrap(), WRITTEN);
    let theirs: commonty_photos_core::library::Item = serde_json::from_str(BY_V0_14).unwrap();
    assert!(theirs.favourite);
    assert_eq!(theirs.recipe().unwrap(), recipe);
    // a mark taken away there and another put in its place: the rest as they were
    // (two alike in one place are told apart by their order alone)
    let mut changed = theirs.clone();
    let marks = &mut changed.edits.as_mut().unwrap().markup;
    marks.remove(0);
    marks.insert(0, mark(0.5, None));
    assert_eq!(changed.recipe().unwrap().markup, [mark(0.5, None), mark(0.2, None), mark(0.1, Some(0.3))]);
    // nothing was saved over them there
    assert_eq!((theirs.earlier(), changed.earlier()), (None, Some(recipe)));
    // reverted: nothing of them is left
    lib.edit(&[1; 32], None).unwrap();
    assert!(!serde_json::to_string(lib.get(&[1; 32]).unwrap()).unwrap().contains("made"));
}
