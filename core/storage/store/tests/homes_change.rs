//! An account protected over its boxes' homes stays protected when the homes
//! are worked out anew, on a box's real retention authority: a second box
//! joins a home, two homes look like one for a while. Red on the code they
//! were written against (2026-12-23): a home's id is its smallest box key's,
//! and a box refuses any change of a home it once took
#![cfg(target_os = "linux")]
use commonty_storage::boxes::MemStore;
use commonty_storage::homes::{compute, Kind, Statement, HOMES_FOR};
use commonty_storage::locate::box_place;
use commonty_storage::Client;
use ed25519_dalek::{Signer, SigningKey};
use std::collections::BTreeSet;
use std::sync::Arc;

const NOW: u64 = 1_800_000_000;

fn public(k: &SigningKey) -> [u8; 32] {
    k.verifying_key().to_bytes()
}

// boxes in the order of their keys: a home's id follows the smallest
fn boxes(n: u8) -> Vec<SigningKey> {
    let mut all: Vec<SigningKey> = (1..=n).map(|i| SigningKey::from_bytes(&[i; 32])).collect();
    all.sort_by_key(public);
    all
}

fn say(kind: Kind, by: &SigningKey, a: &SigningKey, b: Option<&SigningKey>, at: u64) -> Statement {
    Statement::signed(kind, &public(by), public(a), b.map(public), at, &|m| by.sign(m).to_bytes())
}

// a fleet and what its boxes said of each other, as one device sees it
struct Fleet {
    client: Client,
    boxes: Vec<SigningKey>,
    said: Vec<Statement>,
    _dir: tempfile::TempDir,
}

impl Fleet {
    fn new() -> Fleet {
        let dir = tempfile::TempDir::new().unwrap();
        let (mut client, _) = Client::init(&dir.path().join("c"), "laptop").unwrap();
        client.set_worker_key([5; 32]).unwrap();
        Fleet { client, boxes: vec![], said: vec![], _dir: dir }
    }
    // a box joins, seen by every other box and seeing them
    fn join(&mut self, k: &SigningKey) {
        for o in &self.boxes {
            self.said.push(say(Kind::Saw, o, k, None, NOW));
            self.said.push(say(Kind::Saw, k, o, None, NOW));
        }
        let name = format!("box{}", self.boxes.len());
        self.client.attach(box_place(&public(k)), "unknown", "unknown", &name, Arc::new(MemStore::retaining(256 << 20)));
        self.boxes.push(k.clone());
    }
    fn homes_at(&mut self, now: u64) -> usize {
        // each box goes on seeing the others
        let mut said = self.said.clone();
        for a in &self.boxes {
            for b in self.boxes.iter().filter(|b| public(b) != public(a)) {
                said.push(say(Kind::Saw, a, b, None, now));
            }
        }
        let all: BTreeSet<[u8; 32]> = self.boxes.iter().map(public).collect();
        let homes = compute(&said, &all, &all, now);
        self.client.set_observed_homes(homes.clone()).unwrap();
        homes.values().collect::<BTreeSet<_>>().len()
    }
    fn saves_protected(&mut self, name: &str) -> Result<(), String> {
        let said = |e: commonty_storage::Error| e.to_string();
        self.client.put(name, name.as_bytes()).map_err(said)?;
        self.client.sync().map_err(said)?;
        let s = self.client.commit_recovery().map_err(said)?;
        if s.established && s.current_protected { Ok(()) } else { Err(format!("{s:?}")) }
    }
}

// whichever way the new box's key sorts
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_second_box_in_a_home_leaves_the_account_protected() {
    let keys = boxes(12);
    for (new, sorts) in [(9, "after"), (1, "before")] {
        let mut f = Fleet::new();
        for k in &keys[4..7] {
            f.join(k);
        }
        assert_eq!(f.homes_at(NOW), 3);
        f.saves_protected("before").unwrap();
        // in the house of the first: another box saw both come from one address
        f.join(&keys[new]);
        f.said.push(say(Kind::Same, &keys[5], &keys[4], Some(&keys[new]), NOW));
        assert_eq!(f.homes_at(NOW), 3);
        f.saves_protected("after").unwrap_or_else(|e| panic!("the new box's key sorts {sorts} the old one's: {e}"));
    }
}

// two of four homes come from one address for a while (a carrier's shared
// address, a box carried to the other house): three homes are left, enough to
// protect; and when the statement has run out it is as before
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn two_homes_that_look_like_one_for_a_while_leave_the_account_protected() {
    let keys = boxes(12);
    let mut f = Fleet::new();
    for k in &keys[4..8] {
        f.join(k);
    }
    assert_eq!(f.homes_at(NOW), 4);
    f.saves_protected("before").unwrap();
    f.said.push(say(Kind::Same, &keys[6], &keys[4], Some(&keys[5]), NOW));
    assert_eq!(f.homes_at(NOW), 3);
    let meanwhile = f.saves_protected("meanwhile");
    assert_eq!(f.homes_at(NOW + HOMES_FOR), 4);
    f.saves_protected("later").unwrap_or_else(|e| panic!("apart again: {e}"));
    let places = f.client.pinned_recovery_locations().unwrap();
    assert_eq!(places.values().map(|v| v.0).collect::<BTreeSet<_>>().len(), 4, "a passing merge costs no home: {places:?}");
    meanwhile.unwrap_or_else(|e| panic!("while two homes look like one: {e}"));
}
