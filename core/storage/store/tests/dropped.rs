// A file a locked phone seals for its drop (docs/design/add-key.md): it opens
// whole on an unlocked device, and anything changed on the way does not.
use commonty_storage::adder::{drop_name, PART_MOST};
use commonty_storage::dropped::{open_header, open_part, parts_of, read_whole, seal_header, seal_part, About, Fixed, Header, Item, PART};
use commonty_storage::keys::{GenKeys, Key, KeySigner, Ring};
use commonty_storage::Error;
use ed25519_dalek::SigningKey;
use std::collections::HashMap;

fn key(n: u8) -> SigningKey { SigningKey::from_bytes(&[n; 32]) }
fn ring(gens: &[u64]) -> Ring { Ring { gens: gens.iter().map(|g| (*g, GenKeys::from_secret([*g as u8 + 1; 32], &[9; 32]))).collect() } }
fn inbox(g: u64) -> (u64, Key) { (g, ring(&[g]).current().1.inbox_public()) }
fn about() -> About { About { name: "IMG_1.jpg".into(), kind: "image/jpeg".into(), folder: "Camera".into(), time: 1_700_000_000 } }
fn bytes(n: usize) -> Vec<u8> { (0..n).map(|i| (i * 7 + i / 251) as u8).collect() }

type Drop = HashMap<String, Vec<u8>>;
// all a phone puts down for one file, by name
fn sent(phone: &SigningKey, item: &Item, file: &[u8], gen: u64) -> Drop {
    let (fixed, me) = (Fixed::read(file).unwrap(), phone.public());
    let mut out = Drop::new();
    let mut hashes = vec![];
    for n in 0..parts_of(fixed.len) {
        let at = n as usize * PART;
        let part = seal_part(item, &me, &fixed, n, &file[at..file.len().min(at + PART)]).unwrap().unwrap();
        assert!(part.len() as u64 <= PART_MOST);
        hashes.push(*blake3::hash(&part).as_bytes());
        out.insert(drop_name(&me, &item.id, Some(n)), part);
    }
    let (g, public) = inbox(gen);
    out.insert(drop_name(&me, &item.id, None), seal_header(item, phone, &about(), &fixed, &hashes, (g, &public)).unwrap());
    out
}
fn header(d: &Drop, phone: &SigningKey, item: &Item) -> Result<Header, Error> {
    open_header(&ring(&[0, 1]), &phone.public(), &item.id, &d[&drop_name(&phone.public(), &item.id, None)])
}
fn whole(d: &Drop, h: &Header) -> Result<Vec<u8>, Error> {
    let mut out = vec![];
    read_whole(h, &mut |n| d.get(n).cloned().ok_or(Error::NotFound(n.into())), &mut |b| { out.extend_from_slice(b); Ok(()) })?;
    Ok(out)
}

#[test]
fn a_file_of_any_length_opens_whole() {
    let phone = key(7);
    for len in [0, 1, PART - 1, PART, PART + 1, 2 * PART + 5] {
        let (item, file) = (Item::new().unwrap(), bytes(len));
        let d = sent(&phone, &item, &file, 1);
        let h = header(&d, &phone, &item).unwrap();
        assert_eq!((&h.about, h.len), (&about(), len as u64));
        assert!(whole(&d, &h).unwrap() == file, "{len}");
        assert_eq!(d.len() as u64, parts_of(len as u64) + 1);
    }
}

#[test]
fn a_phone_that_stopped_sends_the_same_bytes_again() {
    let (phone, item, file) = (key(7), Item::new().unwrap(), bytes(PART + 9));
    let fixed = Fixed::read(&file[..]).unwrap();
    let once = seal_part(&item, &phone.public(), &fixed, 1, &file[PART..]).unwrap();
    assert_eq!(once, seal_part(&item, &phone.public(), &fixed, 1, &file[PART..]).unwrap());
    // and no two files share a name or a key, the same bytes neither
    let again = Item::new().unwrap();
    assert!(again.id != item.id && again.key != item.key);
}

#[test]
fn a_file_changed_between_two_runs_is_sealed_no_further() {
    let (phone, item, mut file) = (key(7), Item::new().unwrap(), bytes(2 * PART));
    let fixed = Fixed::read(&file[..]).unwrap();
    file[PART + 3] ^= 1;
    assert!(seal_part(&item, &phone.public(), &fixed, 0, &file[..PART]).unwrap().is_some());
    assert_eq!(seal_part(&item, &phone.public(), &fixed, 1, &file[PART..]).unwrap(), None);
    assert_eq!(seal_part(&item, &phone.public(), &fixed, 1, &file[PART..2 * PART - 1]).unwrap(), None, "shorter");
    assert!(seal_part(&item, &phone.public(), &fixed, 2, &[]).is_err(), "a part it doesn't have");
}

