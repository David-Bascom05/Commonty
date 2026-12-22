//! What key sets promise the apps: the wire formats of a group's log are
//! exact and refuse anything else, a set's key moves on only as the rules
//! say, a ring saved or backed up comes back with every key it held, and a
//! backup is taken only whole and only by its own account.
use commonty_accounts::Speaker;
use commonty_accounts_core::access::{Service, Where};
use commonty_accounts_keys::content::{reader_public, reader_seed};
use commonty_accounts_keys::{Bundle, KeyRing, KeysMsg, Tag, CIPHERSUITE, KEY_LABEL};
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::mls::place_bytes;
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::sync::Arc;

const OWNER: [u8; 32] = [1; 32];
const ACCOUNT: [u8; 32] = [2; 32];
const RECORD: [u8; 32] = [3; 32];
const FILES: Where = Where::Service(Service::Files);

fn ring() -> KeyRing {
    KeyRing::new(OWNER, ACCOUNT, Arc::new(SigningKey::from_bytes(&[4; 32])))
}

fn archive(account: [u8; 32], keys: &[(u64, u64, [u8; 32])]) -> Vec<u8> {
    let keys: Vec<_> = keys.iter().map(|(e, g, k)| json!([e, g, hex::encode(k)])).collect();
    json!({
        "owner": hex::encode(OWNER), "account": hex::encode(account),
        "groups": [{ "record": hex::encode(RECORD), "place": hex::encode(place_bytes(&FILES)), "keys": keys }],
    })
    .to_string()
    .into_bytes()
}

#[test]
fn the_ciphersuite_and_key_label_are_fixed() {
    assert_eq!(format!("{CIPHERSUITE:?}"), "MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519");
    assert_eq!(KEY_LABEL, "commonty key set v1");
}

#[test]
fn a_tag_is_41_bytes_and_nothing_else_parses() {
    let t = Tag { record: 1, names: 2, epoch: 3, gen: 4, after: 5, starts: false };
    let b = t.bytes();
    assert_eq!(b.len(), 41);
    assert_eq!(Tag::parse(&b), Some(t));
    let mut bad = b.clone();
    bad[40] = 2;
    assert_eq!(Tag::parse(&bad), None);
    assert_eq!(Tag::parse(&b[..40]), None);
    assert_eq!(Tag::parse(&[b.as_slice(), &[0]].concat()), None);
}

#[test]
fn bundles_and_keys_messages_round_trip_and_refuse_junk() {
    let b = Bundle { commit: vec![1, 2, 3], welcome: Some(vec![4]), keys: vec![] };
    assert_eq!(Bundle::decode(&b.encode()), Some(b));
    for junk in [&b""[..], b"{}", b"{\"c\":\"!\",\"k\":\"\"}", &[0xff; 64]] {
        assert_eq!(Bundle::decode(junk), None);
    }
    let tag = Tag { record: 9, names: 9, epoch: 2, gen: 1, after: 4, starts: true };
    let m = KeysMsg { tag, keys: vec![((1, 0), [7; 32]), ((2, 1), [8; 32])] };
    let e = m.encode();
    assert_eq!(KeysMsg::decode(&e), Some(m));
    assert_eq!(KeysMsg::decode(&[e.as_slice(), &[0]].concat()), None);
    // a count far past the bytes that follow
    let mut lying = tag.bytes();
    lying.extend_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(KeysMsg::decode(&lying), None);
    assert_eq!(KeysMsg::decode(&[]), None);
}

#[test]
fn a_key_moves_on_with_a_new_epoch_or_a_removal_and_never_back() {
    let first = Tag::next(None, 1, 1, 0, false, 0);
    assert_eq!((first.id(), first.starts), ((0, 0), true));
    let add = Tag::next(Some(&first), 2, 2, 0, false, 1);
    assert_eq!((add.id(), add.starts), ((0, 0), false));
    let removal = Tag::next(Some(&add), 3, 3, 0, true, 2);
    assert_eq!((removal.id(), removal.starts), ((0, 1), true));
    let epoch = Tag::next(Some(&removal), 4, 4, 1, true, 3);
    assert_eq!((epoch.id(), epoch.starts), ((1, 0), true));
    assert!(add.follows(&first) && removal.follows(&add) && epoch.follows(&removal));
    assert!(!first.follows(&add));
    assert!(!Tag { after: removal.after, ..epoch }.follows(&removal));
}

#[test]
fn a_reader_key_is_the_same_for_every_holder_and_differs_by_place_and_generation() {
    let ns = Namespace { record: hex::encode(RECORD), service: "files".into(), thing: hex::encode([5; 32]) };
    let k = [6; 32];
    let a = reader_seed(&k, &ns, &FILES, 1, 0);
    assert_eq!(*a, *reader_seed(&k, &ns, &FILES, 1, 0));
    assert_eq!(reader_public(&a), reader_public(&reader_seed(&k, &ns, &FILES, 1, 0)));
    for other in [
        reader_seed(&[7; 32], &ns, &FILES, 1, 0),
        reader_seed(&k, &ns, &Where::Service(Service::Git), 1, 0),
        reader_seed(&k, &ns, &FILES, 2, 0),
        reader_seed(&k, &ns, &FILES, 1, 1),
    ] {
        assert_ne!(*a, *other);
    }
}

#[test]
fn a_saved_ring_loads_back_with_every_key() {
    let mut r = ring();
    assert_eq!(r.way(), SigningKey::from_bytes(&[4; 32]).public());
    r.import_keys(&archive(ACCOUNT, &[(1, 0, [10; 32]), (1, 1, [11; 32])])).unwrap();
    assert_eq!(r.newest(&RECORD, &FILES, 1), Some(((1, 1), [11; 32])));
    let saved = r.save();
    let back = KeyRing::load_saved(OWNER, ACCOUNT, Arc::new(SigningKey::from_bytes(&[4; 32])), &saved).unwrap();
    assert_eq!(back.key_at(&RECORD, &FILES, (1, 0)), Some([10; 32]));
    assert_eq!(back.key(&RECORD, &FILES, 1), Some([11; 32]));
    assert_eq!(back.key(&RECORD, &FILES, 2), None);
    assert_eq!(*back.export_keys(), *r.export_keys());
    for junk in [&b""[..], b"{}", b"[]", b"{\"storage\":[[\"!\",\"\"]],\"groups\":[]}"] {
        assert!(KeyRing::load_saved(OWNER, ACCOUNT, Arc::new(SigningKey::from_bytes(&[4; 32])), junk).is_err());
    }
}

#[test]
fn a_backup_is_taken_whole_by_its_own_account_or_not_at_all() {
    let mut r = ring();
    r.import_keys(&archive(ACCOUNT, &[(1, 0, [10; 32])])).unwrap();
    // another account's archive, or one disagreeing with a key held
    assert!(r.import_keys(&archive([9; 32], &[(2, 0, [12; 32])])).is_err());
    assert!(r.import_keys(&archive(ACCOUNT, &[(2, 0, [12; 32]), (1, 0, [99; 32])])).is_err());
    assert_eq!(r.key_at(&RECORD, &FILES, (2, 0)), None);
    assert_eq!(r.key_at(&RECORD, &FILES, (1, 0)), Some([10; 32]));
    assert!(r.import_keys(b"not json").is_err());
    // what a backup carries opens in a fresh ring of the same account
    let mut fresh = ring();
    fresh.import_keys(&r.export_keys()).unwrap();
    assert_eq!(fresh.key_at(&RECORD, &FILES, (1, 0)), Some([10; 32]));
}
