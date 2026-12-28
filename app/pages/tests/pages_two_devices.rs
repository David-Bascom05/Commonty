// Pages through two real storage clients (the account's own storage over
// in-memory boxes, a second device joined by the first's approval): a page
// written on one device is on the other, which never opened Pages, and what
// cannot be taken is said, not dropped in silence
use commonty_app_device::saves::folder;
use commonty_app_pages::pages::Pages;
use commonty_app_pages::pages_boxes::Boxes;
use commonty_storage::boxes::MemStore;
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

fn rec(i: usize) -> BoxRec {
    BoxRec { place: i as u64 + 1, path: format!("mem:{}", i + 1), region: format!("r{i}"), home: format!("h{i}"), name: format!("b{i}") }
}

fn attach(c: &mut Client, bs: &[Arc<MemStore>]) {
    for (i, b) in bs.iter().enumerate() {
        let r = rec(i);
        c.attach(r.place, &r.region, &r.home, &r.name, b.clone());
    }
}

// a laptop, and a phone the laptop approved: the same account, a device key each
fn two_devices(dir: &Path) -> (Client, Client) {
    let bs: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    let (mut a, _) = Client::init(&dir.join("laptop"), "laptop").unwrap();
    a.clock = Some(1_000_000);
    attach(&mut a, &bs);
    a.sync().unwrap();
    let phone = dir.join("phone");
    let code = request_join(&phone, "phone", bs[0].clone(), &rec(0)).unwrap();
    a.approve(&code.to_lowercase()).unwrap();
    let (mut b, _) = finish_join(&phone, bs[0].clone()).unwrap();
    b.clock = Some(1_000_000);
    attach(&mut b, &bs);
    b.sync().unwrap();
    a.sync().unwrap();
    (a, b)
}

fn run<T>(c: &mut Client, dir: &Path, f: impl FnOnce(&mut Boxes) -> T) -> T {
    let (seal, saves) = (c.device_key().seal_public(), folder(c.dir()));
    let out = f(&mut Boxes { client: c, saves: saves.clone(), dir, seal });
    // core gives storage what waits
    saves.give(c, true);
    out
}

#[test]
fn a_page_written_on_one_device_is_on_another_that_never_opened_pages() {
    let tmp = TempDir::new().unwrap();
    let (mut a, mut b) = two_devices(tmp.path());
    let (da, db) = (tmp.path().join("laptop-pages"), tmp.path().join("phone-pages"));
    let mut pa = Pages::new(a.device_key().public());
    let page = pa.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
    let blk = pa.handle(&json!({ "do": "read", "page": page })).unwrap()["blocks"][0]["id"].as_str().unwrap().to_string();
    for edits in [json!([{ "do": "set_title", "title": "Trip plan" }]), json!([{ "do": "set_text", "block": blk, "text": "tickets" }]), json!([{ "do": "set_text", "block": blk, "text": "tickets, hotel" }])] {
        pa.handle(&json!({ "do": "edit", "page": page, "edits": edits })).unwrap();
        run(&mut a, &da, |o| pa.after_edit(o)).unwrap();
        // locked and unlocked in between: the next unlock's sync writes what was kept
        run(&mut a, &da, |o| pa.push(o)).unwrap();
    }
    a.sync().unwrap();
    // the other device syncs, as at an unlock, and has never opened Pages
    b.sync().unwrap();
    let mut pb = Pages::new(b.device_key().public());
    let taken = run(&mut b, &db, |o| pb.pull(o)).unwrap();
    assert!(taken >= 2, "{taken} objects taken; said: {:?}", pb.problems());
    assert!(pb.problems().is_empty(), "{:?}", pb.problems());
    let open = pb.handle(&json!({ "do": "open" })).unwrap();
    let tree = open["tree"].as_array().unwrap();
    assert_eq!(tree.len(), 1, "{open}");
    assert_eq!(tree[0]["title"], "Trip plan");
    let r = pb.handle(&json!({ "do": "read", "page": page })).unwrap();
    assert_eq!(r["blocks"][0]["text"], "tickets, hotel");
}

