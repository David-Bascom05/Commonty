//! Photos on a TV from end to end, headless (docs/design/tv.md, Photos): off
//! until an album is turned on, then that album and nothing else, a photo with
//! edits only as edited, a video by ranges. Letting a TV in is Movies'
//! e2e_tv.rs's. On Linux, where the checks have ffmpeg for the video.
use crate::photos_on_tv::TvPhotos;
use crate::prelude::*;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service as Users;
use commonty_app_authn::Fake;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_device::device::Device;
use commonty_app_device::hooks::{self, Service};
use commonty_app_device::on_tv::OnTv;
use commonty_app_device::testing::*;
use commonty_app_device::tv_page::TvPage;
use commonty_app_device::tvs::TvPart;
use commonty_app_keystore::KeyStore;
use commonty_storage_net::tv_give::Giving;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LAKE: &str = "0123456789abcdef0123456789abcdef";
const SECRET: &str = "1123456789abcdef0123456789abcdef";

#[derive(Clone, Default)]
struct Kept(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);
impl KeyStore for Kept {
    fn id(&self) -> &'static str { "memory" }
    fn kind(&self) -> &'static str { "memory" }
    fn needs_pin(&self) -> bool { false }
    fn put(&self, name: &str, secret: &[u8], _: Option<&str>) -> commonty_app_keystore::Result<()> {
        self.0.lock().unwrap().insert(name.into(), secret.to_vec());
        Ok(())
    }
    fn get(&self, name: &str, _: Option<&str>) -> commonty_app_keystore::Result<Option<commonty_app_keystore::Secret>> {
        Ok(self.0.lock().unwrap().get(name).cloned().map(Into::into))
    }
}

// every TV is given films; Movies itself is an app of its own, not here
struct NoFilms;
impl Service for NoFilms {
    fn forget(&self, _: &Device, _: u64) {}
    fn tv_folders(&self) -> &'static [&'static str] { &["movies/"] }
    fn tv_part(&self, _: &Device, _: &Value, _: &mut Giving) -> Result<TvPart, String> { Ok(TvPart { whole: true, ..TvPart::default() }) }
}

struct Room { w: World, laptop: Device, page: TvPage, key: String }

fn jpeg(rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::from_pixel(640, 480, image::Rgb(rgb))).unwrap();
    out
}

// a TV let in, which was given nothing yet but films
fn room() -> Room {
    crate::register();
    hooks::register("movies", &NoFilms);
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [5; 32];
    let names = ed25519_dalek::SigningKey::from_bytes(&[50; 32]);
    let names_key = names.verifying_key().to_bytes();
    let mut service = Users::new(owner, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _service) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32])), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device_pinning("laptop", names_key);
    laptop.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    let users = laptop.users().unwrap();
    let tv = OnTv::new(w.tmp.path().join("room"), Box::new(Kept::default()), Box::new(move || Ok(users.clone())));
    let does = |m: Manage| laptop.manage(&m).unwrap();
    tv.step().unwrap();
    does(Manage::Read { code: tv.shows().code });
    tv.step().unwrap();
    does(Manage::Watch);
    does(Manage::Allow);
    tv.step().unwrap();
    assert_eq!(tv.shows().state, "in");
    let key = does(Manage::Tvs).tvs.unwrap()[0].key.clone();
    // as the app runs it: an album's save goes into storage by it, and the TV
    // follows what is stored
    let sends = laptop.clone();
    std::thread::spawn(move || sends.upload_loop());
    Room { page: TvPage::new(tv, vec![Box::new(TvPhotos::default())]), w, laptop, key }
}

