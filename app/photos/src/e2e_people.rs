//! People on made-up devices, with eyes that know a person by a colour: who
//! is shown, what is said of them, and that nothing of it is where it may not be
use crate::e2e_filing::two;
use crate::photos::{library_of, parts, PhotosExt, Store};
use crate::photos_after::tests::{nowhere, HIDES};
use crate::photos_people::{self, Held};
use crate::photos_people_look::{Blind, Eyes, Step};
use crate::photos_agent::PhotosAgentExt;
use commonty_agent::proto::{Grant, Request};
use commonty_agent::server::Reply;
use commonty_ai_faces::{Face, Place};
use commonty_app_device::device::Device;
use commonty_app_device::testing::{alone, PIN};
use commonty_photos_store::{people, Blobs};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const RED: [u8; 3] = [210, 30, 30];
const GREEN: [u8; 3] = [30, 190, 40];
const BLUE: [u8; 3] = [30, 40, 210];

/// A picture with a square for each person in it
fn jpeg(who: &[[u8; 3]], shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(200, 100, |x, y| {
        let at = (x / 50) as usize;
        image::Rgb(if (30..70).contains(&y) && (10..40).contains(&(x % 50)) && at < who.len() { who[at] } else { [235, 235, 200 + shade % 50] })
    });
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95).encode_image(&img).unwrap();
    out
}

/// A model that sees those squares. `long`: how many numbers it makes, `id` what it is kept under
struct Squares { id: String, long: usize, asked: usize }
impl Squares {
    fn new(n: u8, long: usize) -> Squares { Squares { id: hex::encode([n; 32]), long, asked: 0 } }
}
impl Eyes for Squares {
    fn id(&self) -> &str { &self.id }
    fn look(&mut self, w: usize, h: usize, rgb: &[u8]) -> Result<Vec<Face>, Blind> {
        self.asked += 1;
        Ok((0..4).filter_map(|n| {
            let at = ((h / 2) * w + w * (2 * n + 1) / 8) * 3;
            let c: Vec<f32> = rgb[at..at + 3].iter().map(|v| f32::from(*v)).collect();
            let most = c.iter().copied().fold(0.0, f32::max);
            if c.iter().all(|v| *v > 150.0) { return None; }
            let mut numbers = vec![0.0; self.long];
            numbers[self.long - 1 - c.iter().position(|v| *v == most)?] = 1.0;
            Some(Face { place: Place { x: n as f32 / 4.0 + 0.05, y: 0.3, w: 0.15, h: 0.4 }, sure: 1.0, clear: 0.9, numbers })
        }).collect())
    }
}

fn ask(d: &Device, v: Value) -> Value { d.photos(&v).unwrap_or_else(|e| panic!("{v}: {e}")) }
fn now() -> i64 { commonty_app_device::device::now() as i64 }
fn own(name: &str) -> people::Own { people::Own { name: name.into(), surely: 0.9, maybe: 0.5 } }

/// What the runner does: every photo still wanted, its screen picture given to the step
fn look(d: &Device, eyes: &mut Squares) -> usize {
    let mut step = Step::begin(d).unwrap().unwrap();
    let all = step.wants(d).unwrap();
    for id in &all {
        let jpeg = library_of(d).unwrap().read().image(&Store(d), commonty_photos_core::pack::Size::Screen, id, false).unwrap();
        let p = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        step.look(d, id, p.width() as usize, p.height() as usize, &p, eyes).unwrap();
    }
    step.keep(d).unwrap();
    all.len()
}

/// A device with these photos, a day between each, looked at by the first model
fn with(dir: &std::path::Path, photos: &[&[[u8; 3]]]) -> (Device, Vec<Value>) {
    crate::register();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    let ids = add(&d, photos, 0);
    people::choose(&Store(&d), &Squares::new(1, 8).id, Some(&own("one.onnx")), now()).unwrap();
    look(&d, &mut Squares::new(1, 8));
    (d, ids)
}
fn add(d: &Device, photos: &[&[[u8; 3]]], from: usize) -> Vec<Value> {
    let files = photos.iter().enumerate().map(|(i, who)| (format!("{}.jpg", i + from), jpeg(who, (i + from) as u8), 1_798_135_325 + (i + from) as i64 * 86_400)).collect();
    d.photos_add(files).unwrap().as_array().unwrap().iter().map(|a| a["id"].clone()).collect()
}
/// Until it is so: what follows a word is worked out behind the window
fn until(what: &str, f: impl Fn() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(40), "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn cards(d: &Device) -> Vec<(String, u64)> {
    ask(d, json!({ "do": "people" }))["people"].as_array().unwrap().iter().map(|c| (c["name"].as_str().unwrap().to_string(), c["count"].as_u64().unwrap())).collect()
}
fn key(d: &Device, n: usize) -> Value { ask(d, json!({ "do": "people" }))["people"][n]["key"].clone() }
fn in_view(d: &Device, view: &str) -> Vec<Value> {
    ask(d, json!({ "do": "open", "view": view }))["summary"].as_array().unwrap().iter()
        .flat_map(|m| ask(d, json!({ "do": "month", "view": view, "month": m["month"] })).as_array().unwrap().iter().map(|e| e["id"].clone()).collect::<Vec<_>>()).collect()
}

