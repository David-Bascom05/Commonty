//! Portrait on a video on a device (photos.md, Portrait: the spec): drawn anew
//! and saved beside the one it is from, with its sound, date and caption; of
//! a hidden one nothing is said or made while Hidden is closed, one hidden
//! while it is worked on leaves nothing, and what is made of one is hidden.
//! On Linux, where the checks have ffmpeg.
use crate::photos_portrait::tests::{finds, real};
use crate::prelude::*;
use commonty_accounts_worker::{local::serve, service::Service};
use commonty_agent::{proto::{parse, Grant}, server::Reply};
use commonty_app_authn::Fake;
use commonty_app_core::commands::SignIn;
use commonty_app_device::{device::Device, testing::*};
use commonty_photos_core::found::Found;
use commonty_photos_portrait::find::{Finder, Seen};
use commonty_photos_testing::madeup::{make, Look};
use commonty_storage_ffmpeg::{clip::{Clip, Want}, film::{film, Shape}};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const PICTURES: u32 = 24;
fn look() -> Look { Look { tone: 5, spots: 1.0, width: 480, height: 600, scale: 15.0, ..Look::default() } }

// what is true of the made-up face, in the models' place; `then` is done as it is asked
type Then = Box<dyn FnMut(usize) + Send>;
struct Told { found: Found, asked: Mutex<(usize, Option<Then>)> }
impl Finder for Told {
    fn find(&self, _: &Seen) -> Result<Found, String> {
        let mut a = self.asked.lock().unwrap();
        a.0 += 1;
        let n = a.0;
        if let Some(f) = &mut a.1 { f(n); }
        Ok(self.found.clone())
    }
}

