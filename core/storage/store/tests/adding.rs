// Adding a device with a number to compare on both screens
// (docs/design/accounts.md, Adding a device): one test for each threat
use commonty_storage::adding::{self, Kind, Offer};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join_as, Client};
use commonty_storage::keys::{DeviceKey, FileDeviceKey};
use std::io;
use std::sync::Arc;
use tempfile::TempDir;

/// The mailbox as the users Worker keeps it: each name written once
struct Once(MemStore);

impl PieceStore for Once {
    fn put(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        if self.0.get(name).is_ok() {
            return Err(io::Error::other("already written"));
        }
        self.0.put(name, bytes)
    }
    fn get(&self, name: &str) -> io::Result<Vec<u8>> {
        self.0.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> io::Result<Vec<u8>> {
        self.0.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> io::Result<bool> {
        self.0.exists(name)
    }
    fn delete(&self, name: &str) -> io::Result<()> {
        self.0.delete(name)
    }
    fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        self.0.list(prefix)
    }
    fn free(&self) -> io::Result<u64> {
        self.0.free()
    }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> io::Result<Vec<String>> {
        self.0.list_page(prefix, after, limit)
    }
    fn space(&self) -> io::Result<(u64, u64)> {
        self.0.space()
    }
    fn disks(&self) -> io::Result<Vec<(u64, u64, u64, bool)>> {
        self.0.disks()
    }
    fn takes_checkpoints(&self) -> io::Result<bool> {
        self.0.takes_checkpoints()
    }
    commonty_storage::no_retention!();
}

struct World {
    tmp: TempDir,
    laptop: Client,
    boxed: Arc<MemStore>,
    mailbox: Arc<Once>,
    code: String,
    offer: Offer,
}

fn held(seed: u8) -> Arc<dyn DeviceKey> {
    Arc::new(FileDeviceKey::from_secret([seed; 32]))
}

fn world() -> World {
    let tmp = TempDir::new().unwrap();
    let boxed = Arc::new(MemStore::new(1 << 30));
    let (mut laptop, _) = Client::init(&tmp.path().join("laptop"), "laptop").unwrap();
    laptop.attach(1, "r", "h", "box", boxed.clone());
    laptop.put("notes.txt", b"kept").unwrap();
    laptop.save().unwrap();
    laptop.sync().unwrap();
    let mailbox = Arc::new(Once(MemStore::new(1 << 20)));
    let code = adding::new_short_code().unwrap();
    let offer = Offer { name: "david".into(), owner: laptop.owner() };
    adding::post_offer(&code, &offer, mailbox.as_ref()).unwrap();
    World { tmp, laptop, boxed, mailbox, code, offer }
}

impl World {
    fn connect(&self) -> impl Fn(&BoxRec, commonty_storage::client::Access) -> Option<Arc<dyn PieceStore>> + '_ {
        |_, _| Some(self.boxed.clone() as Arc<dyn PieceStore>)
    }
}

#[test]
fn the_short_code_is_16_letters_and_digits_and_catches_a_typo() {
    let code = adding::new_short_code().unwrap();
    assert_eq!(code.len(), 19, "{code}");
    assert!(adding::is_short_code(&code));
    assert!(adding::is_short_code(&code.to_lowercase().replace('-', " ")));
    assert!(!adding::is_short_code(&code[..14]));
    // The check is one byte: of any 256 mistypes one passes it, so one
    // mistype says nothing (it failed one run in 256). Every one-letter
    // mistype of the first place, over 64 codes, about 2,000: about 8 pass,
    // and more than 40 is beyond chance (and what a check that caught
    // nothing would let through by the hundred)
    const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let (mut tried, mut passed) = (0, 0);
    for _ in 0..64 {
        let code = adding::new_short_code().unwrap();
        for c in ALPHABET.chars().filter(|c| !code.starts_with(*c)) {
            tried += 1;
            passed += adding::is_short_code(&format!("{c}{}", &code[1..])) as usize;
        }
    }
    assert_eq!(tried, 64 * 31);
    assert!(passed <= 40, "{passed} of {tried} mistypes passed the check");
}

