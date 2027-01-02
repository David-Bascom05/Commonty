//! `photos.edit`'s "portrait" (photos.md, Portrait: the spec): the same edit the
//! tab makes, people by their number, and nothing set by hand that was found.
use commonty_photos_core::{found::Person, recipe::Recipe};
use commonty_photos_render::{ask::{ask, Seen}, RgbImage};
use commonty_photos_testing::madeup::{make, Look};
use serde_json::{json, Value};
use std::cell::Cell;

struct Photo { img: RgbImage, people: Vec<Person>, looked: Cell<u32> }
impl Seen for Photo {
    fn picture(&self) -> Result<&RgbImage, String> { Ok(&self.img) }
    fn people(&self) -> Result<Vec<Person>, String> { self.looked.set(self.looked.get() + 1); Ok(self.people.clone()) }
}
// one made-up face, said to be two people
fn photo() -> Photo {
    let m = make(&Look { spots: 1.0, ..Look::default() });
    Photo { img: RgbImage::from_raw(m.width as u32, m.height as u32, m.rgb).unwrap(), people: vec![m.found.people[0].clone(), m.found.people[0].clone()], looked: Cell::new(0) }
}
fn asked(r: &mut Recipe, p: &Photo, v: Value) -> Result<Value, String> { ask(r, json!({ "portrait": v }).as_object().unwrap(), p).map(|mut m| m.remove("portrait").unwrap()) }

#[test]
fn a_person_is_set_by_number_and_the_rest_stays() {
    let (p, mut r) = (photo(), Recipe::default());
    assert_eq!(asked(&mut r, &p, json!([{ "person": 2, "skin": { "smooth": 30 }, "eyes": { "under": { "left": 20 } } }])).unwrap(),
        json!([{ "person": 2, "skin": { "smooth": 30 }, "eyes": { "under": { "left": 20, "right": 0 } } }]));
    assert_eq!(p.looked.get(), 1);
    // what the edit has of a person is used again: nobody is looked for twice
    let said = asked(&mut r, &p, json!([{ "person": 2, "teeth": { "white": 10 }, "eyes": { "under": null } }])).unwrap();
    assert_eq!((said, p.looked.get()), (json!([{ "person": 2, "skin": { "smooth": 30 }, "teeth": { "white": 10 } }]), 1));
    let all = asked(&mut r, &p, json!([{ "person": "all", "auto": 50, "skin": { "smooth": 5 } }, { "hold": [{ "r": 0.02, "at": [[0.5, 0.5]] }] }])).unwrap();
    assert!(all.as_array().unwrap().len() == 2 && all[0]["skin"]["smooth"] == 5 && all[0]["teeth"]["white"] == 20, "{all}");
    let kept = &r.tool("portrait").unwrap().set;
    assert!(!kept["people"][0]["marks"].as_array().unwrap().is_empty(), "the blemishes found are kept with the edit");
    assert!(all[0].get("marks").is_none() && all[0].get("found").is_none() && kept["hold"][0]["r"] == 0.02);
    // all back at 0: nothing of anyone stays in the edit
    let none = json!([{ "person": "all", "skin": { "smooth": 0, "blemishes": 0, "even": 0, "shine": 0 }, "eyes": { "under": 0, "whites": 0, "iris": 0, "red": 0 }, "teeth": { "white": 0 } }]);
    assert_eq!(asked(&mut r, &p, none).unwrap(), json!([]));
    assert!(r.is_empty());
}

#[test]
fn what_cannot_be_done_is_refused_and_changes_nothing() {
    let p = photo();
    for bad in [json!({}), json!([]), json!([{ "skin": { "smooth": 1 } }]), json!([{ "person": 0, "skin": { "smooth": 1 } }]), json!([{ "person": 3, "skin": { "smooth": 1 } }]), json!([{ "person": "Anna", "skin": { "smooth": 1 } }]),
        json!([{ "person": 1, "found": {} }]), json!([{ "person": 1, "marks": [[0.5, 0.5, 0.01]] }]), json!([{ "person": 1, "auto": 101 }]), json!([{ "person": 1, "skin": { "smooth": 101 } }]), json!([{ "person": 1, "nose": { "hook": 1 } }]),
        json!([{ "person": 1, "spots": [[5, 5, 0.1]] }])] {
        let mut r = Recipe::default();
        assert!(asked(&mut r, &p, bad.clone()).is_err() && r.is_empty(), "{bad}");
    }
    let nobody = Photo { people: vec![], ..photo() };
    assert!(asked(&mut Recipe::default(), &nobody, json!([{ "person": "all", "auto": 50 }])).unwrap_err().contains("nobody"));
}

// a ready shape is its sliders, what is named beside it counts over it, and a
// push is a list as the other brushes are
#[test]
fn a_ready_shape_and_a_push_are_asked_for() {
    let (p, mut r) = (photo(), Recipe::default());
    let said = asked(&mut r, &p, json!([{ "person": 1, "shape": { "name": "slim", "much": 50 }, "body": { "waist": -5 }, "push": [{ "r": 0.1, "at": [[0.4, 0.5], [0.45, 0.5]] }] }])).unwrap();
    assert_eq!((&said[0]["body"]["waist"], &said[0]["body"]["arms"], said[0]["push"][0]["at"].as_array().map(Vec::len), said[0].get("shape")), (&json!(-5), &json!(-25), Some(2), None));
    assert!(asked(&mut r, &p, json!([{ "person": 1, "shape": "tall" }])).is_err());
    let said = asked(&mut r, &p, json!([{ "person": 1, "shape": "none", "push": [] }])).unwrap();
    assert_eq!(said, json!([]));
    assert!(r.is_empty());
}
