//! What Photos lets into a recovery contact's space, asked as the keeping of
//! the space asks it: the app's own library, through the one function that decides.
use crate::prelude::*;
use crate::e2e_filing::jpeg;
use crate::photos::{library_of, Store};
use commonty_accounts_contacts::decide::{decide, Decided, Files, Switches};
use commonty_accounts_contacts::facts::{Facts, SCREEN, WHOLE};
use commonty_app_device::device::Device;
use commonty_app_device::hooks;
use commonty_photos_store::Blobs;
use commonty_storage::shared::SharedFile;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::Read;

struct Own<'a>(&'a Device);
impl Files for Own<'_> {
    fn shared(&mut self, path: &str) -> Result<SharedFile, String> {
        self.0.with_client_mut(|c| c.shared_file(path).map_err(|e| e.to_string()))
    }
}

fn decided(d: &Device) -> Result<Decided, String> {
    let app = hooks::contact_app(d, "photos").unwrap();
    // what it has to make, as the keeping of the space asks for it first
    assert!(!app.prepare()?, "time enough for all of it");
    commonty_app_device::testing::until_whole(d);
    let app = hooks::contact_app(d, "photos").unwrap();
    // it looks with no client held; then nothing it says waits for one
    app.things()?;
    let owner = d.with_client(|c| Ok(c.owner())).unwrap();
    decide(&Switches { account: true, apps: BTreeSet::from(["photos".into()]) }, &owner, app.as_ref(), &mut Own(d))
}
fn inside(d: &Device) -> Vec<String> {
    let mut all: Vec<String> = decided(d).unwrap().inside.values().map(|a| Facts::read(a.facts()).title).collect();
    all.sort();
    all
}

