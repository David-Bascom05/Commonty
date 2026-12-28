//! commonty-ci-client promises: CI inputs, grants and results are signed under
//! their own domain and verify only under the signer's key; a bad input is never
//! signed; sealed inputs, blobs and stored objects open only whole, untouched and
//! with their key and job.

use commonty_ci_client::{
    attempt_id, blob, digest, objects, open_input, relative_path, seal_input,
    sign_grant, sign_input, verify_approval, verify_grant, verify_input, Grant, Input, Signed,
    ENGINE_REV, MOST_GRANT_SECONDS,
};
use commonty_control_worker::protocol::JobAssignment;
use commonty_storage::boxes::{MemStore, PieceStore};
use ed25519_dalek::SigningKey;

fn input() -> Input {
    serde_json::from_value(serde_json::json!({
        "version": 1, "job": "a".repeat(64), "source": "b".repeat(64),
        "revision": "c".repeat(40), "workflow": ".github/workflows/ci.yml",
        "workflow_digest": "d".repeat(64), "job_name": "test",
        "engine_revision": ENGINE_REV,
        "target": {"os": "Linux", "architecture": "X86_64", "image": "commonty", "entitlements": []},
        "requirements": {"cpu_millis": 1000, "memory_bytes": 1073741824, "scratch_bytes": 1073741824, "named": []},
        "timeout_seconds": 60, "private": false, "deployment": false, "fork": false,
        "network": "Outbound", "effect": "Unknown", "event": "push", "branch": "main",
        "secrets": []
    }))
    .unwrap()
}

fn assignment(i: &Input) -> JobAssignment {
    JobAssignment {
        id: 1,
        job: i.job.clone(),
        subject: "9".repeat(64),
        attempt: 1,
        generation: 1,
        box_id: 1,
        box_epoch: 1,
        contract: "6".repeat(64),
        release: "7".repeat(64),
        manifest: "8".repeat(64),
        architecture: Some(i.architecture()),
        capabilities: i.capabilities(),
        requirements: i.requirements.clone(),
        grants: vec![],
        effect: i.effect,
        checkpoint: None,
        budget_minutes: 1,
    }
}

#[test]
fn a_signed_input_verifies_only_under_its_signers_key() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let other = SigningKey::from_bytes(&[2; 32]);
    let signed = sign_input(&input(), &key).unwrap();
    assert_eq!(verify_input(&signed, &key.verifying_key()).unwrap(), input());
    assert!(verify_input(&signed, &other.verifying_key()).is_err());
}

#[test]
fn a_tampered_or_truncated_signed_input_is_refused() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let signed = sign_input(&input(), &key).unwrap();
    let mut bad = signed.clone();
    let at = bad.payload.len() / 2;
    bad.payload[at] ^= 1;
    assert!(verify_input(&bad, &key.verifying_key()).is_err());
    let short = Signed { payload: signed.payload.clone(), signature: signed.signature[..63].to_vec() };
    assert!(verify_input(&short, &key.verifying_key()).is_err());
}

#[test]
fn an_invalid_input_is_never_signed() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let mut fork_with_secret = input();
    fork_with_secret.fork = true;
    fork_with_secret.secrets = vec!["e".repeat(64)];
    let mut short_revision = input();
    short_revision.revision = "c".repeat(39);
    let mut outside_workflows = input();
    outside_workflows.workflow = "src/ci.yml".into();
    let mut other_engine = input();
    other_engine.engine_revision = "0".repeat(40);
    for bad in [fork_with_secret, short_revision, outside_workflows, other_engine] {
        assert!(sign_input(&bad, &key).is_err());
    }
}

#[test]
fn a_signature_for_one_purpose_never_stands_for_another() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let i = input();
    let a = assignment(&i);
    let grant = Grant {
        assignment: a,
        input_digest: digest(b"input"),
        target_key: "5".repeat(64),
        issued: 100,
        expires: 160,
        eligibility_receipt: "4".repeat(64),
    };
    let signed = sign_grant(&grant, &key).unwrap();
    assert!(verify_input(&signed, &key.verifying_key()).is_err());
    assert!(verify_approval(&signed, &key.verifying_key()).is_err());
}

#[test]
fn a_grant_authorizes_only_its_attempt_target_and_input_inside_its_window() {
    let key = SigningKey::from_bytes(&[1; 32]);
    let i = input();
    let a = assignment(&i);
    let target = "5".repeat(64);
    let grant = Grant {
        assignment: a.clone(),
        input_digest: digest(b"input"),
        target_key: target.clone(),
        issued: 100,
        expires: 100 + MOST_GRANT_SECONDS,
        eligibility_receipt: "4".repeat(64),
    };
    let signed = sign_grant(&grant, &key).unwrap();
    let vk = key.verifying_key();
    assert!(verify_grant(&signed, &vk, &a, &target, b"input", 150).is_ok());
    assert!(verify_grant(&signed, &vk, &a, &target, b"input", 100 + MOST_GRANT_SECONDS).is_err());
    assert!(verify_grant(&signed, &vk, &a, &target, b"input", 99).is_err());
    assert!(verify_grant(&signed, &vk, &a, &target, b"other", 150).is_err());
    assert!(verify_grant(&signed, &vk, &a, &"3".repeat(64), b"input", 150).is_err());
    let mut next = a.clone();
    next.attempt += 1;
    assert!(verify_grant(&signed, &vk, &next, &target, b"input", 150).is_err());

    let long = Grant { expires: 100 + MOST_GRANT_SECONDS + 1, ..grant };
    let signed = sign_grant(&long, &key).unwrap();
    assert!(verify_grant(&signed, &vk, &a, &target, b"input", 150).is_err());
}