#[test]
fn a_part_changed_swapped_missing_or_of_another_item_is_not_taken() {
    let (phone, item, other) = (key(7), Item::new().unwrap(), Item::new().unwrap());
    let file = bytes(3 * PART);
    let good = sent(&phone, &item, &file, 1);
    let theirs = sent(&phone, &other, &file, 1);
    let h = header(&good, &phone, &item).unwrap();
    let name = |n| drop_name(&phone.public(), &item.id, Some(n));
    let with = |f: &dyn Fn(&mut Drop)| { let mut d = good.clone(); f(&mut d); whole(&d, &h) };
    assert!(with(&|_| {}).is_ok());
    assert!(with(&|d| { d.remove(&name(1)); }).is_err());
    assert!(with(&|d| { d.get_mut(&name(1)).unwrap()[100] ^= 1; }).is_err());
    assert!(with(&|d| { d.get_mut(&name(1)).unwrap().pop(); }).is_err());
    assert!(with(&|d| { let a = d[&name(0)].clone(); d.insert(name(1), a); }).is_err());
    assert!(with(&|d| { d.insert(name(1), theirs[&drop_name(&phone.public(), &other.id, Some(1))].clone()); }).is_err());
    // the binding holds by itself too, with a header that says otherwise
    let mut swapped = h.clone();
    swapped.sealed.swap(0, 1);
    assert!(open_part(&swapped, 0, &good[&name(1)]).is_err(), "swapped");
    let mut cut = h.clone();
    cut.len = 2 * PART as u64;
    cut.sealed.pop();
    assert!(open_part(&cut, 1, &good[&name(1)]).is_err(), "cut short");
    let mut moved = h.clone();
    moved.item = Item { id: other.id, key: h.item.key };
    assert!(open_part(&moved, 0, &good[&name(0)]).is_err(), "moved to another item");
}

#[test]
fn a_header_is_only_its_add_keys_in_its_own_place() {
    let (phone, item, file) = (key(7), Item::new().unwrap(), bytes(10));
    let good = sent(&phone, &item, &file, 1);
    let b = &good[&drop_name(&phone.public(), &item.id, None)];
    let open = |ring: &Ring, adder: &SigningKey, id: &[u8; 16], b: &[u8]| open_header(ring, &adder.public(), id, b);
    let r = ring(&[0, 1]);
    assert!(open(&r, &phone, &item.id, b).is_ok());
    assert!(open(&r, &key(8), &item.id, b).is_err(), "in another key's drop");
    assert!(open(&r, &phone, &[0; 16], b).is_err(), "under another name");
    // anybody can seal to an inbox key: a box's own header is signed by nobody
    let forged = sent(&key(8), &item, &file, 1);
    assert!(open(&r, &phone, &item.id, &forged[&drop_name(&key(8).public(), &item.id, None)]).is_err(), "signed by another key");
    for at in 0..b.len() {
        let mut t = b.clone();
        t[at] ^= 1;
        assert!(open(&r, &phone, &item.id, &t).is_err(), "byte {at}");
        assert!(open(&r, &phone, &item.id, &b[..at]).is_err(), "cut at {at}");
    }
}

#[test]
fn an_older_generations_upload_still_opens_and_a_newer_one_waits() {
    let (phone, item) = (key(7), Item::new().unwrap());
    let d = sent(&phone, &item, b"photo", 0);
    let b = &d[&drop_name(&phone.public(), &item.id, None)];
    assert!(open_header(&ring(&[0, 1]), &phone.public(), &item.id, b).is_ok());
    let newer = sent(&phone, &item, b"photo", 1);
    assert!(matches!(open_header(&ring(&[0]), &phone.public(), &item.id, &newer[&drop_name(&phone.public(), &item.id, None)]), Err(Error::Refused(_))));
}

#[test]
fn what_a_box_sees_tells_neither_name_nor_exact_length() {
    let phone = key(7);
    let lens = |n: usize| { let i = Item::new().unwrap(); let mut l: Vec<usize> = sent(&phone, &i, &bytes(n), 1).values().map(Vec::len).collect(); l.sort(); l };
    assert_eq!(lens(1_000_001), lens(1_000_100));
    let item = Item::new().unwrap();
    for (name, b) in sent(&phone, &item, &bytes(PART + 1), 1) {
        assert!(!b.windows(5).any(|w| w == b"IMG_1") && !name.contains("IMG"), "{name}");
        assert!(!b.windows(32).any(|w| w == item.key), "the content key in the open");
    }
}