// a second of a tone, as a WAV
fn tone() -> Vec<u8> {
    let pcm: Vec<u8> = (0..22_050u32).flat_map(|n| (((f64::from(n) * 0.06).sin() * 9000.0) as i16).to_le_bytes()).collect();
    let n = |v: u32| v.to_le_bytes().to_vec();
    [b"RIFF".to_vec(), n(36 + pcm.len() as u32), b"WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec(), n(22_050), n(44_100), b"\x02\0\x10\0data".to_vec(), n(pcm.len() as u32), pcm].concat()
}
fn has(film: &[u8], what: &[u8]) -> bool { film.windows(what.len()).any(|w| w == what) }
fn pictures(film: &[u8]) -> Vec<Vec<u8>> {
    let b = film.to_vec();
    let total = b.len() as u64;
    let mut c = Clip::once(total, Arc::new(move |at, n| Ok(b[at as usize..(at + n).min(b.len() as u64) as usize].to_vec())), Want { wide: 480, high: 600, fps: 30, pictures: 99 }).unwrap();
    std::iter::from_fn(|| c.picture()).collect()
}

fn signed_in() -> (World, Device) {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    std::mem::forget(service);
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let d = w.device("laptop");
    d.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    d.test_sign_up(pin()).unwrap();
    (w, d)
}

#[test]
fn a_video_is_drawn_and_saved_beside_it() {
    if !commonty_storage_ffmpeg::still::available() { eprintln!("no contained ffmpeg here: not tried"); return; }
    let (_w, d) = signed_in();
    let m = make(&look());
    let told = Arc::new(Told { found: m.found.clone(), asked: Mutex::new((0, None)) });
    finds(&d, told.clone());
    let file = film(Shape { wide: 480, high: 600, fps: 30, pictures: PICTURES }, Some(tone()), |_| Ok(m.rgb.clone())).unwrap();
    let ask = |v: Value| d.photos(&v);
    let program = |v: Value, g: &Grant| match d.photos_agent(parse(&serde_json::to_vec(&v).unwrap())?, "test", g, None, &mut |_| panic!("nothing is asked"))? {
        Reply::Json(v) | Reply::Then(v, _) => Ok::<_, String>(v),
        _ => panic!("another answer"),
    };
    let id = d.photos_add(vec![("walk.mp4".into(), file, 1_700_000_000)]).unwrap()[0]["id"].as_str().unwrap().to_string();
    ask(json!({ "do": "caption", "id": id, "text": "By the lake" })).unwrap();
    let all = || crate::photos::library_of(&d).unwrap().read().library().items.values().cloned().collect::<Vec<_>>();

    // who is in it, by its first picture; a look at one; and only with the right to edit
    let faces = program(json!({ "do": "photos.faces", "id": id }), &Grant::all()).unwrap();
    assert!(faces["people"].as_array().unwrap().len() == 1 && faces["people"][0]["person"] == 1, "{faces}");
    let set = json!([{ "person": "all", "makeup": { "lips": { "much": 90, "colour": "#b01040" } } }]);
    let edit = |more: Value| { let mut v = json!({ "do": "photos.edit", "id": id, "portrait": set }); v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); v };
    assert!(program(edit(json!({ "preview": true })), &Grant::all()).unwrap()["size"].as_u64().unwrap() > 1000);
    for (bad, g) in [(edit(json!({})), Grant::read_only()), (edit(json!({})), Grant { write: true, edit: true, albums: Some(vec!["ab".repeat(16)]), people: false }), (edit(json!({ "adjust": { "exposure": 1 } })), Grant::all()),
        (edit(json!({ "portrait": [{ "person": 1, "hold": [{ "r": 0.1, "at": [[0.5, 0.5]] }] }] })), Grant::all())] { assert!(program(bad.clone(), &g).is_err(), "{bad}"); }
    assert_eq!(all().len(), 1, "nothing was made so far");

    let said = program(edit(json!({})), &Grant::all()).unwrap();
    let new = said["id"].as_str().unwrap().to_string();
    assert!(new != id && said["portrait"][0]["makeup"]["lips"]["much"] == 90, "{said}");
    let details = |id: &str| ask(json!({ "do": "details", "id": id })).unwrap();
    let (was, now) = (details(&id), details(&new));
    assert!(now["caption"] == "By the lake" && now["taken"] == was["taken"] && now["name"] == was["name"], "{now}");
    let bytes = |id: &str| d.photos_original(&json!({ "id": id })).unwrap().1;
    let (a, b) = (bytes(&id), bytes(&new));
    assert!(has(&b, b"mp4a"), "its sound is there");
    let (pa, pb) = (pictures(&a), pictures(&b));
    assert_eq!((pa.len(), pb.len()), (PICTURES as usize, PICTURES as usize));
    // the lips are another colour in every picture, and the wall is not
    let f = m.found.people[0].face.as_ref().unwrap();
    let at = |p: &[u8], x: f32, y: f32| { let i = ((y * 600.0) as usize * 480 + (x * 480.0) as usize) * 3; [p[i], p[i + 1], p[i + 2]].map(i32::from) };
    let apart = |a: [i32; 3], b: [i32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).max().unwrap();
    let lip = f.at[14 + 3];
    for (n, (a, b)) in pa.iter().zip(&pb).enumerate() { let red = apart(at(a, lip.x, lip.y), at(b, lip.x, lip.y)); assert!(red > 25 && apart(at(a, 0.04, 0.04), at(b, 0.04, 0.04)) < 12, "{n}: {red}"); }

    // hidden while it is worked on: nothing is made of it
    let count = all().len();
    let (d2, id2) = (d.clone(), id.clone());
    told.asked.lock().unwrap().1 = Some(Box::new(move |_| { let _ = d2.photos(&json!({ "do": "hide", "id": id2, "on": true })); }));
    assert!(program(edit(json!({})), &Grant::all()).unwrap_err().contains("no such photo"));
    told.asked.lock().unwrap().1 = None;
    assert_eq!(all().len(), count);

    // and then no program, nor the window, until Hidden is open; what is made then is hidden
    let window = |more: Value| { let mut v = json!({ "do": "portraitFilm", "id": id }); v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone()); ask(v) };
    assert!(program(json!({ "do": "photos.faces", "id": id }), &Grant::all()).is_err() && program(edit(json!({ "preview": true })), &Grant::all()).is_err());
    assert!(window(json!({ "portrait": set })).is_err() && window(json!({ "portrait": set, "preview": true })).is_err());
    d.photos_open_hidden(&pin()).unwrap();
    assert!(window(json!({ "portrait": set, "preview": true })).unwrap()["jpeg"].as_str().unwrap().len() > 1000);
    window(json!({ "portrait": set })).unwrap();
    let made = loop { let at = window(json!({})).unwrap(); if at["making"] == false { break at; } std::thread::sleep(std::time::Duration::from_millis(50)); };
    let hidden = commonty_photos_core::fingerprint::parse(made["id"].as_str().unwrap()).unwrap();
    assert!(all().iter().any(|i| i.id == hidden && i.hidden) && all().len() == count + 1, "{made}");
    // Hidden closed on the way ends it
    told.asked.lock().unwrap().1 = Some(Box::new({ let (d, from) = (d.clone(), told.asked.lock().unwrap().0); move |n| if n == from + 3 { d.photos_close_hidden().unwrap(); } }));
    window(json!({ "portrait": set })).unwrap();
    let began = std::time::Instant::now();
    while all().len() == count + 1 && began.elapsed().as_secs() < 20 && window(json!({})).is_ok_and(|v| v["making"] == true) { std::thread::sleep(std::time::Duration::from_millis(50)); }
    assert!(window(json!({})).is_err() && all().len() == count + 1);
    told.asked.lock().unwrap().1 = None;

    // the models themselves, where the test is given them: how long one takes
    if let Some(folder) = std::env::var_os("COMMONTY_TEST_PORTRAIT_MODELS") {
        real(&d, folder.as_ref());
        d.photos_open_hidden(&pin()).unwrap();
        let began = std::time::Instant::now();
        window(json!({ "portrait": [{ "person": "all", "auto": 50, "face": { "width": -20 } }] })).unwrap();
        let made = loop { let at = window(json!({})).unwrap(); if at["making"] == false { break at; } std::thread::sleep(std::time::Duration::from_millis(50)); };
        let took = began.elapsed();
        // locked on the way: the lock does not wait for it
        window(json!({ "portrait": [{ "person": "all", "auto": 50 }] })).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let (count, locks) = (all().len(), std::time::Instant::now());
        d.lock(commonty_app_core::lock::Why::Asked);
        println!("locked in {:?}", locks.elapsed());
        d.unlock(pin().as_ref().map(|s| s.as_str())).unwrap();
        assert_eq!(all().len(), count);
        println!("{PICTURES} pictures of 480 by 600 with the models: {took:?}");
        assert!(made["id"].is_string(), "{made}");
    }
}