impl Room {
    fn photos(&self, a: Value) -> Value { self.laptop.photos(&a).unwrap() }
    fn add(&self, name: &str, bytes: Vec<u8>) -> String {
        self.laptop.photos_add(vec![(name.into(), bytes, 1_727_200_800)]).unwrap()[0]["id"].as_str().unwrap().to_string()
    }
    fn album(&self, id: &str, name: &str, photos: &[&String]) {
        self.photos(json!({ "do": "albumNew", "album": id, "name": name }));
        self.photos(json!({ "do": "albumAdd", "album": id, "ids": photos }));
    }
    fn shows(&self, albums: &[&str]) {
        self.laptop.manage(&Manage::TvPhotos { key: self.key.clone(), albums: albums.iter().map(|a| a.to_string()).collect() }).unwrap();
    }
    fn albums(&self) -> Value { self.page.answer(&json!({ "do": "albums" })).map_or(Value::Null, |v| v["albums"].clone()) }
    // syncs until the TV's albums are as `done` says: they follow a sync
    fn until(&self, what: &str, done: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            self.laptop.sync_whole().unwrap();
            self.page.answer(&json!({ "do": "step" })).unwrap();
            let now = self.albums();
            if done(&now) { return now; }
            assert!(Instant::now() < end, "not in time: {what}: {now}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    fn whole(&self, id: &str) -> Result<image::RgbImage, String> {
        self.page.picture("s", id).map(|b| image::load_from_memory(&b).unwrap().to_rgb8())
    }
}

// near enough for a JPEG
fn is(p: &image::RgbImage, x: u32, y: u32, rgb: [u8; 3]) -> bool { p.get_pixel(x, y).0.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) < 12) }
fn ids(v: &Value, album: usize) -> Vec<String> {
    v[album]["photos"].as_array().into_iter().flatten().map(|p| p["id"].as_str().unwrap().to_string()).collect()
}

#[test]
fn a_tv_shows_the_albums_turned_on_for_it_and_no_other_photo() {
    let r = room();
    let (red, green) = (r.add("IMG_red.jpg", jpeg([200, 30, 30])), r.add("IMG_green.jpg", jpeg([30, 200, 30])));
    let (blue, grey) = (r.add("IMG_blue.jpg", jpeg([30, 30, 200])), r.add("IMG_grey.jpg", jpeg([90, 90, 90])));
    r.photos(json!({ "do": "caption", "id": red, "text": "a private word" }));
    r.album(LAKE, "Lake", &[&red, &green, &grey]);
    r.album(SECRET, "Secret", &[&blue]);
    r.photos(json!({ "do": "hide", "id": grey, "on": true }));

    // off until it is turned on
    for _ in 0..3 {
        r.laptop.sync_whole().unwrap();
        r.page.answer(&json!({ "do": "step" })).unwrap();
        assert!(r.albums().as_array().is_none_or(Vec::is_empty));
    }
    r.shows(&[LAKE]);
    let now = r.until("the album", |a| ids(a, 0).len() == 2);
    assert_eq!((now.as_array().unwrap().len(), now[0]["name"].as_str(), ids(&now, 0)), (1, Some("Lake"), vec![red.clone(), green.clone()]));
    assert!(is(&r.whole(&red).unwrap(), 320, 240, [200, 30, 30]));
    assert!(image::load_from_memory(&r.page.picture("p", now[0]["photos"][1]["tile"].as_str().unwrap()).unwrap()).is_ok());
    // neither another album's nor a hidden one, asked for by its own name too
    assert!(r.whole(&blue).is_err() && r.whole(&grey).is_err());
    assert!(r.page.bytes(&red, 0, 10).is_err(), "a photo is no video");
    // the TV is told no more of a photo than it shows
    let list = r.page.tv().shelf().unwrap().list.encode().unwrap();
    let list = String::from_utf8(list).unwrap();
    for word in ["Secret", "private word", "IMG_", &blue, &grey] {
        assert!(!list.contains(word), "{word}");
    }
    // the view the person has says what is on
    assert_eq!(r.laptop.manage(&Manage::Tvs).unwrap().tvs.unwrap()[0].albums, [LAKE]);

    // out of the album, into Trash, and the album turned off
    r.photos(json!({ "do": "albumRemove", "album": LAKE, "ids": [green] }));
    r.until("one taken out", |a| ids(a, 0) == [red.clone()]);
    assert!(r.whole(&green).is_err());
    r.photos(json!({ "do": "trash", "id": red }));
    r.until("in Trash", |a| ids(a, 0).is_empty());
    r.photos(json!({ "do": "restore", "id": red }));
    r.until("restored", |a| ids(a, 0) == [red.clone()]);
    r.shows(&[]);
    r.until("turned off", |a| a.as_array().is_some_and(Vec::is_empty));
    assert!(r.whole(&red).is_err());
    let key = r.key.clone();
    assert!(r.laptop.manage(&Manage::TvPhotos { key, albums: vec!["../x".into()] }).is_err());
}

