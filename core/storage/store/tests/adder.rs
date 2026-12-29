// The add key's rule (docs/design/add-key.md): every answer it gives, on a
// real account chain with real signatures.
use commonty_storage::account::{Account, Member};
use commonty_storage::adder::*;
use commonty_storage::keys::{GenKeys, Key, KeySigner};
use ed25519_dalek::SigningKey;

const NOW: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

fn key(n: u8) -> SigningKey { SigningKey::from_bytes(&[n; 32]) }
fn member(n: u8) -> Member { Member { id: n as u64, name: format!("d{n}"), sign: key(n).public(), seal: [n; 32] } }
fn gen_keys() -> GenKeys { GenKeys::from_secret([5; 32], &[6; 32]) }

// root 1; the phone is device 2, a laptop device 3
fn account() -> (Account, GenKeys) {
    let (root, keys) = (key(1), gen_keys());
    let mut a = Account::new(root.public());
    a.append(&root, 1, [9; 32], vec![member(2), member(3)], &keys, None, &[]).unwrap();
    (a, keys)
}
fn grant(a: &Account, number: u64) -> Grant {
    Grant { owner: a.owner, device: key(2).public(), adder: key(7).public(), gen: a.gen(), number, ends: NOW + GOOD_FOR, bytes: MOST_BYTES, parts: MOST_PARTS, half: 50 << 30 }
}
fn ask(g: &Grant, a: &Account) -> Result<(), Void> { stands(g, &key(7).public(), a, true, g.number, NOW) }

#[test]
fn a_grant_holds_only_with_its_devices_signature() {
    let (a, _) = account();
    let g = grant(&a, 1);
    let kept = g.sign(&key(2)).unwrap();
    assert_eq!(Grant::open(&kept).unwrap(), g);
    assert!(g.sign(&key(3)).is_err(), "another device signs for the phone");
    for i in 0..kept.len() {
        let mut b = kept.clone();
        b[i] ^= 1;
        assert!(Grant::open(&b).is_err(), "byte {i} changed and still taken");
    }
    assert!(Grant::open(&kept[..kept.len() - 1]).is_err());
    assert!(Grant::open(&[kept.clone(), vec![0]].concat()).is_err());
}

#[test]
fn a_grant_stands_for_its_key_in_its_account_only() {
    let (a, _) = account();
    let g = grant(&a, 1);
    assert_eq!(ask(&g, &a), Ok(()));
    assert_eq!(stands(&g, &key(8).public(), &a, true, 1, NOW), Err(Void::NotIts));
    assert_eq!(ask(&Grant { owner: key(4).public(), ..g.clone() }, &a), Err(Void::NotIts));
    assert_eq!(stands(&g, &key(7).public(), &a, false, 1, NOW), Err(Void::NoMember));
    assert_eq!(ask(&Grant { device: key(4).public(), ..g.clone() }, &a), Err(Void::DeviceGone));
    // the recovery key is no device
    assert_eq!(ask(&Grant { device: key(1).public(), ..g }, &a), Err(Void::DeviceGone));
}

#[test]
fn a_removed_device_and_an_older_generation_end_it_at_once() {
    let (a, keys) = account();
    let g = grant(&a, 1);
    // the laptop removes the phone, which moves the generation
    let next = gen_keys();
    let mut gone = a.clone();
    gone.append(&key(3), 2, [9; 32], vec![member(3)], &next, Some(&keys), &[]).unwrap();
    assert_eq!(ask(&g, &gone), Err(Void::DeviceGone));
    assert_eq!(ask(&Grant { gen: 2, ..g.clone() }, &gone), Err(Void::DeviceGone));
    // the phone removes the laptop: its own grant of before is void too
    let mut moved = a.clone();
    moved.append(&key(2), 2, [9; 32], vec![member(2)], &next, Some(&keys), &[]).unwrap();
    assert_eq!(ask(&g, &moved), Err(Void::OldGeneration));
    assert_eq!(ask(&grant(&moved, 2), &moved), Ok(()));
}