/// A model whose process is gone
struct Nobody;
impl Eyes for Nobody {
    fn id(&self) -> &str { "0101010101010101010101010101010101010101010101010101010101010101" }
    fn look(&mut self, _: usize, _: usize, _: &[u8]) -> Result<Vec<Face>, Blind> { Err(Blind::Gone("ended".into())) }
}

#[test]
fn photos_one_not_looked_at_as_the_model_ended_is_looked_at_later() {
    let dir = tempfile::tempdir().unwrap();
    let (d, _) = with(dir.path(), &[]);
    let id: [u8; 32] = hex::decode(add(&d, &[&[RED]], 0)[0].as_str().unwrap()).unwrap().try_into().unwrap();
    let mut step = Step::begin(&d).unwrap().unwrap();
    assert!(step.look(&d, &id, 1, 1, &[0; 3], &mut Nobody).is_err());
    step.keep(&d).unwrap();
    assert_eq!(look(&d, &mut Squares::new(1, 8)), 1, "it is still to be looked at");
    assert_eq!(look(&d, &mut Squares::new(1, 8)), 0);
}

const ALL: &[&[[u8; 3]]] = &[&[RED, GREEN], &[RED], &[GREEN, RED], &[RED], &[GREEN], &[BLUE], &[]];

#[test]
fn photos_people_are_named_found_and_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let (d, ids) = with(dir.path(), ALL);
    // (blue is in one photo: a passer-by)
    assert_eq!(cards(&d), [(String::new(), 4), (String::new(), 3)]);
    let ada = ask(&d, json!({ "do": "personName", "key": key(&d, 0), "name": " Ada  Example " }))["key"].clone();
    ask(&d, json!({ "do": "personName", "key": key(&d, 1), "name": "Bo" }));
    assert_eq!(cards(&d), [("Ada Example".into(), 4), ("Bo".into(), 3)]);
    // their photos are a view of the timeline, and the one search finds them by name, with each other and with a month
    let hers = in_view(&d, &format!("person/{}", ada.as_str().unwrap()));
    assert_eq!(hers, [ids[3].clone(), ids[2].clone(), ids[1].clone(), ids[0].clone()]);
    assert_eq!(in_view(&d, "search/ada"), hers);
    assert_eq!(in_view(&d, "search/bo ada"), [ids[2].clone(), ids[0].clone()]);
    assert_eq!(ask(&d, json!({ "do": "open", "view": "search/ad" }))["suggest"][0], json!({ "what": "person", "name": "Ada Example", "search": "Ada Example", "count": 4 }));
    assert_eq!(ask(&d, json!({ "do": "peopleIn", "id": ids[0] })).as_array().unwrap().len(), 2);
    // a name somebody has: asked, not taken
    assert_eq!(ask(&d, json!({ "do": "personName", "key": key(&d, 1), "name": "ada example" })), json!({ "same": ada }));
    // not her, but somebody else
    ask(&d, json!({ "do": "personNot", "key": ada, "ids": [ids[1]], "name": "Cy" }));
    assert_eq!(cards(&d), [("Ada Example".into(), 3), ("Bo".into(), 3), ("Cy".into(), 1)]);
    // and it stays so when all is worked out anew, with a photo that came since
    add(&d, &[&[RED, BLUE]], 7);
    assert_eq!(look(&d, &mut Squares::new(1, 8)), 1);
    until("the new photo is hers", || cards(&d).contains(&("Ada Example".into(), 4)));
    assert!(cards(&d).contains(&("Cy".into(), 1)));
    // the cover is the face the person chose
    ask(&d, json!({ "do": "personCover", "key": ada, "id": ids[2] }));
    assert_eq!(ask(&d, json!({ "do": "person", "key": ada }))["cover"]["photo"], ids[2]);
    // the two are one after all, and that is taken back
    let done = ask(&d, json!({ "do": "personSame", "same": true, "pairs": [[ada, key(&d, 1)]] }));
    assert_eq!(cards(&d)[0].0, "Ada Example");
    assert_eq!(in_view(&d, &format!("person/{}", done["joined"][0]["was"].as_str().unwrap())).len(), cards(&d)[0].1 as usize, "the old one leads to the one");
    ask(&d, json!({ "do": "personUnjoin", "was": [done["joined"][0]["was"]] }));
    assert!(cards(&d).iter().any(|c| c.0 == "Bo"));
}

