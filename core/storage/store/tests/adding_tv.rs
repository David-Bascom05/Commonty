// Letting a TV in (docs/design/tv.md, Threats): the exchange's own tests are
// adding.rs's; these are what is a TV's alone
use commonty_storage::adding::{self, tv, Ask, Asking, Kind, Offer};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::{join_mailbox_name_for, Client};
use commonty_storage::keys::FileDeviceKey;
use std::sync::Arc;
use tempfile::TempDir;

struct World {
    tmp: TempDir,
    laptop: Client,
    mailbox: Arc<MemStore>,
    code: String,
    offer: Offer,
}

fn held(seed: u8) -> FileDeviceKey {
    FileDeviceKey::from_secret([seed; 32])
}

fn world() -> World {
    let tmp = TempDir::new().unwrap();
    let (mut laptop, _) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
    laptop.attach(1, "r", "h", "box", Arc::new(MemStore::new(1 << 30)));
    laptop.put("notes.txt", b"kept").unwrap();
    laptop.save().unwrap();
    laptop.sync().unwrap();
    let offer = Offer { name: "david".into(), owner: laptop.owner() };
    World { tmp, laptop, mailbox: Arc::new(MemStore::new(1 << 20)), code: tv::new_code().unwrap(), offer }
}

impl World {
    fn asks(&self, seed: u8) -> Ask {
        tv::ask(&self.tmp.path().join(format!("tv{seed}")), &self.code, "Living room", &held(seed), self.mailbox.as_ref()).unwrap()
    }
    // up to the digits on both screens
    fn compared(&self, ask: &Ask) -> Asking {
        let m = self.mailbox.as_ref();
        tv::post_offer(&self.code, &self.offer, m).unwrap();
        let asking = tv::look(&self.code, m).unwrap().unwrap();
        tv::challenge(&self.code, &asking, m).unwrap();
        let theirs = adding::answer(ask, &tv::read_offer(&self.code, m).unwrap().unwrap(), m).unwrap().unwrap();
        assert_eq!(tv::check(&self.code, &asking, &self.offer, m).unwrap().unwrap(), theirs);
        asking
    }
}

#[test]
fn a_tv_let_in_gets_its_letter_and_the_account_no_device() {
    let w = world();
    let m = w.mailbox.as_ref();
    let before = w.laptop.devices();
    let ask = w.asks(7);
    let asking = w.compared(&ask);
    assert_eq!((asking.name.as_str(), asking.kind, asking.sign), ("Living room", Kind::Tv, commonty_storage::keys::KeySigner::public(&held(7))));
    assert_eq!(tv::letter(&ask, &w.offer, &held(7), m).unwrap(), None, "nothing before the press");
    tv::let_in(&w.code, &asking, &w.offer, b"where the boxes are", m).unwrap();
    assert_eq!(tv::letter(&ask, &w.offer, &held(7), m).unwrap().unwrap(), b"where the boxes are");
    assert_eq!(w.laptop.devices(), before);
}

#[test]
fn a_tvs_code_taken_for_a_devices_finds_no_device() {
    let mut w = world();
    let m: Arc<dyn PieceStore> = w.mailbox.clone();
    let before = w.laptop.devices();
    w.asks(7);
    // what an app from before TVs does with a code, step for step
    assert!(adding::look(&w.code, m.as_ref()).unwrap().is_none());
    assert!(m.get(&join_mailbox_name_for(&w.code).unwrap()).is_err());
    assert!(w.laptop.approve_only(&w.code, Some(m), None).is_err());
    assert_eq!(w.laptop.devices(), before);
}

#[test]
fn a_tv_under_a_devices_code_is_refused_and_a_device_under_a_tvs() {
    let w = world();
    let m = w.mailbox.as_ref();
    let device_code = adding::new_short_code().unwrap();
    adding::ask(&w.tmp.path().join("a"), Some(&device_code), "TV", Kind::Tv, &held(8), m).unwrap();
    assert!(adding::look(&device_code, m).is_err(), "a TV asking to be a device");
    // a phone that knows a TV's code finds nobody to be let in by
    let (_, shown) = adding::ask(&w.tmp.path().join("b"), Some(&w.code), "phone", Kind::Phone, &held(9), m).unwrap();
    assert_eq!(shown, w.code);
    assert!(tv::look(&w.code, m).unwrap().is_none());
}

#[test]
fn nothing_is_sent_before_there_are_digits_to_compare() {
    let w = world();
    let m = w.mailbox.as_ref();
    let ask = w.asks(7);
    tv::post_offer(&w.code, &w.offer, m).unwrap();
    let asking = tv::look(&w.code, m).unwrap().unwrap();
    tv::challenge(&w.code, &asking, m).unwrap();
    assert!(tv::let_in(&w.code, &asking, &w.offer, b"early", m).is_err());
    assert_eq!(tv::letter(&ask, &w.offer, &held(7), m).unwrap(), None);
}

#[test]
fn a_letter_changed_or_for_another_opens_nowhere() {
    let w = world();
    let m = w.mailbox.as_ref();
    let ask = w.asks(7);
    let asking = w.compared(&ask);
    let names = |m: &MemStore| m.list("").unwrap().into_iter().collect::<std::collections::BTreeSet<_>>();
    let before = names(m);
    tv::let_in(&w.code, &asking, &w.offer, b"letter", m).unwrap();
    let slot = names(m).difference(&before).next().unwrap().clone();
    let good = m.get(&slot).unwrap();
    for at in [0, 31, 32, good.len() - 1] {
        let mut bent = good.clone();
        bent[at] ^= 1;
        m.put(&slot, &bent).unwrap();
        assert!(tv::letter(&ask, &w.offer, &held(7), m).is_err(), "byte {at}");
    }
    m.put(&slot, &good).unwrap();
    assert!(tv::letter(&ask, &w.offer, &held(8), m).is_err(), "another TV's key");
    let other = Offer { owner: [9; 32], ..w.offer.clone() };
    assert!(tv::letter(&ask, &other, &held(7), m).is_err(), "another account's approval");
    // given up: nothing of it stays
    tv::withdraw(&w.code, m);
    assert!(names(m).is_empty(), "{:?}", names(m));
}

#[test]
fn a_second_tv_with_the_same_code_is_told_it_was_used() {
    let w = world();
    w.asks(7);
    let again = tv::ask(&w.tmp.path().join("tv8"), &w.code, "TV", &held(8), w.mailbox.as_ref());
    assert!(matches!(again, Err(e) if e.to_string().contains(adding::TAKEN)));
}