#[test]
fn the_number_decides_and_no_clock() {
    let (a, _) = account();
    let (old, new) = (grant(&a, 4), Grant { adder: key(8).public(), ..grant(&a, 5) });
    assert_eq!(takes(None, &old), Put::Take);
    assert_eq!(takes(Some(&old), &new), Put::Take);
    // the old one again, with a later end as a clock set forward would give it
    let later = Grant { ends: old.ends + DAY, ..old.clone() };
    assert_eq!(takes(Some(&new), &old), Put::Refuse);
    assert_eq!(takes(Some(&new), &later), Put::Refuse);
    assert_eq!(takes(Some(&old), &later), Put::Refuse, "one number, two grants");
    assert_eq!(takes(Some(&new), &new), Put::Held);
    assert_eq!(stands(&old, &key(7).public(), &a, true, 5, NOW), Err(Void::Replaced));
}

#[test]
fn it_ends_after_thirty_days() {
    let (a, _) = account();
    let g = grant(&a, 1);
    let at = |now| stands(&g, &key(7).public(), &a, true, 1, now);
    assert_eq!(at(g.ends - 1), Ok(()));
    assert_eq!(at(g.ends), Err(Void::Ended));
    assert_eq!(at(u64::MAX), Err(Void::Ended));
    for ends in [NOW + GOOD_FOR + 2 * DAY, u64::MAX, 0] {
        assert_eq!(ask(&Grant { ends, ..g.clone() }, &a), Err(Void::Ended), "{ends}");
    }
}

#[test]
fn only_names_in_its_own_drop_are_its_own() {
    let me: Key = key(7).public();
    let item = [0xcd; 16];
    for part in [Some(0), Some(19_999), None] {
        let n = drop_name(&me, &item, part);
        assert!(its_own(&n, &me), "{n}");
        assert!(!its_own(&n, &key(8).public()), "{n}");
    }
    let mine = drop_name(&me, &item, Some(0));
    let base = mine.strip_suffix("/0").unwrap();
    let wrong = [
        "account", "account-head", "drops", "drops/", "pieces/ab", "records/1", "adders/ab", "keep/1", "stripes/1", base,
        &format!("{base}/"), &format!("{base}/00"), &format!("{base}/+1"), &format!("{base}/-1"), &format!("{base}/20000"),
        &format!("{base}/head"), &format!("{base}/0/0"), &format!("{base}/../0"), &format!("/{mine}"), &format!("{mine}/"),
        &mine.to_uppercase(), &mine.replace("cd", "CD"), &mine.replace("drops", "pieces"),
    ];
    for n in wrong { assert!(!its_own(n, &me), "{n}"); }
}

#[test]
fn the_limits_hold_to_the_byte() {
    let (a, _) = account();
    let g = Grant { bytes: 1000, parts: 3, half: 5000, ..grant(&a, 1) };
    let r = Room { mine: 900, mine_parts: 2, drops: 900, half: 5000, used: 0, total: 1 << 40 };
    assert!(fits(&g, &r, 100));
    assert!(!fits(&g, &r, 101), "past the grant's bytes");
    assert!(!fits(&g, &Room { mine_parts: 3, ..r }, 1), "past its parts");
    // two phones: the other's drop counts, and so does the smaller half
    assert!(fits(&g, &Room { drops: 4900, ..r }, 100));
    assert!(!fits(&g, &Room { drops: 4901, ..r }, 100), "past the half they share");
    assert!(!fits(&g, &Room { half: 999, ..r }, 100), "past another phone's smaller half");
    // the disk, and sums that would run over
    assert!(fits(&g, &Room { used: 8_900, total: 10_000, ..r }, 100));
    assert!(!fits(&g, &Room { used: 8_901, total: 10_000, ..r }, 100), "past nine tenths of the disk");
    assert!(!fits(&g, &Room { used: u64::MAX, ..r }, 1));
    assert!(!fits(&g, &r, u64::MAX));
    // a grant that asks for more than any may have
    let much = Grant { bytes: u64::MAX, parts: u64::MAX, half: u64::MAX, ..g };
    let r = Room { half: u64::MAX, total: u64::MAX, ..r };
    assert!(!fits(&much, &Room { mine: MOST_BYTES, ..r }, 1));
    assert!(!fits(&much, &Room { mine_parts: MOST_PARTS, ..r }, 1));
    assert!(fits(&much, &r, PART_MOST) && !fits(&much, &r, PART_MOST + 1));
}

#[test]
fn a_part_is_never_changed() {
    assert_eq!(put(None, true), Put::Take);
    assert_eq!(put(None, false), Put::Refuse);
    for fits in [true, false] {
        assert_eq!(put(Some(true), fits), Put::Held);
        assert_eq!(put(Some(false), fits), Put::Refuse);
    }
}