#[test]
fn a_sealed_input_opens_only_with_its_key_and_job() {
    let (key, job) = ([7u8; 32], "aa".repeat(32));
    let sealed = seal_input(b"source", &key, &job).unwrap();
    assert_eq!(open_input(&sealed, &key, &job).unwrap(), b"source");
    assert!(open_input(&sealed, &[8; 32], &job).is_err());
    assert!(open_input(&sealed, &key, &"bb".repeat(32)).is_err());
    assert!(open_input(&sealed[..39], &key, &job).is_err());
    // two seals of the same bytes differ (fresh nonce)
    assert_ne!(seal_input(b"source", &key, &job).unwrap(), sealed);
}

#[test]
fn a_sealed_blob_opens_whole_or_not_at_all() {
    let plain: Vec<u8> = (0..5000u32).map(|i| i as u8).collect();
    let mut sealed = Vec::new();
    blob::seal(&plain[..], &mut sealed, &[1; 32], &[2; 32]).unwrap();
    let mut opened = Vec::new();
    blob::open(&sealed[..], &mut opened, &[1; 32], &[2; 32]).unwrap();
    assert_eq!(opened, plain);
    assert!(blob::open(&sealed[..sealed.len() - 1], std::io::sink(), &[1; 32], &[2; 32]).is_err());
    let mut extra = sealed.clone();
    extra.push(0);
    assert!(blob::open(&extra[..], std::io::sink(), &[1; 32], &[2; 32]).is_err());
    assert!(blob::open(&sealed[..], std::io::sink(), &[1; 32], &[3; 32]).is_err());
    assert!(blob::open(&b"garbage"[..], std::io::sink(), &[1; 32], &[2; 32]).is_err());
}

#[test]
fn a_running_jobs_log_opens_only_for_its_sender_and_its_job() {
    use commonty_ci_client::private::{open_live_with, seal_live, MOST_LIVE};
    let sealed = seal_live(&[7; 32], "a", "> Build\none\n", true).unwrap();
    let live = open_live_with(&[7; 32], "a", &sealed).unwrap();
    assert_eq!((live.text.as_str(), live.cut), ("> Build\none\n", true));
    assert!(open_live_with(&[8; 32], "a", &sealed).is_err());
    assert!(open_live_with(&[7; 32], "b", &sealed).is_err());
    // what a guest keeps fits even when its JSON is at its longest
    assert!(seal_live(&[7; 32], "a", &"\u{1}".repeat(64 << 10), true).unwrap().len() <= MOST_LIVE);
    assert!(seal_live(&[7; 32], "a", &"x".repeat(MOST_LIVE), true).is_err());
}

#[test]
fn a_stored_object_comes_back_only_as_the_bytes_named() {
    let store = MemStore::new(1 << 30);
    let bytes = b"ciphertext".repeat(100);
    let r = objects::put(&[&store], &bytes).unwrap();
    assert_eq!(r.oid, digest(&bytes));
    assert_eq!(objects::get(&store, &r).unwrap(), bytes);
    // a part with bytes other than its name says is passed over
    let names = store.list(&format!("{}{}/", objects::BASE, r.oid)).unwrap();
    store.put(&names[0], b"swapped").unwrap();
    assert!(objects::get(&store, &r).is_err());
}

#[test]
fn signed_bytes_are_base64_in_json_and_an_array_still_reads() {
    let s = Signed { payload: vec![0, 1, 255], signature: vec![] };
    let json = serde_json::to_string(&s).unwrap();
    assert_eq!(json, r#"{"payload":"AAH/","signature":""}"#);
    let back: Signed = serde_json::from_str(r#"{"payload":[0,1,255],"signature":[]}"#).unwrap();
    assert_eq!(back, s);
    assert!(serde_json::from_str::<Signed>(r#"{"payload":"","signature":"","x":1}"#).is_err());
}

#[test]
fn an_attempt_id_is_stable_and_differs_per_attempt() {
    let i = input();
    let a = assignment(&i);
    assert_eq!(attempt_id(&a), attempt_id(&a.clone()));
    let mut b = a.clone();
    b.box_epoch += 1;
    assert_ne!(attempt_id(&a), attempt_id(&b));
    // a grant refresh that changes nothing else keeps the id
    let mut c = a.clone();
    c.grants = vec!["1".repeat(64)];
    assert_eq!(attempt_id(&a), attempt_id(&c));
}

#[test]
fn workflow_paths_never_leave_the_repository() {
    assert!(relative_path(".commonty/workflows/build.yml"));
    for p in ["", "/abs", "a/../b", "..", "a\\b", "c:x", "a//b", "a\0b"] {
        assert!(!relative_path(p));
    }
}