#[test]
fn both_screens_show_the_same_digits_and_the_device_joins() {
    let mut w = world();
    let mailbox = w.mailbox.clone();
    let m: &dyn PieceStore = mailbox.as_ref();
    let offer = adding::read_offer(&w.code, m).unwrap().unwrap();
    assert_eq!(offer, w.offer);
    let dir = w.tmp.path().join("phone");
    let key = held(9);
    assert!(adding::look(&w.code, m).unwrap().is_none(), "nobody has asked");
    let (ask, _) = adding::ask(&dir, Some(&w.code), "Pixel 9", Kind::Phone, key.as_ref(), m).unwrap();
    assert_eq!(adding::answer(&ask, &offer, m).unwrap(), None, "no number of theirs yet");
    let asking = adding::look(&w.code, m).unwrap().unwrap();
    assert_eq!((asking.name.as_str(), asking.kind, asking.older()), ("Pixel 9", Kind::Phone, false));
    assert_eq!(adding::check(&w.code, &asking, &w.offer, m).unwrap(), None);
    adding::challenge(&w.code, &asking, m).unwrap();
    let phone_digits = adding::answer(&ask, &offer, m).unwrap().unwrap();
    let laptop_digits = adding::check(&w.code, &asking, &w.offer, m).unwrap().unwrap();
    assert_eq!(phone_digits, laptop_digits);
    assert_eq!(phone_digits.len(), 7);

    // nothing is let in before the press
    let owner = w.laptop.owner();
    assert!(finish_join_as(&dir, key.clone(), m, &w.connect(), Some(owner)).is_err());
    assert!(w.laptop.account().member(&key.public()).is_none());
    w.laptop.approve_only(&w.code, Some(w.mailbox.clone()), Some(asking.sign)).unwrap();
    let (phone, _) = finish_join_as(&dir, key.clone(), m, &w.connect(), Some(owner)).unwrap();
    assert_eq!(phone.get("notes.txt").unwrap(), b"kept");
    assert!(w.mailbox.list("").unwrap().is_empty(), "{:?}", w.mailbox.list(""));
}

#[test]
fn a_second_phone_with_the_same_code_is_told_it_was_used() {
    let w = world();
    let m: &dyn PieceStore = w.mailbox.as_ref();
    adding::ask(&w.tmp.path().join("a"), Some(&w.code), "first", Kind::Phone, held(9).as_ref(), m).unwrap();
    let err = adding::ask(&w.tmp.path().join("b"), Some(&w.code), "second", Kind::Phone, held(10).as_ref(), m)
        .err()
        .unwrap();
    assert!(err.to_string().contains(adding::TAKEN), "{err}");
    assert_eq!(adding::look(&w.code, m).unwrap().unwrap().name, "first");
}

#[test]
fn a_request_put_in_place_of_the_one_shown_is_not_approved_and_the_phone_is_told() {
    let mut w = world();
    let mailbox = w.mailbox.clone();
    let m: &dyn PieceStore = mailbox.as_ref();
    let dir = w.tmp.path().join("phone");
    let (ask, _) = adding::ask(&dir, Some(&w.code), "phone", Kind::Phone, held(9).as_ref(), m).unwrap();
    let shown = adding::look(&w.code, m).unwrap().unwrap();
    // someone who saw the code takes the request away and puts theirs there
    adding::withdraw(&w.code, m);
    adding::post_offer(&w.code, &w.offer, m).unwrap();
    let thief = held(66);
    adding::ask(&w.tmp.path().join("thief"), Some(&w.code), "phone", Kind::Phone, thief.as_ref(), m).unwrap();
    let err = w.laptop.approve_only(&w.code, Some(w.mailbox.clone()), Some(shown.sign)).unwrap_err();
    assert!(err.to_string().contains("took the place"), "{err}");
    assert!(w.laptop.account().member(&thief.public()).is_none());
    let err = adding::answer(&ask, &w.offer, m).unwrap_err();
    assert!(err.to_string().contains(adding::TAKEN), "{err}");
}

#[test]
fn a_thief_between_the_two_cannot_make_the_digits_agree() {
    // the thief has the code: a mailbox of their own on each side, the phone
    // talking to one and the laptop to the other
    let w = world();
    let mut agreed = 0;
    for i in 0..40u8 {
        let toward_phone = Once(MemStore::new(1 << 20));
        let toward_laptop = Once(MemStore::new(1 << 20));
        let (phone, _) = adding::ask(&w.tmp.path().join(format!("p{i}")), Some(&w.code), "phone", Kind::Phone, held(9).as_ref(), &toward_phone).unwrap();
        let (thief, _) = adding::ask(&w.tmp.path().join(format!("t{i}")), Some(&w.code), "phone", Kind::Phone, held(66).as_ref(), &toward_laptop).unwrap();
        let shown = adding::look(&w.code, &toward_laptop).unwrap().unwrap();
        adding::challenge(&w.code, &shown, &toward_laptop).unwrap();
        adding::answer(&thief, &w.offer, &toward_laptop).unwrap().unwrap();
        let laptop_digits = adding::check(&w.code, &shown, &w.offer, &toward_laptop).unwrap().unwrap();
        // the thief's own number toward the phone
        let theirs = adding::look(&w.code, &toward_phone).unwrap().unwrap();
        adding::challenge(&w.code, &theirs, &toward_phone).unwrap();
        let phone_digits = adding::answer(&phone, &w.offer, &toward_phone).unwrap().unwrap();
        agreed += usize::from(phone_digits == laptop_digits);
    }
    assert!(agreed <= 1, "{agreed} of 40 agreed");
}