#[test]
fn what_cannot_be_taken_is_said() {
    let tmp = TempDir::new().unwrap();
    let (mut a, mut b) = two_devices(tmp.path());
    let da = tmp.path().join("laptop-pages");
    let mut pa = Pages::new(a.device_key().public());
    let page = pa.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
    run(&mut a, &da, |o| pa.after_edit(o)).unwrap();
    run(&mut a, &da, |o| pa.push(o)).unwrap();
    // an object that is not a Pages object at all, where the laptop's own would be, and one from a device the account never listed
    let laptop = a.device_key().public();
    let hex = |d: &[u8]| d.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let junk = format!(".commonty/pages/{page}/u/{}/0000000000000099", hex(&laptop));
    a.put(&junk, b"this is not an object").unwrap();
    let stranger = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
    let doc: [u8; 16] = (0..16).map(|i| u8::from_str_radix(&page[i * 2..i * 2 + 2], 16).unwrap()).collect::<Vec<_>>().try_into().unwrap();
    // a real update, signed by a device the account does not list
    let mut theirs_doc = commonty_pages_engine::Doc::new(doc, &stranger.verifying_key().to_bytes()).unwrap();
    theirs_doc.add_block(None, 0, "text").unwrap();
    let body = theirs_doc.take().unwrap().unwrap();
    let signed = commonty_pages_core::update::seal(doc, commonty_pages_core::update::DocKind::Page, 1, 0, &body, &stranger);
    let theirs = format!(".commonty/pages/{page}/u/{}/0000000000000001", hex(&stranger.verifying_key().to_bytes()));
    a.put(&theirs, &commonty_pages_core::update::pack(&signed, &body)).unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    let mut pb = Pages::new(b.device_key().public());
    run(&mut b, &tmp.path().join("phone-pages"), |o| pb.pull(o)).unwrap();
    let said = pb.problems().join("\n");
    assert!(said.contains("0000000000000099") && said.contains("not a Pages object"), "{said}");
    assert!(said.contains("NotListed"), "an update from a device the account never listed is said: {said}");
    assert!(pb.refused() >= 2);
    // and what is said reaches the window
    let open: Value = pb.handle(&json!({ "do": "open" })).unwrap();
    assert!(open["problems"].as_array().is_some_and(|p| p.len() >= 2), "{open}");
}

// both devices have a page, both are locked and unlocked (their sync at unlock in between): the
// page list is there again on both, with both pages
#[test]
fn the_page_list_is_there_again_on_both_devices_after_a_lock() {
    let tmp = TempDir::new().unwrap();
    let (mut a, mut b) = two_devices(tmp.path());
    let (da, db) = (tmp.path().join("laptop-pages"), tmp.path().join("phone-pages"));
    let mut pa = Pages::new(a.device_key().public());
    let mut pb = Pages::new(b.device_key().public());
    let make = |p: &mut Pages, c: &mut Client, dir: &Path, title: &str| {
        let page = p.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
        p.handle(&json!({ "do": "edit", "page": page, "edits": [{ "do": "set_title", "title": title }] })).unwrap();
        run(c, dir, |o| p.after_edit(o)).unwrap();
    };
    make(&mut pa, &mut a, &da, "From the laptop");
    make(&mut pb, &mut b, &db, "From the phone");
    // each is locked before anything left it (or after part of it did)
    run(&mut a, &da, |o| pa.push(o)).unwrap();
    a.sync().unwrap();
    run(&mut a, &da, |o| pa.save(o, true)).unwrap();
    run(&mut b, &db, |o| pb.save(o, true)).unwrap();
    drop((pa, pb));
    // unlocked again, in turn: each reads what it kept, then storage, then sends, and the boxes are synced between
    let titles = |p: &mut Pages| -> Vec<String> {
        let mut t: Vec<String> = p.handle(&json!({ "do": "open" })).unwrap()["tree"].as_array().unwrap().iter().map(|n| n["title"].as_str().unwrap().to_string()).collect();
        t.sort();
        t
    };
    let again = |c: &mut Client, dir: &Path| {
        let mut p = Pages::new(c.device_key().public());
        assert!(run(c, dir, |o| p.restore(o)).unwrap(), "what was kept is there");
        run(c, dir, |o| p.pull(o)).unwrap();
        run(c, dir, |o| p.push(o)).unwrap();
        p
    };
    b.sync().unwrap();
    let mut pb = again(&mut b, &db);
    b.sync().unwrap();
    a.sync().unwrap();
    let mut pa = again(&mut a, &da);
    a.sync().unwrap();
    b.sync().unwrap();
    // a second round, as the next sync brings the rest
    run(&mut b, &db, |o| pb.pull(o)).unwrap();
    run(&mut a, &da, |o| pa.pull(o)).unwrap();
    let want = vec!["From the laptop".to_string(), "From the phone".to_string()];
    assert_eq!(titles(&mut pa), want, "the laptop: {:?}", pa.problems());
    assert_eq!(titles(&mut pb), want, "the phone: {:?}", pb.problems());
    assert!(pa.problems().is_empty() && pb.problems().is_empty(), "{:?} {:?}", pa.problems(), pb.problems());
}
