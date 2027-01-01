//! What People keeps: names outlive every model, numbers outlive nothing
use commonty_photos_people::shown::Found;
use commonty_photos_people::{Place, Spot};
use commonty_photos_store::{people, Blobs};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

#[derive(Default)]
struct Mem(Mutex<BTreeMap<String, Vec<u8>>>);
impl Blobs for Mem {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap().get(name).cloned().ok_or_else(|| "no such file".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.lock().unwrap().insert(name.into(), bytes.to_vec()); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.lock().unwrap().remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), format!("{}", v.len()))).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}
impl Mem {
    fn holds(&self, what: &str) -> bool { self.0.lock().unwrap().iter().any(|(k, v)| k.contains(what) || String::from_utf8_lossy(v).contains(what)) }
}

const ADA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
fn model(n: u8) -> String { hex::encode([n; 32]) }
fn photo(n: u8) -> String { hex::encode([0x40 + n; 32]) }
fn face(seed: f32) -> Found {
    let v: Vec<f32> = (0..512).map(|i| ((i as f32 + 1.0) * seed).sin()).collect();
    let long = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    Found { place: Place { x: 0.25, y: 0.3, w: 0.1, h: 0.123 }, clear: 0.8, numbers: v.iter().map(|x| x / long).collect(), clothes: vec![0.6, 0.8] }
}
fn named(b: &Mem) {
    people::say(b, |p| {
        p.is(ADA, &[Spot { photo: photo(1), place: face(1.0).place }], 5);
        p.rename(ADA, "Ada", 5)
    }).unwrap();
}

#[test]
fn faces_come_back_as_they_were_kept_as_near_as_matters() {
    let b = Mem::default();
    let (one, two) = (face(1.0), face(2.0));
    people::keep(&b, &model(1), 24300, &[(photo(1), vec![one.clone(), two.clone()]), (photo(2), vec![])]).unwrap();
    people::keep(&b, &model(1), 24301, &[(photo(3), vec![two.clone()])]).unwrap();
    let got = people::faces(&b, &model(1)).unwrap();
    assert_eq!(got.keys().cloned().collect::<BTreeSet<_>>(), people::looked(&b, &model(1)).unwrap());
    assert!(got[&photo(2)].is_empty() && got[&photo(1)].len() == 2);
    let like = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    let back = &got[&photo(1)][0];
    assert!(like(&back.numbers, &one.numbers) > 0.999 && (like(&back.numbers, &two.numbers) - like(&one.numbers, &two.numbers)).abs() < 0.01);
    assert!((back.place.h - 0.123).abs() < 0.001 && (back.clear - 0.8).abs() < 0.01 && (back.clothes[1] - 0.8).abs() < 0.01);
    assert!(people::faces(&b, "../../o/x").is_err() && people::keep(&b, "", 1, &[]).is_err());
}

/// The threat: numbers left after a photo is gone or the switch is off
#[test]
fn a_photo_that_goes_takes_its_numbers_and_the_switch_takes_them_all() {
    let b = Mem::default();
    people::choose(&b, &model(1), None, 1).unwrap();
    people::choose(&b, &model(2), None, 2).unwrap();
    for m in [1, 2] {
        people::keep(&b, &model(m), 24300, &[(photo(1), vec![face(1.0)]), (photo(2), vec![face(2.0)])]).unwrap();
        people::keep(&b, &model(m), 24301, &[(photo(3), vec![face(1.0)])]).unwrap();
    }
    // (one that does not read holds who knows what, and goes too)
    b.put(&format!("photos/faces/{}/24302", model(1)), b"{broken").unwrap();
    named(&b);
    people::sweep(&b, &|p| *p == photo(1)).unwrap();
    assert!(!b.holds(&photo(2)) && !b.holds(&photo(3)) && !b.holds("24301") && !b.holds("broken"));
    assert_eq!(people::looked(&b, &model(2)).unwrap().len(), 1);
    // off: no number stays, and the names do, for when it is on again
    people::clear(&b).unwrap();
    assert!(b.list("photos/faces/").unwrap().iter().all(|(n, _)| n == "photos/faces/model"));
    assert_eq!(people::read(&b).unwrap().name(ADA), "Ada");
    // and what was said of a photo goes with it for good
    people::forget(&b, &BTreeSet::from([photo(1)])).unwrap();
    assert!(!b.holds(&photo(1)));
}

/// The threat: a name lost by a change of model; numbers of two models compared
#[test]
fn another_model_takes_over_when_it_has_seen_all_and_the_names_stay() {
    let b = Mem::default();
    named(&b);
    people::choose(&b, &model(1), None, 1).unwrap();
    people::keep(&b, &model(1), 24300, &[(photo(1), vec![face(1.0)])]).unwrap();
    people::choose(&b, &model(2), None, 2).unwrap();
    let m = people::model(&b).unwrap().unwrap();
    assert_eq!((m.using, m.next), (model(1), Some(model(2))), "the old one is in use meanwhile");
    people::tidy(&b).unwrap();
    people::keep(&b, &model(2), 24300, &[(photo(1), vec![face(3.0)])]).unwrap();
    assert_eq!(people::faces(&b, &model(1)).unwrap()[&photo(1)].len(), 1);
    // one chosen and given up again does not take over
    people::take_over(&b, &model(3), 3).unwrap();
    assert_eq!(people::model(&b).unwrap().unwrap().using, model(1));
    people::take_over(&b, &model(2), 4).unwrap();
    let m = people::model(&b).unwrap().unwrap();
    assert_eq!((m.using, m.next), (model(2), None));
    assert!(people::faces(&b, &model(1)).unwrap().is_empty() && !people::faces(&b, &model(2)).unwrap().is_empty());
    assert_eq!(people::read(&b).unwrap().name(ADA), "Ada");
    // back to the one in use while another was to come: that one's go
    people::choose(&b, &model(5), None, 5).unwrap();
    people::choose(&b, &model(2), None, 6).unwrap();
    assert_eq!(people::model(&b).unwrap().unwrap().next, None);
    // what is known of a person's own file goes with it
    let own = people::Own { name: "mine.onnx".into(), surely: 0.6, maybe: 0.5 };
    people::choose(&b, &model(6), Some(&own), 7).unwrap();
    assert_eq!(people::model(&b).unwrap().unwrap().own[&model(6)], own);
    people::choose(&b, &model(2), None, 8).unwrap();
    assert!(people::model(&b).unwrap().unwrap().own.is_empty());
}

/// A name must not seem never to have been given because it could not be read
#[test]
fn a_record_that_does_not_read_is_an_error_and_left_as_it_is() {
    let b = Mem::default();
    named(&b);
    let name = format!("photos/people/{ADA}");
    b.put(&name, b"[]").unwrap();
    assert!(people::read(&b).is_err());
    assert!(people::say(&b, |p| { p.rename(ADA, "Bo", 9) }).is_err());
    assert_eq!(b.get(&name).unwrap(), b"[]");
}
