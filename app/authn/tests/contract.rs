//! Security keys and passkeys: one key gives one secret per salt, only with
//! the person verified (PIN or built-in UV, and the UV flag in the answer),
//! keys live at RP_ID with LEGACY_RP_ID only asked by name, and the secret
//! never prints. Fake is the in-memory key dependents test against.

use std::sync::Arc;

use commonty_app_authn::{prf_salt, verified, Authenticator, Fake, Unlocked, LEGACY_RP_ID, RP_ID};

fn key() -> Fake {
    Fake::new("securityKey", [3; 32]).with_pin("2468")
}

#[test]
fn the_prf_salt_is_fixed_per_input_and_never_the_input() {
    assert_eq!(prf_salt(&[1; 32]), prf_salt(&[1; 32]));
    assert_ne!(prf_salt(&[1; 32]), prf_salt(&[2; 32]));
    assert_ne!(prf_salt(&[1; 32]), [1; 32]);
}

#[test]
fn only_the_uv_flag_marks_the_person_verified_and_short_data_never_does() {
    for len in 0..=32 {
        assert!(!verified(&vec![0xff; len]));
    }
    let mut data = [0u8; 37];
    data[32] = !0x04;
    assert!(!verified(&data));
    data[32] = 0x04;
    assert!(verified(&data));
}

#[test]
fn an_unlocked_secret_never_prints() {
    let u = Unlocked { credential: vec![1, 2], secret: zeroize::Zeroizing::new([0xab; 32]) };
    let shown = format!("{u:?}");
    assert!(shown.contains("credential"));
    assert!(!shown.contains("secret") && !shown.contains("171"), "{shown}");
}

#[test]
fn an_enrolled_key_unlocks_the_same_secret_for_the_same_salt() {
    let k = key();
    let e = k.enroll(b"acct", "ann", &[5; 32], Some("2468")).unwrap();
    let u = k.unlock(&[5; 32], Some("2468")).unwrap();
    assert_eq!(e.credential, u.credential);
    assert_eq!(*e.secret, *u.secret);
    assert_ne!(*k.unlock(&[6; 32], Some("2468")).unwrap().secret, *e.secret);
}

#[test]
fn enrolling_again_replaces_the_accounts_credential() {
    let k = key();
    let first = k.enroll(b"acct", "ann", &[5; 32], Some("2468")).unwrap();
    let second = k.enroll(b"acct", "ann", &[5; 32], Some("2468")).unwrap();
    assert_ne!(first.credential, second.credential);
    assert_eq!(k.rps(), [RP_ID]);
    assert_eq!(k.unlock(&[5; 32], Some("2468")).unwrap().credential, second.credential);
}

#[test]
fn nothing_unlocks_without_the_pin_or_with_a_wrong_one() {
    let k = key();
    assert!(k.enroll(b"acct", "ann", &[5; 32], None).is_err());
    assert!(k.enroll(b"acct", "ann", &[5; 32], Some("0000")).is_err());
    k.enroll(b"acct", "ann", &[5; 32], Some("2468")).unwrap();
    assert!(k.unlock(&[5; 32], None).is_err());
    assert!(k.unlock(&[5; 32], Some("1111")).is_err());
}

#[test]
fn an_answer_without_the_uv_flag_is_refused() {
    let k = key().dropping_uv_flag();
    assert!(k.enroll(b"acct", "ann", &[5; 32], Some("2468")).is_err());
    assert!(k.unlock(&[5; 32], Some("2468")).is_err());
}

#[test]
fn unlock_asks_rp_id_and_old_keys_answer_only_at_the_legacy_host() {
    let k = key().with_legacy(b"acct");
    assert!(k.unlock(&[5; 32], Some("2468")).is_err());
    assert!(k.unlock_at(LEGACY_RP_ID, &[5; 32], Some("2468")).is_ok());
    k.enroll(b"acct", "ann", &[5; 32], Some("2468")).unwrap();
    assert!(k.unlock_at(RP_ID, &[5; 32], Some("2468")).is_ok());
    assert!(k.unlock_at("other.example", &[5; 32], Some("2468")).is_err());
}

#[test]
fn an_unplugged_key_is_not_available_and_refuses() {
    let k = Fake::new("securityKey", [3; 32]).with_builtin_uv();
    k.enroll(b"acct", "ann", &[5; 32], None).unwrap();
    k.unplug();
    assert!(!k.available());
    assert!(k.unlock(&[5; 32], None).is_err());
    k.plug();
    assert!(k.available());
    assert!(k.unlock(&[5; 32], None).is_ok());
}

#[test]
fn an_authenticator_can_be_shared_across_threads_behind_the_trait() {
    let k: Arc<dyn Authenticator> = Arc::new(Fake::new("nativePasskey", [3; 32]).with_builtin_uv());
    assert_eq!(k.way(), "nativePasskey");
    let k2 = Arc::clone(&k);
    let e = std::thread::spawn(move || k2.enroll(b"acct", "ann", &[5; 32], None).unwrap())
        .join()
        .unwrap();
    assert_eq!(*k.unlock(&[5; 32], None).unwrap().secret, *e.secret);
}
