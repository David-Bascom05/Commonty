//! What the person said holds: past a change of model, two devices at once, joining and parting
use commonty_photos_people::said::{named, People, Person};
use commonty_photos_people::{Place, Spot};

fn at(photo: &str, x: f32) -> Spot {
    Spot { photo: photo.into(), place: Place { x, y: 0.3, w: 0.1, h: 0.15 } }
}
fn joined(base: &People, a: &People, b: &People) -> People {
    let none = Person::default();
    let mut out = People::default();
    for id in a.0.keys().chain(b.0.keys()) {
        let p = match (a.0.get(id), b.0.get(id)) {
            (Some(x), Some(y)) => {
                let (ab, ba) = (Person::join(base.0.get(id), x.clone(), y.clone()), Person::join(base.0.get(id), y.clone(), x.clone()));
                assert_eq!(ab, ba, "the same whichever way round");
                ab
            }
            (x, y) => x.or(y).unwrap_or(&none).clone(),
        };
        out.0.insert(id.clone(), p);
    }
    out
}

/// The threat: a name lost by a change of model
#[test]
fn a_name_stays_on_its_face_when_another_model_finds_it_a_little_beside_or_not_at_all() {
    let mut p = People::default();
    p.is("ada", &[at("one", 0.2), at("two", 0.5)], 10);
    p.is("bo", &[at("one", 0.32)], 10);
    p.rename("ada", " Ada\n Example ", 10).unwrap();
    // the new model finds them in another order, a little beside and larger
    let other = [Place { x: 0.33, y: 0.31, w: 0.11, h: 0.14 }, Place { x: 0.7, y: 0.1, w: 0.1, h: 0.1 }, Place { x: 0.19, y: 0.28, w: 0.12, h: 0.17 }];
    let (w, lost) = p.words(&"one".into(), &other);
    assert_eq!((w[0].who.as_deref(), w[1].who.as_deref(), w[2].who.as_deref()), (Some("bo"), None, Some("ada")));
    assert!(lost.is_empty());
    // and does not find the other at all: the person is in that photo all the same
    assert_eq!(p.words(&"two".into(), &[]).1, ["ada"]);
    assert_eq!(p.name("ada"), "Ada Example");
    assert_eq!(named(&"x".repeat(500)).len(), 100);
}

/// The threat: a name lost by two devices at once
#[test]
fn what_two_devices_say_at_once_is_all_kept_and_of_one_thing_the_later() {
    let mut base = People::default();
    base.is("ada", &[at("one", 0.2), at("old", 0.2)], 10);
    base.rename("ada", "Ada", 10).unwrap();
    let (mut a, mut b) = (base.clone(), base.clone());
    a.rename("ada", "Ada E", 20).unwrap();
    a.is("ada", &[at("two", 0.1)], 20);
    a.forget(&|p| p == "old");
    b.hide_person("ada", true, 21).unwrap();
    b.is("ada", &[at("three", 0.1)], 21);
    b.is("bo", &[at("one", 0.6)], 21);
    let all = joined(&base, &a, &b);
    assert_eq!(all.name("ada"), "Ada E");
    assert!(all.hidden("ada"));
    let photos: Vec<&str> = all.0["ada"].faces.values().map(|f| f.spot.photo.as_str()).collect();
    assert_eq!(photos, ["one", "three", "two"], "what is gone stays gone, and all else is there");
    assert_eq!(all.0["bo"].faces.len(), 1);
    // both name somebody: the later, by a clock that goes wrong too
    let (mut a, mut b) = (base.clone(), base.clone());
    a.rename("ada", "First", 30).unwrap();
    b.rename("ada", "Second", 31).unwrap();
    assert_eq!(joined(&base, &a, &b).name("ada"), "Second");
    b.rename("ada", "Third", 5).unwrap();
    assert_eq!(joined(&base, &a, &b).name("ada"), "Third");
}

#[test]
fn another_persons_face_is_the_last_who_was_said_and_not_this_person_is_never_forgotten() {
    let mut p = People::default();
    p.is("ada", &[at("one", 0.2)], 10);
    p.is("bo", &[at("one", 0.21)], 11);
    let who = |p: &People| p.words(&"one".into(), &[at("one", 0.2).place]).0.remove(0);
    assert_eq!(who(&p).who.as_deref(), Some("bo"));
    p.is_not("bo", &[at("one", 0.2)], 12);
    assert_eq!(who(&p).who.as_deref(), Some("ada"), "what was said before of another holds again");
    p.is_not("ada", &[at("one", 0.2)], 12);
    assert_eq!((who(&p).who, who(&p).not.len()), (None, 2));
    // said again, it is so, in the same second too
    p.is("ada", &[at("one", 0.2)], 12);
    assert_eq!(who(&p).who.as_deref(), Some("ada"));
}

#[test]
fn two_joined_are_one_with_all_that_was_said_of_both_and_can_be_parted_again() {
    let mut p = People::default();
    p.is("a", &[at("one", 0.2)], 1);
    p.is("b", &[at("two", 0.2)], 1);
    p.is("c", &[at("three", 0.2)], 1);
    p.rename("b", "Bo", 2).unwrap();
    p.part("a", "b", 3).unwrap();
    assert_eq!(p.apart().len(), 1);
    p.join("a", "b", 4).unwrap();
    p.join("c", "a", 5).unwrap();
    assert!(p.apart().is_empty());
    assert_eq!((p.root("b").as_str(), p.name("c").as_str(), p.all().len()), ("c", "Bo", 1));
    assert_eq!(p.words(&"two".into(), &[at("two", 0.2).place]).0[0].who.as_deref(), Some("c"));
    p.hide_person("b", true, 6).unwrap();
    assert!(p.hidden("a"));
    p.hide_person("a", false, 7).unwrap();
    assert!(!p.hidden("b"));
    assert!(p.part("a", "c", 8).is_err());
    let mut back = p.clone();
    back.unjoin("a", 9).unwrap();
    assert_eq!((back.root("b").as_str(), back.root("c").as_str(), back.name("a").as_str(), back.name("c").as_str()), ("a", "c", "Bo", ""));
    // two devices that join them each the other way: one person, and no endless walk
    let (mut x, mut y) = (People::default(), People::default());
    for q in [&mut x, &mut y] {
        q.is("a", &[at("one", 0.2)], 1);
        q.is("b", &[at("two", 0.2)], 1);
    }
    let base = x.clone();
    x.join("a", "b", 2).unwrap();
    y.join("b", "a", 2).unwrap();
    let mut both = joined(&base, &x, &y);
    assert_eq!((both.root("a"), both.root("b")), ("a".into(), "a".into()));
    both.is("d", &[at("four", 0.2)], 3);
    both.join("d", "b", 4).unwrap();
    assert_eq!(both.all().len(), 1);
}

#[test]
fn a_photo_that_is_gone_leaves_nothing_said_of_it() {
    let mut p = People::default();
    p.is("ada", &[at("one", 0.2), at("two", 0.2)], 1);
    p.show_as("ada", at("one", 0.2), 1).unwrap();
    p.forget(&|x| x == "one");
    assert!(!serde_json::to_string(&p.0).unwrap().contains("one"));
    assert_eq!(p.0["ada"].faces.len(), 1);
}