#[test]
fn a_swapped_key_or_changed_message_is_refused() {
    let w = world();
    let m: &dyn PieceStore = w.mailbox.as_ref();
    let flip = |name: &str, at: usize| {
        let mut b = w.mailbox.get(name).unwrap();
        b[at] ^= 1;
        w.mailbox.delete(name).unwrap();
        w.mailbox.put(name, &b).unwrap();
    };
    let dir = w.tmp.path().join("phone");
    let before = w.mailbox.list("").unwrap();
    let (ask, _) = adding::ask(&dir, Some(&w.code), "phone", Kind::Phone, held(9).as_ref(), m).unwrap();
    let request = commonty_storage::client::join_mailbox_name_for(&w.code).unwrap();
    // the middle party swaps the sealing key in the request
    let good = w.mailbox.get(&request).unwrap();
    flip(&request, good.len() - 32 - 16 - 40);
    assert!(adding::look(&w.code, m).is_err(), "a swapped key");
    w.mailbox.delete(&request).unwrap();
    w.mailbox.put(&request, &good).unwrap();
    // and the approver's number
    let asking = adding::look(&w.code, m).unwrap().unwrap();
    let with_request = w.mailbox.list("").unwrap();
    adding::challenge(&w.code, &asking, m).unwrap();
    let challenge = w.mailbox.list("").unwrap().into_iter().find(|n| !with_request.contains(n)).unwrap();
    flip(&challenge, 0);
    assert!(adding::answer(&ask, &w.offer, m).is_err(), "a swapped number");
    // and the account named to the phone
    flip(&before[0], 4);
    assert!(adding::read_offer(&w.code, m).is_err(), "a swapped account");
}

#[test]
fn an_approval_of_another_account_is_refused_by_the_phone() {
    let mut w = world();
    let mailbox = w.mailbox.clone();
    let m: &dyn PieceStore = mailbox.as_ref();
    let dir = w.tmp.path().join("phone");
    let key = held(9);
    adding::ask(&dir, Some(&w.code), "phone", Kind::Phone, key.as_ref(), m).unwrap();
    w.laptop.approve_in(&w.code, Some(w.mailbox.clone())).unwrap();
    let err = finish_join_as(&dir, key, m, &w.connect(), Some([7; 32])).err().unwrap();
    assert!(err.to_string().contains("another account"), "{err}");
}

#[test]
fn a_code_given_up_leaves_nothing_to_approve() {
    let mut w = world();
    let mailbox = w.mailbox.clone();
    let m: &dyn PieceStore = mailbox.as_ref();
    adding::ask(&w.tmp.path().join("phone"), Some(&w.code), "phone", Kind::Phone, held(9).as_ref(), m).unwrap();
    adding::withdraw(&w.code, m);
    assert!(w.mailbox.list("").unwrap().is_empty(), "{:?}", w.mailbox.list(""));
    assert!(adding::read_offer(&w.code, m).unwrap().is_none());
    assert!(w.laptop.approve_in(&w.code, Some(w.mailbox.clone())).is_err());
}

#[test]
fn an_older_app_s_request_is_shown_without_digits() {
    let w = world();
    let m: &dyn PieceStore = w.mailbox.as_ref();
    let dir = w.tmp.path().join("old");
    let code = commonty_storage::client::request_join_in(&dir, "old\u{202e} phone", held(9).as_ref(), m).unwrap();
    let asking = adding::look(&code, m).unwrap().unwrap();
    assert!(asking.older());
    assert_eq!(asking.name, "old phone", "nothing that reorders the text is shown");
    adding::challenge(&code, &asking, m).unwrap();
    assert_eq!(adding::check(&code, &asking, &w.offer, m).unwrap(), None);
}