/// What is being worked out as a photo is hidden ends, and is begun again: what came in since is shown
#[test]
fn photos_hiding_one_loses_nothing_that_came_in() {
    let dir = tempfile::tempdir().unwrap();
    let (d, ids) = with(dir.path(), &[&[RED], &[RED], &[RED]]);
    assert_eq!(cards(&d), [(String::new(), 3)]);
    // looked at, and the working out that follows it was ended
    let new = add(&d, &[&[RED], &[RED]], 3);
    let (b, squares) = (Store(&d), Squares::new(1, 8).id);
    let face = people::faces(&b, &squares).unwrap().into_values().next().unwrap();
    for id in crate::photos_after::tests::ids(&new) {
        let month = commonty_photos_core::library::entry(library_of(&d).unwrap().read().get(&id, false).unwrap()).month();
        people::keep(&b, &squares, month, &[(hex::encode(id), face.clone())]).unwrap();
    }
    ask(&d, json!({ "do": "hide", "id": ids[0], "on": true }));
    until("those that came in are there", || cards(&d) == [(String::new(), 4)]);
}

// Threat: a face that was blurred or drawn over is shown as it was taken, in a circle
#[test]
fn photos_a_face_that_was_covered_is_in_no_circle() {
    let dir = tempfile::tempdir().unwrap();
    let (d, ids) = with(dir.path(), &[&[RED], &[RED], &[RED]]);
    let turned = json!({ "turns": 1 });
    ask(&d, json!({ "do": "edit", "id": ids[2], "recipe": turned }));
    let cover = |id: &Value, over: &Value| ask(&d, json!({ "do": "edit", "id": id, "over": over, "recipe": { "markup": [{ "kind": "blur", "rect": { "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5 }, "size": 0.05 }] } }));
    let her = ask(&d, json!({ "do": "personCover", "key": key(&d, 0), "id": ids[1] }))["key"].clone();
    let circle = || ask(&d, json!({ "do": "person", "key": her }))["cover"]["photo"].clone();
    assert_eq!(circle(), ids[1]);
    cover(&ids[1], &Value::Null);
    assert!(circle() == ids[0] || circle() == ids[2], "another photo's");
    assert_ne!(ask(&d, json!({ "do": "peopleIn", "id": ids[1] }))[0]["cover"]["photo"], ids[1]);
    assert!(d.photos(&json!({ "do": "personCover", "key": her, "id": ids[1] })).unwrap_err().contains("drawn"));
    cover(&ids[0], &Value::Null);
    assert_eq!(circle(), ids[2], "turned alone covers nothing");
    cover(&ids[2], &turned);
    assert!(circle().is_null());
}

/// Anyone can be hidden: gone from People, search and each photo's details; the photos stay
#[test]
fn photos_a_hidden_person_is_named_nowhere_and_their_photos_stay() {
    let dir = tempfile::tempdir().unwrap();
    let (d, ids) = with(dir.path(), ALL);
    let ada = ask(&d, json!({ "do": "personName", "key": key(&d, 0), "name": "Ada" }))["key"].clone();
    ask(&d, json!({ "do": "personHide", "key": ada, "on": true }));
    assert_eq!(cards(&d).len(), 1);
    assert!(in_view(&d, "search/ada").is_empty() && ask(&d, json!({ "do": "open", "view": "search/ad" }))["suggest"] == json!([]));
    for a in [json!({ "do": "people" }), json!({ "do": "peopleIn", "id": ids[0] }), json!({ "do": "peopleSame" })] { assert!(!ask(&d, a).to_string().contains("Ada")); }
    assert!(photos_people::all_names(&d).unwrap().is_empty());
    assert_eq!(in_view(&d, "timeline").len(), 7);
    let all = ask(&d, json!({ "do": "people", "hidden": true }));
    assert_eq!((&all["people"][0]["name"], &all["hidden"]), (&json!("Ada"), &json!(1)));
    ask(&d, json!({ "do": "personHide", "key": ada, "on": false }));
    assert_eq!(in_view(&d, "search/ada").len(), 4);
}

/// The threat: numbers left after a photo is gone, hidden or in Trash, whichever way it went
#[test]
fn photos_a_hidden_or_deleted_photo_is_with_nobody_and_its_numbers_go() {
    let numbers = |d: &Device, id: &Value| {
        let id = id.as_str().unwrap();
        Store(d).list("photos/faces/").unwrap().iter().any(|(n, _)| n != "photos/faces/model" && Store(d).update(n, |_, a, _| Some(a.to_vec()), &mut |_| Ok(None)).unwrap().is_some_and(|b| String::from_utf8_lossy(&b).contains(id)))
    };
    for (way, hide) in HIDES {
        let dir = tempfile::tempdir().unwrap();
        let (d, ids) = with(dir.path(), ALL);
        let ada = ask(&d, json!({ "do": "personName", "key": key(&d, 0), "name": "Ada" }))["key"].clone();
        assert!(numbers(&d, &ids[0]), "{way}");
        hide(&d, &ids[..1]);
        nowhere(&d, &crate::photos_after::tests::ids(&ids[..1]), way);
        assert!(!in_view(&d, &format!("person/{}", ada.as_str().unwrap())).contains(&ids[0]), "{way}");
        until(way, || !numbers(&d, &ids[0]));
        // nor is it looked at again
        assert_eq!(look(&d, &mut Squares::new(1, 8)), 0, "{way}");
    }
    let dir = tempfile::tempdir().unwrap();
    let (d, ids) = with(dir.path(), ALL);
    ask(&d, json!({ "do": "personName", "key": key(&d, 0), "name": "Ada" }));
    ask(&d, json!({ "do": "trash", "id": ids[1] }));
    until("Trash", || !numbers(&d, &ids[1]));
    // back from Trash it is hers as before, without being looked at anew
    ask(&d, json!({ "do": "restore", "id": ids[1] }));
    until("back with her", || cards(&d)[0] == ("Ada".into(), 4));
    ask(&d, json!({ "do": "trash", "id": ids[1] }));
    ask(&d, json!({ "do": "emptyTrash" }));
    let said = |d: &Device| serde_json::to_string(&people::read(&Store(d)).unwrap().0).unwrap();
    until("what was said of it", || !said(&d).contains(ids[1].as_str().unwrap()));
    assert!(said(&d).contains("Ada"));
}

/// The threats: a name lost by a change of model; numbers left after the switch is off
#[test]
fn photos_another_model_keeps_every_name_and_the_switch_takes_every_number() {
    let dir = tempfile::tempdir().unwrap();
    let (d, ids) = with(dir.path(), ALL);
    let ada = ask(&d, json!({ "do": "personName", "key": key(&d, 0), "name": "Ada" }))["key"].clone();
    ask(&d, json!({ "do": "personNot", "key": ada, "ids": [ids[1]], "name": "Cy" }));
    let before = cards(&d);
    let mut two = Squares::new(2, 5);
    people::choose(&Store(&d), &two.id, Some(&own("two.onnx")), now()).unwrap();
    // it goes on where it stopped, the old one in use meanwhile
    let mut step = Step::begin(&d).unwrap().unwrap();
    let wanted = step.wants(&d).unwrap();
    assert_eq!(wanted, ids.iter().rev().map(|i| commonty_photos_core::fingerprint::parse(i.as_str().unwrap()).unwrap()).collect::<Vec<_>>(), "the newest first");
    let p = image::load_from_memory(&jpeg(&[], 6)).unwrap().to_rgb8();
    step.look(&d, &wanted[0], 200, 100, &p, &mut two).unwrap();
    assert!(step.look(&d, &wanted[1], 200, 100, &p, &mut Squares::new(1, 8)).is_err(), "never another model's numbers among these");
    step.keep(&d).unwrap();
    assert_eq!((people::model(&Store(&d)).unwrap().unwrap().using, cards(&d)), (Squares::new(1, 8).id, before.clone()));
    assert_eq!(look(&d, &mut two), 6);
    let m = people::model(&Store(&d)).unwrap().unwrap();
    assert_eq!((m.using.as_str(), m.next), (two.id.as_str(), None));
    parts(&d).unwrap().of::<Held>().forget();
    assert_eq!(cards(&d), before);
    assert!(people::looked(&Store(&d), &Squares::new(1, 8).id).unwrap().is_empty());
    // off: nothing is shown or looked at, no number is left
    ask(&d, json!({ "do": "switch", "key": "people", "on": false }));
    assert!(d.photos(&json!({ "do": "people" })).is_err() && Step::begin(&d).unwrap().is_none() && in_view(&d, "search/ada").is_empty());
    assert!(Store(&d).list("photos/faces/").unwrap().iter().all(|(n, _)| n == "photos/faces/model"));
    // a look that was under way keeps nothing
    step.keep(&d).unwrap();
    assert!(people::looked(&Store(&d), &two.id).unwrap().is_empty());
    // on again: looked at anew, and the names are there
    ask(&d, json!({ "do": "switch", "key": "people", "on": true }));
    assert_eq!(look(&d, &mut two), 7);
    assert_eq!(cards(&d), before);
}

/// The threat: a program reads names without leave, or more than it was given, or numbers
#[test]
fn photos_a_program_has_names_only_with_leave_and_never_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let (d, ids) = with(dir.path(), ALL);
    let ada = ask(&d, json!({ "do": "personName", "key": key(&d, 0), "name": "Ada" }))["key"].clone();
    ask(&d, json!({ "do": "personName", "key": key(&d, 1), "name": "Bo" }));
    let say = |grant: &Grant, req: Value| match d.photos_agent(serde_json::from_value::<Request>(req).unwrap(), "p", grant, None, &mut |_| Ok(true)) { Ok(Reply::Json(v)) => Ok(v), Ok(_) => panic!(), Err(e) => Err(e) };
    let (names, hers) = (json!({ "do": "photos.people" }), json!({ "do": "photos.list", "person": ada }));
    for without in [Grant::all(), Grant::read_only()] {
        assert!(say(&without, names.clone()).is_err() && say(&without, hers.clone()).is_err());
        let all = say(&without, json!({ "do": "photos.list" })).unwrap();
        assert!(all["photos"].as_array().unwrap().len() == 7 && !all.to_string().contains("Ada"));
        assert_eq!(say(&without, json!({ "do": "photos.list", "text": "ada" })).unwrap()["photos"], json!([]), "nor by asking for a name");
    }
    let with = Grant { people: true, ..Grant::read_only() };
    let bo = say(&with, names.clone()).unwrap()[1]["id"].clone();
    // these and nothing else: no place, no likeness, no number of a face
    assert_eq!(say(&with, names.clone()).unwrap(), json!([{ "id": ada, "name": "Ada", "count": 4 }, { "id": bo, "name": "Bo", "count": 3 }]));
    assert_eq!(say(&with, hers.clone()).unwrap()["photos"].as_array().unwrap().iter().map(|p| p["id"].clone()).collect::<Vec<_>>(), [ids[3].clone(), ids[2].clone(), ids[1].clone(), ids[0].clone()]);
    // of the albums it was given alone
    let album = "a".repeat(32);
    ask(&d, json!({ "do": "albumNew", "album": album, "name": "One" }));
    ask(&d, json!({ "do": "albumAdd", "album": album, "ids": [ids[1]] }));
    let some = Grant { people: true, albums: Some(vec![album]), write: false, edit: false };
    assert_eq!(say(&some, names.clone()).unwrap(), json!([{ "id": ada, "name": "Ada", "count": 1 }]));
    assert_eq!(say(&some, hers.clone()).unwrap()["photos"].as_array().unwrap().len(), 1);
    // a person hidden, and the switch off
    ask(&d, json!({ "do": "personHide", "key": ada, "on": true }));
    assert!(!say(&with, names.clone()).unwrap().to_string().contains("Ada") && say(&with, hers).is_err());
    ask(&d, json!({ "do": "switch", "key": "people", "on": false }));
    assert!(say(&with, names).is_err());
}

/// The same in the one search: the person finds by a name, and a program only with leave for names
#[test]
fn photos_a_search_finds_by_name_for_the_person_and_for_a_program_only_with_leave() {
    use commonty_app_device::find::{find, Asked, Chip};
    let dir = tempfile::tempdir().unwrap();
    let (d, _) = with(dir.path(), ALL);
    let ada = ask(&d, json!({ "do": "personName", "key": key(&d, 0), "name": "Ada" }))["key"].clone();
    let own = |words: &str, chips: Vec<Chip>| find(&d, Asked { app: "photos".into(), words: words.into(), chips, by: "t".into(), turn: 1, ..Asked::default() }).unwrap();
    let f = own("ada", vec![]);
    let chip = || Chip { kind: "person".into(), value: "Ada".into(), n: None };
    assert_eq!((f.n, own("", vec![chip()]).n, own("photos", vec![]).chips.iter().any(|c| c.kind == "person" && c.value == "Ada" && c.n == Some(4))), (Some(4), Some(4), true), "{:?}", f.chips);
    let program = |grant: &Grant, v: Value| match d.photos_agent(serde_json::from_value::<Request>(v).unwrap(), "p", grant, None, &mut |_| Ok(true)).unwrap() { Reply::Json(v) => v, _ => panic!() };
    let (words, by_chip) = (json!({ "do": "find", "app": "photos", "words": "ada" }), json!({ "do": "find", "app": "photos", "words": "photos", "chips": [{ "kind": "person", "value": "Ada" }] }));
    for without in [Grant::all(), Grant::read_only()] {
        assert!(program(&without, words.clone())["n"] == 0 && program(&without, by_chip.clone())["n"] == 0);
        assert!(!program(&without, json!({ "do": "find", "app": "photos", "words": "photos" })).to_string().contains("Ada"));
    }
    let with = Grant { people: true, ..Grant::read_only() };
    assert!(program(&with, words)["n"] == 4 && program(&with, by_chip)["n"] == 4);
    ask(&d, json!({ "do": "personHide", "key": ada, "on": true }));
    assert_eq!((own("ada", vec![]).n, own("", vec![chip()]).n), (Some(0), Some(0)), "one hidden is named nowhere");
}

/// One month of numbers that is broken stops nothing and is made again
#[test]
fn photos_numbers_that_do_not_read_are_made_again() {
    let dir = tempfile::tempdir().unwrap();
    let (d, ids) = with(dir.path(), ALL);
    let b = Store(&d);
    let name = b.list("photos/faces/").unwrap().into_iter().map(|(n, _)| n).find(|n| n != "photos/faces/model").unwrap();
    b.update(&name, |_, a, _| Some(a.to_vec()), &mut |_| Ok(Some(b"{broken".to_vec()))).unwrap();
    assert!(look(&d, &mut Squares::new(1, 8)) > 0);
    assert_eq!(cards(&d), [(String::new(), 4), (String::new(), 3)]);
    b.update(&name, |_, a, _| Some(a.to_vec()), &mut |_| Ok(Some(b"{broken".to_vec()))).unwrap();
    ask(&d, json!({ "do": "hide", "id": ids[0] }));
    photos_people::sweep(&d).unwrap();
    photos_people::forget(&d).unwrap();
    assert_eq!(b.list("photos/faces/").unwrap().len(), 1);
}

/// The threat: a name lost by two devices at once
#[test]
fn photos_what_two_devices_say_of_people_at_once_is_all_kept() {
    let t = two();
    let ids = add(&t.laptop, ALL, 0);
    people::choose(&Store(&t.laptop), &Squares::new(1, 8).id, Some(&own("one.onnx")), now()).unwrap();
    look(&t.laptop, &mut Squares::new(1, 8));
    let heard = |d: &Device| d.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {});
    until("the other device has them, and looks at none itself", || { heard(&t.other); d_has(&t.other, 2) });
    assert!(Step::begin(&t.other).unwrap().unwrap().wants(&t.other).unwrap().is_empty());
    let ada = ask(&t.laptop, json!({ "do": "personName", "key": key(&t.laptop, 0), "name": "Ada" }))["key"].clone();
    until("the name there", || { heard(&t.other); cards(&t.other)[0].0 == "Ada" });
    // both at once, neither having heard of the other
    ask(&t.laptop, json!({ "do": "personNot", "key": ada, "ids": [ids[1]], "name": "Cy" }));
    ask(&t.other, json!({ "do": "personName", "key": ada, "name": "Ada Example" }));
    ask(&t.other, json!({ "do": "personCover", "key": ada, "id": ids[3] }));
    let all = [("Ada Example".to_string(), 3), ("Cy".to_string(), 1)];
    for d in [&t.laptop, &t.other] {
        until("both words on both", || { heard(&t.laptop); heard(&t.other); let c = cards(d); all.iter().all(|a| c.contains(a)) });
        assert_eq!(ask(d, json!({ "do": "person", "key": ada }))["cover"]["photo"], ids[3]);
    }
}
fn d_has(d: &Device, n: usize) -> bool { d.photos(&json!({ "do": "people" })).is_ok_and(|p| p["people"].as_array().unwrap().len() == n) }