// something may be blurred or cropped away: what was there never reaches a TV
#[test]
fn a_photo_with_edits_reaches_a_tv_only_as_edited() {
    let r = room();
    let mut half = image::RgbImage::from_pixel(640, 480, image::Rgb([200, 30, 30]));
    for (_, _, p) in half.enumerate_pixels_mut().filter(|p| p.0 >= 320) { *p = image::Rgb([30, 30, 200]); }
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut bytes).encode_image(&half).unwrap();
    let id = r.add("half.jpg", bytes);
    r.album(LAKE, "Lake", &[&id]);
    r.photos(json!({ "do": "edit", "id": id, "recipe": { "crop": { "x": 0.5, "y": 0.0, "w": 0.5, "h": 1.0 } } }));
    r.shows(&[LAKE]);
    let now = r.until("the album", |a| ids(a, 0).len() == 1);
    let whole = r.whole(&id).unwrap();
    assert!(whole.width() <= 321 && is(&whole, 10, 240, [30, 30, 200]), "only what was left of it: {}", whole.width());
    let tile = image::load_from_memory(&r.page.picture("p", now[0]["photos"][0]["tile"].as_str().unwrap()).unwrap()).unwrap().to_rgb8();
    assert!(is(&tile, 5, tile.height() / 2, [30, 30, 200]));
    // no key of its picture as it was taken, and no object of it in the pass
    let list = r.page.tv().shelf().unwrap().list;
    let keys = list.apps["photos"]["albums"][0]["keys"].as_str().unwrap().to_string();
    assert_eq!(r.page.tv().item(&keys, false).unwrap(), b"{}");

    // edited again, it is drawn again; the edits taken back, it is the photo
    r.photos(json!({ "do": "edit", "id": id, "recipe": null, "over": { "crop": { "x": 0.5, "y": 0.0, "w": 0.5, "h": 1.0 } } }));
    r.until("as it was taken", |_| r.whole(&id).is_ok_and(|p| p.width() == 640));
}

#[test]
fn a_tv_plays_a_video_of_an_album_by_ranges() {
    let r = room();
    let clip = r.w.tmp.path().join("clip.mp4");
    // its index at the end, as phones write it
    let made = Command::new(std::env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".into()))
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=25", "-an", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
        .arg(&clip).status().expect("ffmpeg, for the test's video (FFMPEG or on PATH)");
    assert!(made.success());
    let id = r.add("clip.mp4", std::fs::read(&clip).unwrap());
    // it plays also where it has no picture of its own (e2e.rs, contained)
    r.album(LAKE, "Lake", &[&id]);
    r.shows(&[LAKE]);
    let now = r.until("the video", |a| ids(a, 0).len() == 1);
    assert!(now[0]["photos"][0]["ms"].as_u64().is_some_and(|ms| (1900..2200).contains(&ms)), "{now}");
    assert!(r.whole(&id).is_err(), "a video has no whole picture");
    let token = r.photos(json!({ "do": "session" }))["token"].as_str().unwrap().to_string();
    let mut at = 0;
    loop {
        let (tv, own) = (r.page.bytes(&id, at, 20_000).unwrap(), r.laptop.video_bytes(&format!("/{token}/m/{id}"), at, 20_000).unwrap());
        assert!((tv.start, tv.total) == (own.start, own.total) && tv.bytes == own.bytes, "at {at}");
        at += tv.bytes.len() as u64;
        if at >= tv.total { break; }
    }
    assert!(at > 5000 && r.page.bytes(&id, at, 1).is_err() && r.page.playing());
    r.page.answer(&json!({ "do": "stopVideo" })).unwrap();
    assert!(!r.page.playing());
}
