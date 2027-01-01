//! What the page shows follows each word at once, and comes to the same when all is worked out anew
use commonty_photos_people::group::Limits;
use commonty_photos_people::said::People;
use commonty_photos_people::shown::{events, Found, Looked, Shown};
use commonty_photos_people::Place;
use std::collections::BTreeSet;

const LIMITS: Limits = Limits { surely: 0.5, maybe: 0.35 };

fn place(k: usize) -> Place {
    Place { x: 0.1 + 0.3 * k as f32, y: 0.2, w: 0.1, h: 0.15 }
}
/// Two people in each of eight photos, and a third in the last four
fn photos() -> Vec<Looked> {
    (0..8).map(|n| {
        let faces = (0..if n < 4 { 2 } else { 3 }).map(|k| {
            let mut v = vec![0.0; 16];
            (v[k], v[8 + n]) = (0.95, 0.312);
            Found { place: place(k), clear: 0.5 + n as f32 * 0.01, numbers: v, clothes: Vec::new() }
        }).collect();
        Looked { photo: format!("p{n}"), taken: n as i64 * 86_400, at: None, faces }
    }).collect()
}
fn worked(said: &People) -> Shown {
    Shown::of(&photos(), said, LIMITS, &mut || true).unwrap()
}
/// As sets, whatever the order
fn sets(s: &Shown) -> BTreeSet<(Option<String>, BTreeSet<usize>)> {
    s.groups.iter().map(|g| (g.who.clone(), g.faces.iter().copied().collect())).collect()
}

#[test]
fn each_word_shows_at_once_what_working_it_all_out_gives() {
    let mut said = People::default();
    let mut s = worked(&said);
    assert_eq!(s.groups.iter().map(|g| s.photos(g).len()).collect::<Vec<_>>(), [8, 8, 4]);
    // a name for a whole group is tied to its faces
    let key = s.key(&s.groups[0]);
    said.is("ada", &s.tied(s.group(&key).unwrap()), 1);
    said.rename("ada", "Ada", 1).unwrap();
    s.follow(&said);
    assert_eq!(s.photos(s.group("ada").unwrap()).len(), 8);
    assert_eq!(sets(&s), sets(&worked(&said)));
    // not this person, in two photos
    let of = s.faces_in(s.group("ada").unwrap(), &BTreeSet::from(["p1".into(), "p2".into()]));
    assert_eq!(of.len(), 2);
    said.is_not("ada", &of, 2);
    s.follow(&said);
    assert_eq!(s.photos(s.group("ada").unwrap()).len(), 6);
    assert_eq!(sets(&s), sets(&worked(&said)));
    // those two are somebody else
    said.is("bo", &of, 3);
    s.follow(&said);
    assert_eq!(s.photos(s.group("bo").unwrap()).len(), 2);
    assert_eq!(sets(&s), sets(&worked(&said)));
    // and after all the same
    said.join("ada", "bo", 4).unwrap();
    s.follow(&said);
    assert!(s.group("bo").is_none());
    assert_eq!(s.photos(s.group("ada").unwrap()).len(), 8);
    assert_eq!(sets(&s), sets(&worked(&said)));
}

/// The threat: a name lost by a change of model
#[test]
fn another_model_with_other_numbers_gives_the_same_people_their_names() {
    let mut said = People::default();
    let s = worked(&said);
    for (k, name) in ["Ada", "Bo", "Cy"].iter().enumerate() {
        said.is(name, &s.tied(&s.groups[k]), 1);
        said.rename(name, name, 1).unwrap();
    }
    // numbers of another length, places a little beside, and a face it does not find
    let mut other = photos();
    for p in &mut other {
        for (k, f) in p.faces.iter_mut().enumerate() {
            f.numbers = (0..5).map(|i| f32::from(u8::from(i == 4 - k))).collect();
            f.place.x += 0.01;
            f.place.w *= 1.1;
        }
    }
    other[6].faces.pop();
    let n = Shown::of(&other, &said, LIMITS, &mut || true).unwrap();
    let now = worked(&said);
    for name in ["Ada", "Bo", "Cy"] {
        assert_eq!(n.photos(n.group(name).unwrap()), now.photos(now.group(name).unwrap()), "{name}");
    }
    assert!(n.lost["Cy"].contains("p6"));
}

#[test]
fn a_photo_that_is_hidden_is_in_no_group_and_no_question() {
    let mut said = People::default();
    let mut s = worked(&said);
    said.is("ada", &s.tied(&s.groups[0]), 1);
    s.follow(&said);
    let (a, b) = (s.key(&s.groups[1]), s.key(&s.groups[2]));
    s.questions = vec![(a, b)];
    s.without(&|p| ["p0", "p7"].contains(&p.as_str()));
    assert_eq!(s.groups.iter().map(|g| s.photos(g).len()).collect::<Vec<_>>(), [6, 6, 3]);
    assert!(!format!("{s:?}").contains("p7") && !format!("{s:?}").contains("p0"));
    assert!(s.questions.iter().all(|(a, b)| s.group(a).is_some() && s.group(b).is_some()) && s.questions.len() == 1);
    // and no word said of it brings it back
    s.follow(&said);
    assert!(!format!("{s:?}").contains("p7"));
}

#[test]
fn an_event_ends_with_a_pause_a_journey_or_the_day() {
    let at = |taken: i64, at| Looked { photo: String::new(), taken: taken * 3600, at, faces: vec![] };
    let london = Some((51.5, -0.1));
    let of = |p: &[Looked]| events(p);
    let e = of(&[at(10, london), at(12, None), at(14, Some((51.51, -0.12))), at(15, Some((48.8, 2.3))), at(20, None)]);
    assert_eq!((e[0] == e[1], e[1] == e[2], e[2] == e[3], e[3] == e[4]), (true, true, false, false));
    let long: Vec<Looked> = (0..30).map(|h| at(h, None)).collect();
    assert!(of(&long)[0] != of(&long)[29]);
    assert_eq!(of(&[at(10, None), at(9, None)]).iter().collect::<BTreeSet<_>>().len(), 1, "in any order");
}
