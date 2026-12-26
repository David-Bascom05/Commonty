//! Game servers shown to friends: what a friend is told, who gets in, and that
//! every way it ends takes them off again. Two of the owner's devices that
//! chose at once say the same once each has the other's.

use commonty_people::item::{Item, Pass, Refused, Say, MOST_TEXT, SEALED};
use commonty_people::list::{Door, Pair, Record, State, ASK_LIFE};
use commonty_people::servers::*;
use commonty_people::{Facts, Key};
use ed25519_dalek::{Signer, SigningKey};
use proptest::prelude::*;

const T: u64 = 1_800_000_000;
const CAT: Key = [3; 32];
const DAN: Key = [4; 32];

struct World;
impl Facts for World {
    fn is_person(&self, _: &Key) -> bool {
        true
    }
    fn has_device(&self, _: &Key, _: &Key) -> bool {
        true
    }
}

fn show(m: &mut Mine, name: &str, on: bool, t: u64) {
    let c = m.choose(name, "valheim", on, t).unwrap();
    m.choices.insert(name.into(), c);
}
fn note(m: &mut Mine, who: &Key, name: &str, j: Joining) {
    m.joining.entry(name.into()).or_default().insert(hex::encode(who), j);
}
fn id(m: &Mine, name: &str) -> [u8; 32] {
    m.choices[name].shown.id().unwrap()
}
// everyone waiting is put on the list
fn let_in(m: &mut Mine, name: &str, t: u64) -> Vec<String> {
    let add = m.todo(name, &|_| true).add;
    for who in &add {
        let j = m.joining.get_mut(name).unwrap().get_mut(who).unwrap();
        (j.step, j.at) = (Step::In, t);
    }
    add
}

