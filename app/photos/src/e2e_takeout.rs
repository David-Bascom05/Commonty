//! Google's export brought in from its parts as they were downloaded, on a
//! device: what is in the library, its albums and its timeline after
use crate::prelude::*;
use commonty_app_device::{device::Device, testing::{alone, PIN}};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

const G: &str = "Takeout/Google Photos";

fn pack(to: &Path, files: &[(String, Vec<u8>)]) {
    let mut z = zip::ZipWriter::new(std::fs::File::create(to).unwrap());
    for (name, bytes) in files {
        z.start_file(name.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
}
fn part(d: &Path, n: u32) -> PathBuf { d.join(format!("takeout-20260102T030405Z-{n:03}.zip")) }
fn side(title: &str, taken: i64, more: &str) -> Vec<u8> { format!(r#"{{"title":"{title}","photoTakenTime":{{"timestamp":"{taken}"}}{more}}}"#).into_bytes() }

// a video of nothing but its length
pub(crate) fn video(seconds: u32, about: u8) -> Vec<u8> {
    let b = |kind: &[u8; 4], body: &[u8]| [&(body.len() as u32 + 8).to_be_bytes()[..], kind, body].concat();
    let mut mvhd = vec![0u8; 100];
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&(seconds * 1000).to_be_bytes());
    [b(b"ftyp", b"isom\0\0\0\0isom"), b(b"moov", &b(b"mvhd", &mvhd)), b(b"mdat", &[about; 64])].concat()
}

fn device(tmp: &Path) -> Device {
    crate::register();
    let d = alone(tmp);
    d.unlock(Some(PIN)).unwrap();
    d.photos(&json!({ "do": "session" })).unwrap();
    d
}
fn import(d: &Device, picked: Vec<PathBuf>) -> Value {
    d.photos_import_clear();
    d.photos_import_picked("takeout", picked);
    d.photos_import_choose(false, true);
    let found = d.photos_import_plan("takeout", None).unwrap();
    d.photos_import_run(found);
    let st = d.photos_import_state();
    assert_eq!((st["running"].as_bool(), st["waiting"].as_u64()), (Some(false), Some(0)), "{st}");
    sums(&st["outcome"]);
    st["outcome"].clone()
}
// every file of the export is in the count once
fn sums(o: &Value) {
    let n = |k: &str| o[k].as_u64().unwrap();
    assert_eq!(n("files"), ["came", "already", "copies", "trash", "partner", "failed", "left"].map(n).iter().sum::<u64>(), "{o}");
}
// name -> details, of what the timeline shows
fn shown(d: &Device) -> std::collections::BTreeMap<String, Value> {
    let ask = |v: Value| d.photos(&v).unwrap();
    ask(json!({ "do": "summary" })).as_array().unwrap().iter()
        .flat_map(|m| ask(json!({ "do": "month", "month": m["month"] })).as_array().unwrap().clone())
        .map(|e| ask(json!({ "do": "details", "id": e["id"] }))).map(|i| (i["name"].as_str().unwrap().to_string(), i)).collect()
}
fn names(d: &Device) -> Vec<String> { shown(d).into_keys().collect() }
fn album(d: &Device, name: &str) -> Option<u64> { d.photos(&json!({ "do": "albums" })).unwrap().as_array().unwrap().iter().find(|a| a["name"] == name).and_then(|a| a["count"].as_u64()) }

fn first(d: &Path) -> PathBuf {
    let (p, g) = (part(d, 1), |n: &str| format!("{G}/{n}"));
    pack(&p, &[
        (g("Photos from 2023/IMG_1.JPG"), b"one".to_vec()), (g("Trip/IMG_1.JPG"), b"one".to_vec()), (g("Trip/metadata.json"), br#"{"title":"Summer trip"}"#.to_vec()),
        (g("Photos from 2023/IMG_2.HEIC"), b"two".to_vec()), (g("Photos from 2023/IMG_2.MP4"), video(3, 2)), (g("Trip/IMG_2.HEIC"), b"two".to_vec()), (g("Trip/IMG_2.MP4"), video(3, 2)),
        (g("Photos from 2023/IMG_3.JPG"), b"three".to_vec()), (g("Photos from 2023/IMG_3.MP4"), video(40, 3)),
        (g("Trash/IMG_4.JPG"), b"four".to_vec()), (g("Trash/IMG_4.JPG.json"), side("IMG_4.JPG", 4, r#","trashed":true"#)), (g("Locked Folder/IMG_5.JPG"), b"five".to_vec()),
    ]);
    p
}
fn second(d: &Path) -> PathBuf {
    let (p, g) = (part(d, 2), |n: &str| format!("{G}/{n}"));
    pack(&p, &[
        (g("Photos from 2023/IMG_1.JPG.supplemental-metadata.json"), side("IMG_1.JPG", 1_688_501_712, r#","favorited":true,"description":"a day","people":[{"name":"Ana"}]"#)),
        (g("Photos from 2023/IMG_2.HEIC.supplemental-metadata.json"), side("IMG_2.HEIC", 1_688_501_800, "")),
        (g("Photos from 2023/IMG_9.JPG"), b"nine".to_vec()), (g("Photos from 2023/IMG_9.JPG.json"), side("IMG_9.JPG", 1_688_600_000, "")),
    ]);
    p
}

#[test]
fn an_export_comes_in_from_its_parts_each_photo_once() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(tmp.path());
    let (a, b) = (first(src.path()), second(src.path()));
    let said = import(&d, vec![a.clone(), b.clone()]);
    // a Live Photo's video is part of its picture; one of 40 seconds is its own
    assert_eq!(names(&d), ["IMG_1.JPG", "IMG_2.HEIC", "IMG_3.JPG", "IMG_3.MP4", "IMG_9.JPG"]);
    let one = shown(&d)["IMG_1.JPG"].clone();
    assert_eq!((one["taken"].as_i64(), one["caption"].as_str(), one["favourite"].as_bool(), &one["people"]), (Some(1_688_501_712), Some("a day"), Some(true), &json!(["Ana"])));
    assert_eq!(album(&d, "Summer trip"), Some(2));
    assert_eq!((said["came"].as_u64(), said["trash"].as_u64(), said["albums"].as_u64(), &said["missing"]), (Some(7), Some(1), Some(1), &json!([])), "{said}");
    // the same again, in any order, and from the folder they are in: nothing twice
    for picked in [vec![b, a], vec![src.path().to_path_buf()]] {
        let said = import(&d, picked);
        assert_eq!((said["came"].as_u64(), said["already"].as_u64()), (Some(0), Some(7)), "{said}");
        assert_eq!((names(&d).len(), album(&d, "Summer trip")), (5, Some(2)));
    }
}

#[test]
fn a_moving_half_is_hidden_and_in_trash_with_its_picture() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(tmp.path());
    import(&d, vec![first(src.path())]);
    let id = shown(&d)["IMG_2.HEIC"]["id"].clone();
    let count = |view: &str| d.photos(&json!({ "do": "open", "view": view })).map(|o| o.to_string().matches("IMG_2").count());
    for (to, back) in [(json!({ "do": "hide", "id": id, "on": true }), json!({ "do": "hide", "id": id, "on": false })), (json!({ "do": "trash", "id": id }), json!({ "do": "restore", "id": id }))] {
        d.photos(&to).unwrap();
        assert_eq!(names(&d), ["IMG_1.JPG", "IMG_3.JPG", "IMG_3.MP4"], "{to}: {:?}", count("trash"));
        // (what is hidden is found only with Hidden open)
        d.photos_open_hidden(&Some(zeroize::Zeroizing::new(PIN.into()))).unwrap();
        d.photos(&back).unwrap();
        d.photos_close_hidden().unwrap();
        assert_eq!(names(&d), ["IMG_1.JPG", "IMG_2.HEIC", "IMG_3.JPG", "IMG_3.MP4"]);
    }
    d.photos(&json!({ "do": "trash", "id": id })).unwrap();
    d.photos(&json!({ "do": "emptyTrash" })).unwrap();
    assert_eq!(names(&d), ["IMG_1.JPG", "IMG_3.JPG", "IMG_3.MP4"], "its video did not stay behind alone");
}

#[test]
fn trying_again_takes_the_part_that_was_missing_and_nothing_a_person_took_away() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(tmp.path());
    first(src.path());
    let third = part(src.path(), 3);
    pack(&third, &[(format!("{G}/Photos from 2023/IMG_7.JPG"), b"seven".to_vec())]);
    let said = import(&d, vec![src.path().to_path_buf()]);
    assert_eq!(said["missing"], json!(["takeout-20260102T030405Z-002.zip"]));
    assert_eq!(said["again"], true);
    // since then: one captioned here, one put in Trash
    let now = shown(&d);
    d.photos(&json!({ "do": "caption", "id": now["IMG_1.JPG"]["id"], "text": "mine" })).unwrap();
    d.photos(&json!({ "do": "trash", "id": now["IMG_7.JPG"]["id"] })).unwrap();
    second(src.path());
    let found = d.photos_import_again().unwrap();
    d.photos_import_run(found);
    let said = d.photos_import_state()["outcome"].clone();
    sums(&said);
    assert_eq!((&said["missing"], said["failed"].as_u64()), (&json!([]), Some(0)), "{said}");
    let now = shown(&d);
    assert_eq!(now.keys().map(String::as_str).collect::<Vec<_>>(), ["IMG_1.JPG", "IMG_2.HEIC", "IMG_3.JPG", "IMG_3.MP4", "IMG_9.JPG"]);
    // what had not come with it is there now, and what a person wrote stays
    assert_eq!((now["IMG_1.JPG"]["taken"].as_i64(), now["IMG_1.JPG"]["caption"].as_str(), &now["IMG_1.JPG"]["people"]), (Some(1_688_501_712), Some("mine"), &json!(["Ana"])));
    assert_eq!(now["IMG_2.HEIC"]["taken"], 1_688_501_800);
}

#[test]
fn a_photo_here_from_elsewhere_is_not_doubled_and_learns_what_google_knew() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(tmp.path());
    let added = d.photos_add(vec![("phone.jpg".into(), b"one".to_vec(), 1_688_501_000)]).unwrap();
    import(&d, vec![first(src.path()), second(src.path())]);
    let now = shown(&d);
    assert!(!now.contains_key("IMG_1.JPG"));
    let it = &now["phone.jpg"];
    assert_eq!((&it["id"], it["caption"].as_str(), it["favourite"].as_bool(), it["taken"].as_i64()), (&added[0]["id"], Some("a day"), Some(true), Some(1_688_501_000)));
    assert_eq!(album(&d, "Summer trip"), Some(2));
}

#[test]
fn a_part_whose_disk_is_away_is_waited_for() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(tmp.path());
    let p = first(src.path());
    d.photos_import_picked("takeout", vec![p.clone()]);
    let found = d.photos_import_plan("takeout", None).unwrap();
    let aside = src.path().join("aside");
    std::fs::rename(&p, &aside).unwrap();
    d.photos_import_run(found);
    let st = d.photos_import_state();
    assert_eq!((st["waiting"].as_u64(), st["failed"].as_u64()), (Some(6), Some(0)), "{st}");
    assert!(st["stage"].as_str().unwrap().contains("-001.zip"));
    d.lock(commonty_app_core::lock::Why::Asked);
    std::fs::rename(&aside, &p).unwrap();
    d.unlock(Some(PIN)).unwrap();
    d.photos_resume();
    assert_eq!(names(&d).len(), 4);
    sums(&d.photos_import_state()["outcome"]);
    // stopped for good: what waits is let go, and said
    std::fs::rename(second(src.path()), &aside).unwrap();
    std::fs::rename(&aside, part(src.path(), 2)).unwrap();
    d.photos_import_clear();
    d.photos_import_picked("takeout", vec![part(src.path(), 2)]);
    let found = d.photos_import_plan("takeout", None).unwrap();
    std::fs::rename(part(src.path(), 2), &aside).unwrap();
    d.photos_import_run(found);
    d.photos_import_stop().unwrap();
    let st = d.photos_import_state();
    assert_eq!((st["waiting"].as_u64(), st["outcome"]["left"].as_u64()), (Some(0), Some(1)), "{st}");
    sums(&st["outcome"]);
}

#[test]
fn a_damaged_file_is_named_and_the_rest_comes() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(tmp.path());
    let p = part(src.path(), 1);
    // a name alone in its part's list shows where its bytes are
    pack(&p, &[(format!("{G}/Photos from 2023/good.jpg"), b"good".to_vec()), (format!("{G}/Photos from 2023/hit.jpg"), (0..4000u32).map(|i| (i * i / 7) as u8).collect())]);
    let mut b = std::fs::read(&p).unwrap();
    let at = b.windows(7).position(|w| w == b"hit.jpg").unwrap() + 200;
    b[at] ^= 0x55;
    std::fs::write(&p, &b).unwrap();
    let said = import(&d, vec![p]);
    assert_eq!((said["files"].as_u64(), said["came"].as_u64(), said["failed"].as_u64()), (Some(2), Some(1), Some(1)), "{said}");
    assert_eq!(said["failures"][0][0], "hit.jpg");
    assert_eq!(names(&d), ["good.jpg"]);
}

// a Live Photo whose details are in the second part, where Google says it is locked
fn locked(d: &Path) -> (PathBuf, PathBuf) {
    let (a, b, g) = (part(d, 1), part(d, 2), |n: &str| format!("{G}/Photos from 2023/{n}"));
    pack(&a, &[(g("IMG_1.HEIC"), b"one".to_vec()), (g("IMG_1.MOV"), video(3, 1)), (g("IMG_2.JPG"), b"two".to_vec())]);
    pack(&b, &[(g("IMG_1.HEIC.json"), side("IMG_1.HEIC", 1_688_501_800, r#","inLockedFolder":true"#)), (g("IMG_2.JPG.json"), side("IMG_2.JPG", 1_688_501_900, ""))]);
    (a, b)
}
fn hidden(d: &Device) -> usize {
    d.photos_open_hidden(&Some(zeroize::Zeroizing::new(PIN.into()))).unwrap();
    let n = d.photos(&json!({ "do": "open", "view": "hidden" })).unwrap()["summary"].as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap() as usize).sum();
    d.photos_close_hidden().unwrap();
    n
}

#[test]
fn a_photo_whose_details_come_later_and_say_locked_is_hidden_then() {
    for again in [true, false] {
        let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let d = device(tmp.path());
        let (a, b) = locked(src.path());
        let aside = src.path().join("aside");
        std::fs::rename(&b, &aside).unwrap();
        let said = import(&d, vec![src.path().to_path_buf()]);
        // two photos and a moving half, with no details yet: it is said
        assert_eq!((said["bare"].as_u64(), names(&d).len()), (Some(3), 2), "{said}");
        std::fs::rename(&aside, &b).unwrap();
        if again { let found = d.photos_import_again().unwrap(); d.photos_import_run(found); } else { import(&d, vec![a, b]); }
        assert_eq!((names(&d), hidden(&d)), (vec!["IMG_2.JPG".to_string()], 1));
        let o = d.photos_import_state()["outcome"].clone();
        assert_eq!(o["lockedShown"].as_u64(), Some(0), "{o}");
        // its moving half with it, in nothing that is read while Hidden is locked
        let lib = crate::photos::library_of(&d).unwrap();
        assert_eq!(lib.read().library().items.values().filter(|i| i.hidden).count(), 2);
    }
}

#[test]
fn what_a_person_shows_or_had_already_stays_shown_and_is_counted() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(tmp.path());
    let (a, b) = locked(src.path());
    import(&d, vec![a.clone(), b.clone()]);
    assert_eq!((names(&d).len(), hidden(&d)), (1, 1));
    // unhidden by the person, and imported again
    let lib = crate::photos::library_of(&d).unwrap();
    let id = lib.read().library().items.values().find(|i| i.name == "IMG_1.HEIC").map(|i| hex::encode(i.id)).unwrap();
    d.photos_open_hidden(&Some(zeroize::Zeroizing::new(PIN.into()))).unwrap();
    d.photos(&json!({ "do": "hide", "id": id, "on": false })).unwrap();
    d.photos_close_hidden().unwrap();
    let said = import(&d, vec![a.clone(), b.clone()]);
    assert_eq!((names(&d).len(), hidden(&d), said["lockedShown"].as_u64()), (2, 0, Some(1)), "{said}");
    // one that was here from elsewhere
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    d.photos_add(vec![("phone.heic".into(), b"one".to_vec(), 1_688_501_000)]).unwrap();
    let said = import(&d, vec![a.clone(), b.clone()]);
    assert_eq!((names(&d), said["lockedShown"].as_u64()), (vec!["IMG_2.JPG".to_string(), "phone.heic".to_string()], Some(1)), "{said}");
    // one that came bare, and that the person starred since
    let tmp = tempfile::tempdir().unwrap();
    let d = device(tmp.path());
    import(&d, vec![a.clone()]);
    d.photos(&json!({ "do": "favourite", "id": shown(&d)["IMG_1.HEIC"]["id"], "on": true })).unwrap();
    let said = import(&d, vec![a, b]);
    assert_eq!((names(&d).len(), said["lockedShown"].as_u64()), (2, Some(1)), "{said}");
}

#[test]
fn an_edited_copy_says_which_photo_it_was_made_from_in_either_order() {
    for (one, two) in [("IMG_1.JPG", "IMG_1-edited.JPG"), ("IMG_1-edited.JPG", "IMG_1.JPG")] {
        for elsewhere in [false, true] {
            let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let d = device(tmp.path());
            if elsewhere { d.photos_add(vec![("phone.jpg".into(), b"IMG_1.JPG".to_vec(), 1_688_501_000)]).unwrap(); }
            let (a, b, g) = (part(src.path(), 1), part(src.path(), 2), |n: &str| format!("{G}/Photos from 2023/{n}"));
            pack(&a, &[(g(one), one.into()), (g("IMG_1.JPG.json"), side("IMG_1.JPG", 1_688_501_800, ""))]);
            pack(&b, &[(g(two), two.into())]);
            // the other of the two comes later
            import(&d, vec![a]);
            for _ in 0..2 {
                import(&d, vec![src.path().to_path_buf()]);
                let lib = crate::photos::library_of(&d).unwrap();
                let all: Vec<_> = lib.read().library().items.values().cloned().collect();
                let (copies, rest): (Vec<_>, Vec<_>) = all.iter().partition(|i| i.name == "IMG_1-edited.JPG");
                assert_eq!((copies.len(), rest.len()), (1, 1), "{one} first");
                assert_eq!((copies[0].facts().copy_of, rest[0].facts().copy_of), (Some(rest[0].id), None), "{one} first, {elsewhere}");
            }
            // both are photos of their own: nothing is out of sight
            assert_eq!(names(&d).len(), 2);
        }
    }
}

#[test]
fn a_video_that_came_before_its_picture_goes_with_it_then() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(tmp.path());
    let (a, b, g) = (part(src.path(), 1), part(src.path(), 2), |n: &str| format!("{G}/Photos from 2023/{n}"));
    pack(&a, &[(g("IMG_1.MOV"), video(3, 1))]);
    pack(&b, &[(g("IMG_1.HEIC"), b"one".to_vec())]);
    import(&d, vec![a]);
    assert_eq!(names(&d), ["IMG_1.MOV"]);
    import(&d, vec![src.path().to_path_buf()]);
    assert_eq!(names(&d), ["IMG_1.HEIC"]);
}

// when they were taken, as Google said and as the person did
fn item(d: &Device, name: &str) -> commonty_photos_core::library::Item { crate::photos::library_of(d).unwrap().read().library().items.values().find(|i| i.name == name).unwrap().clone() }
fn say(d: &Device, name: &str, change: Value) { assert_eq!(d.photos(&json!({ "do": "datesSet", "ids": [hex::encode(item(d, name).id)], "change": change })).unwrap()["done"], 1); }

#[test]
fn a_date_is_the_files_own_only_where_neither_google_nor_the_file_says_one() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(tmp.path());
    import(&d, vec![first(src.path()), second(src.path())]);
    let (one, three) = (item(&d, "IMG_1.JPG"), item(&d, "IMG_3.JPG"));
    assert_eq!((one.taken, one.dates().file_only, one.facts().people), (1_688_501_712, false, vec!["Ana".to_string()]));
    assert!(three.dates().file_only && three.facts().import.is_some(), "its facts are there beside it");
}

#[test]
fn what_a_person_said_of_date_and_place_stays_over_an_import_and_counts_as_their_change() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(tmp.path());
    // its details have not come yet
    let (a, b) = (first(src.path()), second(src.path()));
    import(&d, vec![a.clone()]);
    for n in ["IMG_1.JPG", "IMG_2.HEIC"] { let i = item(&d, n); assert!(i.untouched() && i.dates().file_only, "{n}"); }
    say(&d, "IMG_1.JPG", json!({ "date": "June 1968" }));
    say(&d, "IMG_2.HEIC", json!({ "place": { "lat": 47.5, "lon": 13.6 } }));
    for n in ["IMG_1.JPG", "IMG_2.HEIC"] { assert!(!item(&d, n).untouched(), "{n}"); }
    // they come, and the same again
    for _ in 0..2 {
        import(&d, vec![a.clone(), b.clone()]);
        let (one, two) = (item(&d, "IMG_1.JPG"), item(&d, "IMG_2.HEIC"));
        assert_eq!((commonty_photos_core::dates::words(&commonty_photos_core::dates::date(&one)), one.facts().people, one.dates().file_only), ("June 1968".into(), vec!["Ana".to_string()], false));
        assert_eq!((two.taken, two.place.as_ref().map(|p| p.lat)), (1_688_501_800, Some(47.5)));
        for i in [&one, &two] { assert!(!i.untouched(), "{}", i.name); }
    }
    // back to the source's date is back to Google's
    say(&d, "IMG_1.JPG", json!({ "fileDate": true }));
    assert_eq!(item(&d, "IMG_1.JPG").taken, 1_688_501_712);
    assert!(!item(&d, "IMG_1.JPG").untouched());
}