#[test]
fn what_is_hidden_in_trash_or_in_an_album_kept_back_is_out() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, _slow) = commonty_app_device::testing::with_slow_box(tmp.path());
    let t = 1_798_135_325;
    let names = ["a.jpg", "b.jpg", "c.jpg", "d.jpg"];
    let added = d.photos_add(names.iter().zip(1u8..).map(|(n, i)| (n.to_string(), jpeg(i * 50), t + i64::from(i))).collect()).unwrap();
    let ids: Vec<Value> = added.as_array().unwrap().iter().map(|a| a["id"].clone()).collect();
    commonty_app_device::testing::until_whole(&d);
    assert_eq!(inside(&d), names);

    // what a contact reads of one is the file as it was added, and its picture
    let all = decided(&d).unwrap();
    let a = all.inside.values().find(|x| Facts::read(x.facts()).title == "a.jpg").unwrap();
    assert_eq!(Facts::read(a.facts()).at, Some(t + 1));
    assert_eq!(a.files().iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), [WHOLE, SCREEN]);
    let lib = library_of(&d).unwrap().read();
    let id: [u8; 32] = hex::decode(ids[0].as_str().unwrap()).unwrap().try_into().unwrap();
    let kept = Store(&d).get(&lib.original_at(&id, true).unwrap()).unwrap();
    let mut back = vec![];
    hooks::contact_copy("photos", Box::new(std::io::Cursor::new(kept.clone()))).unwrap().read_to_end(&mut back).unwrap();
    assert!(kept != back && back == jpeg(50));

    let ask = |v: Value| d.photos(&v).unwrap();
    ask(json!({ "do": "hide", "id": ids[1], "on": true }));
    assert_eq!(inside(&d), ["a.jpg", "c.jpg", "d.jpg"]);
    // open or not
    d.photos_open_hidden(&Some(zeroize::Zeroizing::new("654321".into()))).unwrap();
    assert_eq!(inside(&d), ["a.jpg", "c.jpg", "d.jpg"]);
    ask(json!({ "do": "trash", "id": ids[2] }));
    assert_eq!(inside(&d), ["a.jpg", "d.jpg"]);
    ask(json!({ "do": "restore", "id": ids[2] }));
    assert_eq!(inside(&d), ["a.jpg", "c.jpg", "d.jpg"]);

    // an album kept back, though one of it is in another album too
    let (x, y) = ("1".repeat(32), "2".repeat(32));
    for album in [&x, &y] {
        ask(json!({ "do": "albumNew", "album": album, "name": "Album" }));
        ask(json!({ "do": "albumAdd", "album": album, "ids": [ids[0], ids[2]] }));
    }
    assert_eq!(ask(json!({ "do": "albumKeepBack", "album": x })), json!({ "on": false }));
    assert_eq!(ask(json!({ "do": "albumKeepBack", "album": x, "on": true })), json!({ "on": true }));
    assert_eq!(inside(&d), ["d.jpg"]);
    // one put in it later goes out with the rest
    ask(json!({ "do": "albumAdd", "album": x, "ids": [ids[3]] }));
    assert_eq!(inside(&d), Vec::<String>::new());
    // what leaves it stays kept back, until the person says otherwise
    assert_eq!(ask(json!({ "do": "albumRemove", "album": x, "ids": [ids[2], ids[3]] }))["keptBack"], true);
    assert_eq!(ask(json!({ "do": "albumRemove", "album": y, "ids": [ids[2]] }))["keptBack"], false);
    assert_eq!(inside(&d), Vec::<String>::new());
    for i in [&ids[2], &ids[3]] {
        assert_eq!(ask(json!({ "do": "keepBack", "id": i })), json!({ "on": true }));
        assert_eq!(ask(json!({ "do": "keepBack", "id": i, "on": false })), json!({ "on": false }));
    }
    assert_eq!(inside(&d), ["c.jpg", "d.jpg"]);
    assert!(d.photos(&json!({ "do": "albumKeepBack", "album": "3".repeat(32), "on": true })).is_err());

    // what is in an album kept back doesn't read: nobody knows what is in it
    let was = Store(&d).get(&format!("photos/a/{x}")).unwrap();
    d.save_file(&format!("photos/a/{x}"), b"{").unwrap();
    assert!(decided(&d).is_err());
    d.save_file(&format!("photos/a/{x}"), &was).unwrap();
    assert_eq!(inside(&d), ["c.jpg", "d.jpg"]);

    // the album let in, with what is in it; kept back again, and deleted:
    // its photo stays kept back
    ask(json!({ "do": "albumKeepBack", "album": x, "on": false }));
    assert_eq!(inside(&d), ["a.jpg", "c.jpg", "d.jpg"]);
    ask(json!({ "do": "albumKeepBack", "album": x, "on": true }));
    assert_eq!(ask(json!({ "do": "albumDelete", "album": x }))["keptBack"], true);
    assert_eq!(inside(&d), ["c.jpg", "d.jpg"]);

    // an app that knows nothing of this takes one out: it was seen there before
    ask(json!({ "do": "albumKeepBack", "album": y, "on": true }));
    ask(json!({ "do": "albumAdd", "album": y, "ids": [ids[3]] }));
    assert_eq!(inside(&d), ["c.jpg"]);
    let four: [u8; 32] = hex::decode(ids[3].as_str().unwrap()).unwrap().try_into().unwrap();
    library_of(&d).unwrap().write().album(&Store(&d), &y, |l| l.album_remove(&y, &[four])).unwrap();
    assert_eq!(inside(&d), ["c.jpg"]);

    // the record of which albums are kept back doesn't read: nobody knows, so nothing is said
    d.save_file("photos/kept-back", b"{").unwrap();
    assert!(decided(&d).is_err());
}

// another device hid it, and here its record doesn't read: out
#[test]
fn a_photo_whose_record_does_not_read_is_out_and_so_is_its_double() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, _slow) = commonty_app_device::testing::with_slow_box(tmp.path());
    let t = 1_798_135_325;
    let added = d.photos_add(vec![("a.jpg".into(), jpeg(50), t), ("b.jpg".into(), jpeg(100), t), ("again.jpg".into(), jpeg(100), t + 9)]).unwrap();
    commonty_app_device::testing::until_whole(&d);
    let ids: Vec<Value> = added.as_array().unwrap().iter().map(|a| a["id"].clone()).collect();
    assert_eq!(inside(&d), ["a.jpg", "b.jpg"], "the same picture twice is one thing");
    d.photos(&json!({ "do": "hide", "id": ids[2], "on": true })).unwrap();
    assert_eq!(inside(&d), ["a.jpg"], "one of two the same is hidden");
    d.save_file(&format!("photos/e/{}", ids[0].as_str().unwrap()), b"{").unwrap();
    assert_eq!(inside(&d), Vec::<String>::new());
}

