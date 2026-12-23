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
        refused(admit(&c, &s, 6, 4, 7, &[anchor(7)], &[other(9)]), "cannot be relabelled");
        refused(admit(&c, &s, 7, 4, 7, &[], &[]), "anchors cannot be dropped");
    }
}