#[test]
fn nothing_is_shown_that_was_not_chosen_and_each_server_by_itself() {
    let mut m = Mine::default();
    assert!(m.told(&CAT).is_empty());
    show(&mut m, "midgard", true, T);
    show(&mut m, "secret", false, T);
    let told = m.told(&CAT);
    assert_eq!(told.iter().map(|s| (s.name.as_str(), s.game.as_str())).collect::<Vec<_>>(), [("midgard", "valheim")]);
    // the text holds the name, the game and the id, and nothing else
    let t = String::from_utf8(text(&told).unwrap()).unwrap();
    assert_eq!(t, format!(r#"[{{"name":"midgard","game":"valheim","id":"{}"}}]"#, told[0].id));
    show(&mut m, "midgard", false, T + 1);
    assert!(m.told(&CAT).is_empty());
}

#[test]
fn a_friend_gets_in_by_asking_and_every_end_takes_them_off() {
    let mut m = Mine::default();
    show(&mut m, "midgard", true, T);
    assert_eq!(m.todo("midgard", &|_| true), Todo::default(), "a friend who did not ask is on no list");
    let (name, j) = m.wants(&CAT, &id(&m, "midgard"), T + 1).unwrap();
    note(&mut m, &CAT, &name, j);
    assert_eq!(let_in(&mut m, "midgard", T + 2), [hex::encode(CAT)]);
    assert!(m.wants(&CAT, &id(&m, "midgard"), T + 3).is_none(), "in already");
    let take = Todo { add: vec![], take: vec![hex::encode(CAT)] };
    // no longer friends
    assert_eq!(m.todo("midgard", &|_| false), take);
    // turned off, and also on again: under another id, that the old wish does not open
    let old = id(&m, "midgard");
    let mut off = m.clone();
    show(&mut off, "midgard", false, T + 4);
    assert_eq!(off.todo("midgard", &|_| true), take);
    show(&mut off, "midgard", true, T + 5);
    assert_ne!(id(&off, "midgard"), old);
    assert_eq!(off.todo("midgard", &|_| true), take);
    assert!(off.wants(&CAT, &old, T + 6).is_none());
    // a wish for something never shown
    assert!(m.wants(&DAN, &[9; 32], T + 6).is_none());
}

#[test]
fn whom_the_owner_took_off_does_not_get_in_again_nor_hears_of_it() {
    let mut m = Mine::default();
    show(&mut m, "midgard", true, T);
    let shown = id(&m, "midgard");
    let (name, j) = m.wants(&CAT, &shown, T + 1).unwrap();
    note(&mut m, &CAT, &name, j);
    let_in(&mut m, "midgard", T + 2);
    let phone = m.clone();
    let j = m.keep_off("midgard", T + 3).unwrap();
    note(&mut m, &CAT, "midgard", j);
    assert!(m.told(&CAT).is_empty() && m.wants(&CAT, &shown, T + 4).is_none());
    assert_eq!(m.told(&DAN).len(), 1);
    // the phone, not told yet, notes something later: it stays so
    let mut late = phone;
    late.joining.get_mut("midgard").unwrap().get_mut(&hex::encode(CAT)).unwrap().at = T + 9;
    m.merge(&late);
    late.merge(&m);
    assert_eq!(m, late);
    assert!(m.told(&CAT).is_empty());
    // shown anew, to all friends
    show(&mut m, "midgard", false, T + 10);
    show(&mut m, "midgard", true, T + 11);
    assert_eq!(m.told(&CAT).len(), 1);
    assert!(m.keep_off("other", T).is_none());
}

#[test]
fn friends_again_may_join_again() {
    let mut m = Mine::default();
    show(&mut m, "midgard", true, T);
    let shown = id(&m, "midgard");
    let out = Joining { id: hex::encode(shown), step: Step::Out, at: T + 3 };
    note(&mut m, &CAT, "midgard", out);
    let mut before = m.clone();
    let (name, j) = m.wants(&CAT, &shown, T + 4).unwrap();
    note(&mut m, &CAT, &name, j);
    before.merge(&m);
    assert_eq!(before.todo("midgard", &|_| true).add, [hex::encode(CAT)]);
}

#[test]
fn what_a_stranger_could_write_is_not_taken_and_so_many_are_shown() {
    let mut m = Mine::default();
    for i in 0..MOST_SHOWN {
        show(&mut m, &format!("{i:02}{}", "x".repeat(MOST_NAME - 2)), true, T);
    }
    let all = m.told(&CAT);
    let t = text(&all).unwrap();
    assert!(t.len() <= MOST_TEXT);
    assert_eq!(parse(&t), Some(all.clone()));
    assert!(m.choose("another", "valheim", true, T).is_err());
    for name in ["", "<b>", "a b", "a/b", &"x".repeat(MOST_NAME + 1)] {
        assert!(m.choose(name, "valheim", false, T).is_err() && Mine::default().choose(name, "valheim", true, T).is_err(), "{name}");
        let bad = serde_json::to_vec(&[Shown { name: name.into(), ..all[0].clone() }]).unwrap();
        assert_eq!(parse(&bad), None, "{name}");
    }
    let many = serde_json::to_vec(&vec![all[0].clone(); MOST_SHOWN + 1]).unwrap();
    for bad in [&b"{}"[..], b"[1]", br#"[{"name":"a","game":"b","id":"00"}]"#, &many] {
        assert_eq!(parse(bad), None);
    }
}

#[test]
fn the_text_is_the_one_signed_and_the_item_no_longer_than_any() {
    let mail = crypto_box::SecretKey::from_bytes([50; 32]);
    let d = SigningKey::from_bytes(&[7; 32]);
    let key = d.verifying_key().to_bytes();
    let sign = |m: &[u8]| d.sign(m).to_bytes();
    let seal = |item: &Item, text: &[u8]| item.seal_with(text, &mail.public_key().to_bytes(), &key, &sign);
    let open = |b: &[u8]| Item::open_with(b, &[mail.to_bytes()], &[2; 32], &World, T);
    for len in [2, 700, MOST_TEXT] {
        let text = vec![b'x'; len];
        let item = Item { from: [1; 32], to: [2; 32], id: [5; 16], at: T, say: Say::Servers(*blake3::hash(&text).as_bytes()) };
        let b = seal(&item, &text).unwrap();
        assert_eq!(b.len(), SEALED);
        assert_eq!(open(&b), Ok((item, text.clone())));
        // another text than the one it names, or none
        assert!(seal(&item, b"other").is_err() && seal(&item, b"").is_err());
        let mut plain = mail.unseal(&b).unwrap();
        let at = plain.windows(len).position(|w| w == text).unwrap();
        plain[at] ^= 1;
        let again = mail.public_key().seal(&mut crypto_box::aead::OsRng, &plain).unwrap();
        assert_eq!(open(&again), Err(Refused::Malformed));
    }
    let join = Item { from: [1; 32], to: [2; 32], id: [5; 16], at: T, say: Say::Join([8; 32]) };
    assert_eq!(open(&seal(&join, b"").unwrap()), Ok((join, vec![])));
    assert!(seal(&join, b"x").is_err());
    let much = vec![b'x'; MOST_TEXT + 1];
    assert!(seal(&Item { say: Say::Servers(*blake3::hash(&much).as_bytes()), ..join }, &much).is_err());
}

#[test]
fn only_a_friend_is_heard_and_nothing_from_before_an_end() {
    let pair = Pair { me: [2; 32], them: [1; 32], secret: [9; 32] };
    let friend = Record { state: State::Friend, floor: T, theirs: Some([6; 32]), ..Record::default() };
    let item = Item { from: [1; 32], to: [2; 32], id: [5; 16], at: T + 1, say: Say::Join([8; 32]) };
    assert!(friend.heeds(pair, &item, Door::Pass, T + 1));
    assert!(!friend.heeds(pair, &item, Door::Stamp, T + 1));
    assert!(!friend.heeds(pair, &Item { at: T, ..item }, Door::Pass, T + 1), "from before");
    assert!(!friend.heeds(pair, &item, Door::Pass, T + 2 * ASK_LIFE), "too old");
    assert!(!friend.heeds(pair, &Item { from: [7; 32], ..item }, Door::Pass, T + 1));
    for state in [State::Nothing, State::Wants, State::Asked, State::Declined, State::Removed, State::Blocked] {
        let r = Record { state, ..friend.clone() };
        assert!(!r.heeds(pair, &item, Door::Pass, T + 1) && r.tell(pair, Say::Join([8; 32]), T).is_none(), "{state:?}");
    }
    // and it changes nothing between the two
    assert_eq!(friend.receive(pair, &item, Door::Pass, Default::default(), T + 1), None);
    assert!(friend.tell(pair, Say::Join([8; 32]), T).is_some_and(|s| s.with == commonty_people::list::With::Pass(Pass([6; 32]))));
}

proptest! {
    // whatever two devices did, in whatever order each heard of the other
    #[test]
    fn two_devices_come_to_the_same(steps in proptest::collection::vec((0usize..2, 0u8..5, 0u8..2, 0u64..4), 1..30)) {
        let mut d = [Mine::default(), Mine::default()];
        for (i, (on, what, who, t)) in steps.into_iter().enumerate() {
            let (t, who) = (T + t + i as u64 / 4, if who == 0 { CAT } else { DAN });
            match what {
                0 => show(&mut d[on], "s", true, t),
                1 => show(&mut d[on], "s", false, t),
                2 => if let Some(c) = d[on].choices.get("s").cloned() {
                    if let Some((n, j)) = d[on].wants(&who, &c.shown.id().unwrap(), t) { note(&mut d[on], &who, &n, j) }
                    let_in(&mut d[on], "s", t);
                },
                3 => if let Some(j) = d[on].keep_off("s", t) { note(&mut d[on], &who, "s", j) },
                _ => { let other = d[1 - on].clone(); d[on].merge(&other) }
            }
        }
        let [mut a, mut b] = d;
        let first = a.clone();
        a.merge(&b);
        b.merge(&first);
        prop_assert_eq!(&a, &b);
        let again = a.clone();
        a.merge(&again);
        prop_assert_eq!(&a, &b);
        if a.choices.get("s").is_none_or(|c| !c.on) {
            prop_assert!(a.told(&CAT).is_empty() && a.todo("s", &|_| true).add.is_empty());
        }
    }
}
