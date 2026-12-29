//! A locked phone's uploads filed into Photos (photos_filing.rs), on made-up
//! devices with a box on this disk
use crate::prelude::*;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::SignIn;
use commonty_app_device::device::Device;
use commonty_app_device::testing::*;
use commonty_storage::adder::{drop_name, Grant, ADDERS};
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::client::filing::Done;
use commonty_storage::dropped::{parts_of, seal_header, seal_part, About, Fixed, Item, PART};
use commonty_storage::keys::KeySigner;
use crate::photos::Bring;
use commonty_photos_store::library::{Given, Upload};
use commonty_photos_store::Added;
use ed25519_dalek::SigningKey;
use std::sync::Arc;
use zeroize::Zeroizing;

pub(crate) struct Two { pub(crate) _w: World, pub(crate) laptop: Arc<Device>, pub(crate) other: Arc<Device>, pub(crate) store: DirStore }

pub(crate) fn two() -> Two {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let mut w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = Arc::new(w.device("laptop"));
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    let sending = laptop.clone();
    std::thread::spawn(move || sending.upload_loop());
    w.boxes = laptop.with_client(|c| Ok(c.cat.boxes.clone())).unwrap();
    let other = Arc::new(w.device("other"));
    other.sign_in(&SignIn::Recovery { name: "david".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    let sending = other.clone();
    std::thread::spawn(move || sending.upload_loop());
    let store = DirStore::open(&w.tmp.path().join("box")).unwrap();
    for d in [&laptop, &other] { d.photos(&serde_json::json!({ "do": "session" })).unwrap(); }
    Two { _w: w, laptop, other, store }
}

pub(crate) fn jpeg(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, shade]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}
pub(crate) fn count(d: &Device) -> u64 { d.photos(&serde_json::json!({ "do": "summary" })).unwrap().as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum() }

impl Two {
    // as a locked phone puts one down: the names and their sealed bytes
    fn send(&self, phone: &SigningKey, name: &str, file: &[u8]) -> ([u8; 16], Vec<(String, Vec<u8>)>) {
        let (owner, device) = self.laptop.with_client(|c| Ok((c.owner(), c.device_key()))).unwrap();
        let g = Grant { owner, device: device.public(), adder: phone.public(), gen: 0, number: 1, ends: 4_000_000_000, bytes: 1 << 30, parts: 1000, half: 1 << 30 };
        self.store.put(&format!("{ADDERS}/{}", hex::encode(phone.public())), &g.sign(device.as_ref()).unwrap()).unwrap();
        let (item, fixed, me) = (Item::new().unwrap(), Fixed::read(file).unwrap(), phone.public());
        let (mut all, mut hashes) = (vec![], vec![]);
        for n in 0..parts_of(fixed.len) {
            let at = n as usize * PART;
            let part = seal_part(&item, &me, &fixed, n, &file[at..file.len().min(at + PART)]).unwrap().unwrap();
            hashes.push(*blake3::hash(&part).as_bytes());
            all.push((drop_name(&me, &item.id, Some(n)), part));
        }
        let inbox = self.laptop.with_client(|c| { let (g, k) = c.ring().current(); Ok((g, k.inbox_public())) }).unwrap();
        let about = About { name: name.into(), kind: "image/jpeg".into(), folder: "Camera".into(), time: 1_700_000_000 };
        all.push((drop_name(&me, &item.id, None), seal_header(&item, phone, &about, &fixed, &hashes, (inbox.0, &inbox.1)).unwrap()));
        self.put(&all);
        (item.id, all)
    }
    pub(crate) fn put(&self, all: &[(String, Vec<u8>)]) { for (n, b) in all { self.store.put(n, b).unwrap(); } }
    pub(crate) fn left(&self) -> usize { self.store.list("drops/").unwrap().len() }
    // passes until it is so
    pub(crate) fn until(&self, d: &Device, what: &str, so: impl Fn() -> bool) {
        let began = std::time::Instant::now();
        while !so() {
            assert!(began.elapsed() < std::time::Duration::from_secs(40), "{what}");
            d.photos_file_in();
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

#[test]
fn photos_a_phones_upload_becomes_a_photo_and_its_parts_go_only_after() {
    let t = two();
    let phone = SigningKey::from_bytes(&[7; 32]);
    let (item, all) = t.send(&phone, "IMG_1.jpg", &jpeg(10));
    let (say, told) = std::sync::mpsc::channel();
    assert!(t.laptop.page.set(Box::new(move |apps| { let _ = say.send(apps.to_vec()); })).is_ok());
    t.laptop.photos_file_in();
    assert_eq!(count(&t.laptop), 1);
    // a library open meanwhile reads it again: nothing else would show it there
    assert!(told.recv_timeout(std::time::Duration::from_secs(20)).is_ok_and(|a| a.contains(&"photos")), "the page was not told");
    assert_eq!(t.left(), all.len(), "added on this device alone so far: its parts stay");
    assert!(!t._w.tmp.path().join("laptop/photos/filing").read_dir().unwrap().flatten().any(|_| true), "nothing left on the disk");
    t.until(&t.laptop, "the parts never went", || t.left() == 0);
    assert_eq!(t.laptop.with_client(|c| Ok(c.filed(&phone.public()).unwrap().items[&item])).unwrap(), Done::In);
    assert_eq!(count(&t.laptop), 1, "and it is one photo");
}

#[test]
fn photos_an_upload_filed_in_before_never_brings_a_deleted_photo_back() {
    let t = two();
    let phone = SigningKey::from_bytes(&[7; 32]);
    let (_, all) = t.send(&phone, "IMG_1.jpg", &jpeg(10));
    t.until(&t.laptop, "never filed in", || t.left() == 0);
    // deleted for good by the person: no trace of it in the library
    let entries = t.laptop.with_client(|c| Ok(c.list_under("photos/e/"))).unwrap();
    for e in entries { t.laptop.with_client_mut(|c| c.delete(&e.name).map_err(|e| e.to_string())).unwrap(); }
    t.until(&t.laptop, "still shown", || count(&t.laptop) == 0);
    t.until(&t.laptop, "the deletion never left", || !t.laptop.with_client(|c| Ok(c.unsent())).unwrap());
    // a box that was away brings the parts back, and the other device, which
    // has not synced since, finds them first
    t.put(&all);
    t.until(&t.other, "the parts never went", || t.left() == 0);
    // whatever it had of the photo goes once it hears of the deletion
    t.until(&t.other, "back in the library", || { let _ = t.other.sync_now(); crate::photos::read_again(&t.other); count(&t.other) == 0 });
    let _ = t.laptop.sync_now();
    crate::photos::read_again(&t.laptop);
    assert_eq!(count(&t.laptop), 0);
}

#[test]
fn photos_an_upload_filed_in_by_two_devices_at_once_is_one_photo() {
    let t = two();
    let phone = SigningKey::from_bytes(&[7; 32]);
    t.send(&phone, "IMG_1.jpg", &jpeg(10));
    // both add it before either hears of the other
    let w = t.laptop.with_client(|c| Ok(c.drops())).unwrap().waiting().remove(0);
    let add = |d: &Device| {
        let given = Given { id: Some(crate::photos_filing::photo_id(&w)), ..Given::default() };
        let up = Upload { name: "IMG_1.jpg".into(), bytes: jpeg(10), from: None, modified: 1_700_000_000, given };
        assert!(matches!(d.photos_bring_with(vec![Bring::Whole(up)], true).unwrap().0[0].0, Added::Entry { shared: false, .. }));
    };
    add(&t.other);
    add(&t.laptop);
    t.until(&t.laptop, "the parts never went", || t.left() == 0);
    t.until(&t.other, "the other never saw it", || { let _ = t.other.sync_now(); count(&t.other) > 0 });
    let _ = t.laptop.sync_now();
    crate::photos::read_again(&t.laptop);
    assert_eq!((count(&t.laptop), count(&t.other)), (1, 1));
}

#[test]
fn photos_an_upload_whose_photo_is_there_already_gets_no_second_one() {
    let t = two();
    let phone = SigningKey::from_bytes(&[7; 32]);
    t.laptop.photos_add(vec![("IMG_1.jpg".into(), jpeg(10), 1_700_000_000)]).unwrap();
    t.send(&phone, "IMG_1.jpg", &jpeg(10));
    // one that can't be read holds back no other
    let (_, broken) = t.send(&phone, "IMG_2.jpg", &jpeg(20));
    t.store.delete(&broken[0].0).unwrap();
    t.until(&t.laptop, "the parts never went", || t.left() == broken.len() - 1);
    assert_eq!(count(&t.laptop), 1);
}

// a night's photos: each look takes all of them a step on, not one
#[test]
fn photos_many_uploads_are_through_after_three_looks() {
    let t = two();
    let phone = SigningKey::from_bytes(&[7; 32]);
    for n in 0..6 { t.send(&phone, &format!("IMG_{n}.jpg"), &jpeg(n * 40)); }
    let d = &t.laptop;
    let sent = |what: &str| {
        let began = std::time::Instant::now();
        while d.with_client(|c| Ok(c.unsent())).unwrap() {
            assert!(began.elapsed() < std::time::Duration::from_secs(40), "{what}: never sent");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    };
    d.photos_file_in();
    assert_eq!(count(d), 6);
    sent("the photos");
    d.photos_file_in();
    let mut listed = 0;
    for w in d.with_client(|c| Ok(c.drops())).unwrap().waiting() { listed += usize::from(d.with_client(|c| c.filed(&w.adder).map_err(|e| e.to_string())).unwrap().items.contains_key(&w.item)); }
    assert_eq!(listed, 6, "on the list after the second look");
    sent("the list");
    d.photos_file_in();
    assert_eq!(t.left(), 0, "at the box after the third look");
}

#[test]
fn photos_a_large_upload_is_filed_in_byte_for_byte() {
    let t = two();
    let phone = SigningKey::from_bytes(&[7; 32]);
    // too large to hold whole: read from its sealed parts as it is added
    let mut file = jpeg(10);
    file.extend((0..commonty_photos_store::library::BIG).map(|i| (i * 7 + i / 251) as u8));
    t.send(&phone, "IMG_1.jpg", &file);
    t.until(&t.laptop, "the parts never went", || t.left() == 0);
    let id = t.laptop.with_client(|c| Ok(c.list_under("photos/e/"))).unwrap()[0].name["photos/e/".len()..].to_string();
    let (name, bytes) = t.laptop.photos_original(&serde_json::json!({ "id": id })).unwrap();
    assert!(name == "IMG_1.jpg" && bytes == file);
}
