//! The model of a retention authority in memory refuses what a box's own
//! authority refuses: the same steps on both, the same answers.
#![cfg(target_os = "linux")]
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::recovery::Envelope;
use commonty_storage::recovery_certificate::{Assignment, Binding, Certificate, Receipt};
use commonty_storage::Client;
use std::collections::BTreeMap;

fn made(real: bool) -> MemStore {
    if real { MemStore::retaining(64 << 20) } else { MemStore::modelled(64 << 20) }
}

// admits one best-effort commit with an assignment of its own making
fn admit(c: &Client, s: &MemStore, sequence: u64, epoch: u64, home: u64, anchors: &[Binding], others: &[Binding]) -> Result<(), String> {
    let said = |e: std::io::Error| e.to_string();
    let authority = s.authority_key().map_err(said)?;
    let device = c.device_key();
    let bytes = Envelope::create_anchored(&c.cat, c.ring(), c.account(), device.as_ref(), false, vec![], vec![], sequence, vec![], &BTreeMap::new(), anchors, &[]).unwrap();
    let digest = *blake3::hash(&bytes).as_bytes();
    s.commit_recovery(&format!("recovery/commits/{}", hex::encode(digest)), &bytes, &[]).map_err(said)?;
    let binding = Binding { authority, place: 100, home, region: 1 };
    let assignment = Assignment::issue(epoch, c.account(), [&[binding][..], others].concat(), device.as_ref()).unwrap();
    let receipt: Receipt = serde_json::from_slice(&s.recovery_receipt(&format!("recovery/commits/{}", hex::encode(digest)), epoch).map_err(said)?).unwrap();
    let certificate = Certificate::issue_mode(false, c.account().owner, digest, assignment, vec![], vec![], vec![receipt], device.as_ref()).unwrap();
    s.admit_recovery_certificate(&certificate.name().unwrap(), &serde_json::to_vec(&certificate).unwrap()).map_err(said)
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn the_model_refuses_the_assignments_and_anchors_a_box_refuses() {
    for real in [true, false] {
        let t = tempfile::TempDir::new().unwrap();
        let (c, _) = Client::init(&t.path().join("c"), "laptop").unwrap();
        let s = made(real);
        let anchor = |home| Binding { authority: s.authority_key().unwrap(), place: 100, home, region: 1 };
        let other = |home| Binding { authority: *blake3::hash(b"another box").as_bytes(), place: 101, home, region: 1 };
        admit(&c, &s, 1, 2, 7, &[anchor(7)], &[]).unwrap();
        admit(&c, &s, 2, 2, 7, &[anchor(7)], &[]).unwrap_or_else(|e| panic!("real {real}: the same assignment again: {e}"));
        admit(&c, &s, 3, 3, 7, &[anchor(7)], &[other(8)]).unwrap();
        let refused = |r: Result<(), String>, why: &str| {
            let e = r.expect_err(why);
            assert!(e.contains(why), "real {real}: {e}, not {why}");
        };
        refused(admit(&c, &s, 4, 1, 7, &[anchor(7)], &[]), "cannot roll back");
        refused(admit(&c, &s, 5, 3, 7, &[anchor(7)], &[]), "a different immutable value");
        // nothing protected has counted these homes: they are free to change
        admit(&c, &s, 6, 4, 7, &[anchor(7)], &[other(9)]).unwrap_or_else(|e| panic!("real {real}: a home learned later: {e}"));
        refused(admit(&c, &s, 7, 5, 7, &[], &[]), "anchors cannot be dropped");
        // a device about to be removed leaves the next ones no number
        refused(admit(&c, &s, 8, u64::MAX, 7, &[anchor(7)], &[]), "leaps ahead");
        refused(admit(&c, &made(real), 9, u64::MAX, 7, &[anchor(7)], &[]), "");
    }
}

// four boxes, two of them in one home, and a protected save that counted them so
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn what_protection_counted_stays_refused_in_the_model_as_on_a_box() {
    for real in [true, false] {
        let t = tempfile::TempDir::new().unwrap();
        let (c, _) = Client::init(&t.path().join("c"), "laptop").unwrap();
        let boxes: Vec<MemStore> = (0..4).map(|_| made(real)).collect();
        let at = |homes: [u64; 4], places: [u64; 4]| -> Vec<Binding> {
            (0..4).map(|i| Binding { authority: boxes[i].authority_key().unwrap(), place: places[i], home: homes[i], region: 1 }).collect()
        };
        let save = |sequence: u64, epoch: u64, bindings: Vec<Binding>| -> Result<(), String> {
            let said = |e: std::io::Error| e.to_string();
            let device = c.device_key();
            let bytes = Envelope::create_anchored(&c.cat, c.ring(), c.account(), device.as_ref(), true, vec![], vec![], sequence, vec![], &BTreeMap::new(), &[], &[]).unwrap();
            let digest = *blake3::hash(&bytes).as_bytes();
            let name = format!("recovery/commits/{}", hex::encode(digest));
            let mut receipts = Vec::new();
            for s in &boxes {
                s.commit_recovery(&name, &bytes, &[]).map_err(said)?;
                receipts.push(serde_json::from_slice::<Receipt>(&s.recovery_receipt(&name, epoch).map_err(said)?).unwrap());
            }
            let assignment = Assignment::issue(epoch, c.account(), bindings, device.as_ref()).unwrap();
            let certificate = Certificate::issue_mode(true, c.account().owner, digest, assignment, vec![], vec![], receipts, device.as_ref()).unwrap();
            boxes[0].admit_recovery_certificate(&certificate.name().unwrap(), &serde_json::to_vec(&certificate).unwrap()).map_err(said)
        };
        let places = [100, 101, 102, 103];
        save(1, 2, at([1, 2, 3, 3], places)).unwrap_or_else(|e| panic!("real {real}: {e}"));
        save(2, 3, at([11, 12, 13, 13], places)).unwrap_or_else(|e| panic!("real {real}: homes renamed: {e}"));
        let refused = |r: Result<(), String>, why: &str| {
            let e = r.expect_err(why);
            assert!(e.contains(why), "real {real}: {e}, not {why}");
        };
        refused(save(3, 4, at([11, 12, 13, 14], places)), "cannot be split");
        refused(save(4, 4, at([11, 12, 13, 13], [100, 101, 102, 104])), "cannot move to another place");
    }
}
