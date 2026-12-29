//! What commonty-git promises the box, the app and the tests: tip and
//! repository records that encode one way, count only for their owner's
//! repository and a device its account lists, and refuse any changed byte;
//! `commonty://owner/repo` addresses parsed strictly; one repository per name in any case.

use commonty_git::order::repo_hash;
use commonty_git::record::{hex, id_of, newest_meta, oid_ok, unhex32, username_shape, ForkOf, Meta, Protection, TipRecord};
use commonty_git::repo::parse_url;
use commonty_git::talk;
use commonty_git_core::collab::Body;
use commonty_storage::keys::{KeySigner, Signers};
use ed25519_dalek::SigningKey;

fn sk(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

fn pk(n: u8) -> [u8; 32] {
    sk(n).public()
}

// account 1, its root, with device 2
fn signers() -> Signers {
    Signers { owner: pk(1), root: Some(pk(1)), devices: vec![pk(2)], left: Default::default() }
}

fn tip(seq: u64, target: Option<&str>) -> TipRecord {
    TipRecord {
        owner: pk(1),
        repo: "Demo".into(),
        refname: "refs/heads/main".into(),
        seq,
        prev: None,
        settles: vec![],
        target: target.map(str::to_string),
        force: false,
        time: 1_700_000_000,
        protection: Protection::default(),
        signer: [0; 32],
        sig: [0; 64],
    }
}

const OID: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn a_tip_record_round_trips_and_counts_for_its_repository_in_any_case() {
    let t = tip(1, Some(OID)).sign(&sk(2));
    let bytes = t.encode();
    let back = TipRecord::decode(&bytes).unwrap();
    assert_eq!(back, t);
    assert!(back.valid(&pk(1), "Demo", &signers()));
    assert!(back.valid(&pk(1), "demo", &signers()));
    let id = id_of(&bytes);
    let as_tip = back.tip(id);
    assert_eq!((as_tip.id, as_tip.seq, as_tip.live), (id, 1, true));
    // a deleted ref is a record with no target
    assert!(!tip(2, None).sign(&sk(2)).tip([0; 32]).live);
}

#[test]
fn a_tip_record_counts_nowhere_else_and_for_no_one_else() {
    let t = tip(1, Some(OID)).sign(&sk(2));
    assert!(!t.valid(&pk(9), "Demo", &signers()));
    assert!(!t.valid(&pk(1), "Other", &signers()));
    assert!(!tip(1, Some(OID)).sign(&sk(5)).valid(&pk(1), "Demo", &signers()));
    assert!(!tip(0, Some(OID)).sign(&sk(2)).valid(&pk(1), "Demo", &signers()));
    assert!(!tip(1, Some("HEAD~1")).sign(&sk(2)).valid(&pk(1), "Demo", &signers()));
    let mut bad_ref = tip(1, Some(OID));
    bad_ref.refname = "refs/heads/../x".into();
    assert!(!bad_ref.sign(&sk(2)).valid(&pk(1), "Demo", &signers()));
}

#[test]
fn a_changed_byte_is_never_the_same_valid_record() {
    let t = tip(3, Some(OID)).sign(&sk(2));
    let bytes = t.encode();
    for i in 0..bytes.len() {
        let mut b = bytes.clone();
        b[i] ^= 0x01;
        if let Some(r) = TipRecord::decode(&b) {
            assert!(!r.valid(&pk(1), "Demo", &signers()), "byte {i}");
        }
    }
    for n in 0..bytes.len() {
        assert!(TipRecord::decode(&bytes[..n]).is_none());
    }
}

#[test]
fn a_repository_record_round_trips_and_keeps_its_rules() {
    let mut m = Meta::new(pk(1), "Demo", "ann");
    m.public = true;
    m.description = "A demo".into();
    m.topics = vec!["rust".into()];
    m.rid = Some([4; 16]);
    m.seq = 1;
    let m = m.sign(&sk(2));
    let back = Meta::decode(&m.encode()).unwrap();
    assert_eq!(back, m);
    assert!(back.valid(&pk(1), "demo", &signers()));
    assert!(!back.valid(&pk(1), "Demo", &Signers::root(pk(7))));

    let mut bad = m.clone();
    bad.topics = vec!["Not A Topic".into()];
    assert!(!bad.sign(&sk(2)).valid(&pk(1), "Demo", &signers()));
    let mut bad = m.clone();
    bad.description = "x\u{7}".into();
    assert!(!bad.sign(&sk(2)).valid(&pk(1), "Demo", &signers()));
    // a fork names someone else's repository, never its own owner's
    let mut fork = m.clone();
    fork.fork_of = Some(ForkOf { owner: pk(1), username: "ann".into(), repo: "Up".into() });
    assert!(!fork.sign(&sk(2)).valid(&pk(1), "Demo", &signers()));
    let mut fork = m;
    fork.fork_of = Some(ForkOf { owner: pk(8), username: "bob".into(), repo: "Up".into() });
    let fork = fork.sign(&sk(2));
    assert_eq!(Meta::decode(&fork.encode()).unwrap(), fork);
    assert!(fork.valid(&pk(1), "Demo", &signers()));
}

#[test]
fn the_newest_repository_record_counts() {
    let a = Meta { seq: 1, ..Meta::new(pk(1), "Demo", "ann") };
    let b = Meta { seq: 2, ..Meta::new(pk(1), "Demo", "ann") };
    assert_eq!(newest_meta(vec![([9; 32], a.clone()), ([1; 32], b.clone())]).unwrap().1, b);
    assert_eq!(newest_meta(vec![([1; 32], b.clone()), ([9; 32], a)]).unwrap().1, b);
    assert!(newest_meta(vec![]).is_none());
}

#[test]
fn addresses_are_commonty_owner_repo_and_nothing_else() {
    let ok = ("ann".to_string(), "Demo".to_string());
    assert_eq!(parse_url("commonty://ann/Demo").unwrap(), ok);
    assert_eq!(parse_url("commonty::ann/Demo.git").unwrap(), ok);
    assert_eq!(parse_url("ann/Demo/").unwrap(), ok);
    for bad in ["commonty://ann", "commonty://Ann/Demo", "commonty://ann/../x", "commonty://ann/a/b", "commonty://-a/x", "commonty://ann/x.git.git"] {
        assert!(parse_url(bad).is_err(), "{bad}");
    }
    assert!(username_shape("ann-lee"));
    assert!(!username_shape("a"));
    assert!(!username_shape("ann--lee"));
    assert!(!username_shape("Ann"));
}

#[test]
fn hex_and_object_ids_are_lowercase_only() {
    let k = [0xab; 32];
    assert_eq!(unhex32(&hex(&k)), Some(k));
    assert_eq!(unhex32(&hex(&k).to_uppercase()), None);
    assert_eq!(unhex32("ab"), None);
    assert!(oid_ok(OID));
    assert!(oid_ok(&"a".repeat(64)));
    assert!(!oid_ok(&OID.to_uppercase()));
    assert!(!oid_ok(&OID[..39]));
}

#[test]
fn the_worker_knows_a_repository_by_one_hash_whatever_its_case() {
    assert_eq!(repo_hash(&pk(1), "Demo"), repo_hash(&pk(1), "demo"));
    assert_ne!(repo_hash(&pk(1), "Demo"), repo_hash(&pk(2), "Demo"));
    assert_ne!(repo_hash(&pk(1), "Demo"), repo_hash(&pk(1), "Demo2"));
}

#[test]
fn a_talk_batch_opens_only_in_its_repository_and_space() {
    let rid = [3; 16];
    let recs = [Body::Comment { thread: 1, text: b"hello".to_vec() }];
    let b = talk::seal(&rid, &pk(1), true, &sk(2), 100, None, &recs).unwrap();
    let by = |k: &[u8; 32]| if *k == pk(1) { signers() } else { Signers::root(*k) };
    let o = talk::open(&b, &rid, &pk(1), &by).unwrap();
    assert_eq!(o.records, recs.to_vec());
    assert!(talk::open(&b, &[4; 16], &pk(1), &by).is_err());
    assert!(talk::open(&b, &rid, &pk(9), &by).is_err());
    assert!(talk::open(&[], &rid, &pk(1), &by).is_err());
}