// a contact gets what the person would show: what was cropped away or covered
// is in nothing that goes in, unless they let originals in
#[test]
fn an_edited_photo_goes_in_as_it_shows_and_its_original_only_when_let_in() {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, _slow) = commonty_app_device::testing::with_slow_box(tmp.path());
    let t = 1_798_135_325;
    // the second is the same picture as the first, added again
    let added = d.photos_add(vec![("a.jpg".into(), jpeg(50), t), ("again.jpg".into(), jpeg(50), t + 9), ("b.jpg".into(), jpeg(100), t)]).unwrap();
    let ids: Vec<Value> = added.as_array().unwrap().iter().map(|a| a["id"].clone()).collect();
    commonty_app_device::testing::until_whole(&d);
    assert_eq!(inside(&d), ["a.jpg", "b.jpg"]);
    let ask = |v: Value| d.photos(&v).unwrap();
    let drawn = || Store(&d).list("photos/contact/").unwrap().into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    let shows = |file: &str| {
        let mut back = vec![];
        hooks::contact_copy("photos", Box::new(std::io::Cursor::new(Store(&d).get(file).unwrap()))).unwrap().read_to_end(&mut back).unwrap();
        image::load_from_memory(&back).unwrap().into_rgb8().dimensions()
    };

    // edited, and not drawn yet: nothing of it
    let half = json!({ "crop": { "x": 0.0, "y": 0.0, "w": 0.5, "h": 1.0 } });
    ask(json!({ "do": "edit", "id": ids[0], "recipe": half }));
    let app = hooks::contact_app(&d, "photos").unwrap();
    let said: Vec<String> = app.things().unwrap().into_iter().filter(|t| app.thing(t).is_ok()).collect();
    assert_eq!(said.len(), 1, "b alone");

    let all = decided(&d).unwrap();
    assert_eq!(inside(&d), ["a-edited.jpg", "b.jpg"]);
    let a = all.inside.values().find(|x| Facts::read(x.facts()).title == "a-edited.jpg").unwrap();
    assert_eq!(a.files().iter().map(|f| f.0.as_str()).collect::<Vec<_>>(), [WHOLE], "the small picture of it is as it was taken");
    let first = drawn();
    assert_eq!(first.len(), 1);
    assert_eq!(shows(&first[0]), (160, 240));

    // covered since: another picture under another name, and the older is gone
    let covered = json!({ "crop": half["crop"], "markup": [{ "kind": "blur", "rect": { "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5 }, "size": 0.1 }] });
    ask(json!({ "do": "edit", "id": ids[0], "recipe": covered, "over": half }));
    let now = decided(&d).unwrap();
    assert!(all.inside.keys().filter(|k| now.inside.contains_key(*k)).count() == 1 && now.inside.len() == 2);
    assert!(drawn().len() == 1 && drawn() != first);

    // the originals, when the person says so
    assert_eq!(ask(json!({ "do": "contactOriginals" })), json!({ "on": false }));
    ask(json!({ "do": "contactOriginals", "on": true }));
    assert_eq!(inside(&d), ["a-edited.jpg", "a.jpg", "b.jpg"]);
    ask(json!({ "do": "contactOriginals", "on": false }));
    assert_eq!(inside(&d), ["a-edited.jpg", "b.jpg"]);

    // which edits it has doesn't read: nobody knows what it shows
    let record = format!("photos/marks/{}", ids[0].as_str().unwrap());
    let was = Store(&d).get(&record).unwrap();
    d.save_file(&record, b"{").unwrap();
    assert_eq!(inside(&d), ["b.jpg"]);
    d.save_file(&record, &was).unwrap();
    assert_eq!(inside(&d), ["a-edited.jpg", "b.jpg"]);

    // as it was taken again: itself, and no picture of it is left
    ask(json!({ "do": "edit", "id": ids[0], "recipe": null, "over": covered }));
    assert_eq!(inside(&d), ["a.jpg", "b.jpg"]);
    assert!(drawn().is_empty());
    // no contact any more: nothing that was made for one stays
    ask(json!({ "do": "edit", "id": ids[0], "recipe": half }));
    assert_eq!(inside(&d).len() + drawn().len(), 3);
    hooks::contact_app(&d, "photos").unwrap().nobody().unwrap();
    assert!(drawn().is_empty());
}
