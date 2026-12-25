//! What the users Worker promises its callers: only fleet.json's admin keys
//! make the first invite, its log replays from what it stored and checks on
//! any client, hostile requests get an answer and never a panic, and its
//! shared formats (namespaces, MLS places, hold links) are strict.
use commonty_accounts_core::access::{Service as Svc, Where};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_worker::answers::{health, keepable, nothing_here, Kept, FRESH_SECS, HEALTH_PATH};
use commonty_accounts_worker::content::Namespace;
use commonty_accounts_worker::held::{read_token, token, Ask};
use commonty_accounts_worker::limits::{Limits, ACCOUNT_TRIES, ACCOUNT_WINDOW};
use commonty_accounts_worker::mls::{group_id, place_bytes, place_from};
use commonty_accounts_worker::service::{check_log, Service};
use commonty_accounts_worker::wire::{request, signed_bytes, Act, Sig, Signed, SSH_NAMESPACE};
use ed25519_dalek::SigningKey;
use rand_core::OsRng;
use ssh_key::private::Ed25519Keypair;
use ssh_key::{HashAlg, PrivateKey, SshSig};

fn fleet() -> Key {
    SigningKey::from_bytes(&[200; 32]).verifying_key().to_bytes()
}

fn admin(seed: u8) -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
}

fn admins() -> Vec<String> {
    vec![admin(42).public_key().to_openssh().unwrap()]
}

fn invite(by: &PrivateKey, who: u8) -> Signed {
    let act = Act::Names(Entry {
        signer: fleet(),
        seq: 1,
        action: Action::Invite(SigningKey::from_bytes(&[who; 32]).verifying_key().to_bytes()),
        at: 0,
    });
    let msg = signed_bytes(&fleet(), &act, &fleet());
    let sig = SshSig::sign(by, SSH_NAMESPACE, HashAlg::Sha512, &msg).unwrap();
    request(&act, &fleet(), &Sig::Ssh(sig.to_pem(ssh_key::LineEnding::LF).unwrap()))
}

fn post(s: &mut Service, signed: &Signed) -> (u16, Vec<(String, String)>) {
    let body = serde_json::to_vec(signed).unwrap();
    let r = s.handle("POST", &format!("/v1/{}", signed.action), None, &body, 1000, &mut OsRng);
    (r.status, r.writes.put.into_iter().collect())
}

#[test]
fn only_a_listed_admin_key_makes_the_first_invite() {
    let mut s = Service::new(fleet(), admins());
    assert_ne!(post(&mut s, &invite(&admin(43), 1)).0, 200);
    assert!(s.records().is_empty());
    assert_eq!(post(&mut s, &invite(&admin(42), 1)).0, 200);
    assert_eq!(s.records().len(), 1);
}

#[test]
fn the_log_replays_from_storage_and_checks_only_under_the_admin_keys() {
    let mut s = Service::new(fleet(), admins());
    let (status, stored) = post(&mut s, &invite(&admin(42), 1));
    assert_eq!(status, 200);
    let again = Service::restore(fleet(), admins(), stored).unwrap();
    assert_eq!(again.records(), s.records());
    assert_eq!(again.head(), s.head());
    assert!(check_log(fleet(), &admins(), s.records()).is_ok());
    assert!(check_log(fleet(), &[], s.records()).is_err());
}

#[test]
fn hostile_requests_are_answered_never_taken() {
    let mut s = Service::new(fleet(), admins());
    let bodies: [&[u8]; 5] = [b"", b"{", b"null", b"[1,2,3]", &[0xff; 300]];
    for path in ["/v1/names", "/v1/sign-in", "/v1/batch", "/v1/hold", "/v1/content/read", "/v1/nowhere", "/x"] {
        for body in bodies {
            let r = s.handle("POST", path, None, body, 1000, &mut OsRng);
            assert!((400..500).contains(&r.status), "{path}: {}", r.status);
            assert!(r.writes.put.is_empty());
        }
    }
    assert!(s.records().is_empty());
}

#[test]
fn a_namespace_takes_only_lowercase_hex_keys_and_known_services() {
    let ns = |record: &str, service: &str| Namespace { record: record.into(), service: service.into(), thing: "ab".repeat(32) };
    let good = ns(&"01".repeat(32), "photos");
    let (record, service, thing) = good.parsed().unwrap();
    assert_eq!((record, service, thing), ([1; 32], Svc::Photos, [0xab; 32]));
    assert_ne!(good.storage_key().unwrap(), ns(&"01".repeat(32), "files").storage_key().unwrap());
    for bad in [ns(&"AB".repeat(32), "files"), ns(&"01".repeat(31), "files"), ns(&"01".repeat(32), "mail"), ns("", "")] {
        assert!(bad.parsed().is_err());
        assert!(bad.storage_key().is_err());
    }
}

#[test]
fn an_mls_place_round_trips_and_names_its_own_group() {
    let places = [
        Where::Everything,
        Where::Service(Svc::Files),
        Where::Service(Svc::Movies),
        Where::Thing(Svc::Git, [7; 32]),
        Where::Thing(Svc::Photos, [7; 32]),
    ];
    let mut groups = std::collections::BTreeSet::new();
    for at in &places {
        assert_eq!(place_from(&place_bytes(at)).as_ref(), Some(at));
        assert!(groups.insert(group_id(&[1; 32], at)));
        assert_ne!(group_id(&[1; 32], at), group_id(&[2; 32], at));
    }
    for junk in [&[][..], &[9], &[1, 9], &[2, 0, 1, 2]] {
        assert_eq!(place_from(junk), None);
    }
}

#[test]
fn a_hold_link_reads_back_only_under_the_users_key_and_untouched() {
    let users = SigningKey::from_bytes(&[9; 32]);
    let ask = Ask { account: [1; 32], key: [2; 32], by: [3; 32], since: 100, expires: 2000 };
    let t = token(&users, &ask);
    assert_eq!(read_token(&users.verifying_key(), &t), Some(ask));
    assert_eq!(read_token(&SigningKey::from_bytes(&[8; 32]).verifying_key(), &t), None);
    let mut bent = t.clone().into_bytes();
    bent[10] = if bent[10] == b'A' { b'B' } else { b'A' };
    assert_eq!(read_token(&users.verifying_key(), std::str::from_utf8(&bent).unwrap()), None);
    assert_eq!(read_token(&users.verifying_key(), "not a token"), None);
    assert_eq!(read_token(&users.verifying_key(), &"A".repeat(5000)), None);
}

#[test]
fn password_tries_per_account_stop_at_the_limit_until_the_window_ends() {
    let mut l = Limits::default();
    for _ in 0..ACCOUNT_TRIES {
        assert!(l.sign_in("David", None, 10));
    }
    // the name counts whatever its case
    assert!(!l.sign_in("david", None, 11));
    assert!(l.sign_in("lingyun", None, 11));
    assert!(l.sign_in("david", None, 10 + ACCOUNT_WINDOW));
}

#[test]
fn only_public_tables_are_kept_and_only_while_fresh() {
    assert!(keepable("GET", "/v1/log", None));
    assert!(!keepable("GET", "/v1/log", Some("fresh=1")));
    assert!(!keepable("POST", "/v1/roots", None));
    let mut k = Kept::default();
    k.put("/v1/log".into(), "body".into(), 100);
    assert_eq!(k.get("/v1/log", 100 + FRESH_SECS - 1), Some("body"));
    assert_eq!(k.get("/v1/log", 100 + FRESH_SECS), None);
}

#[test]
fn the_status_question_is_answered_and_is_not_asked_from_outside() {
    assert_eq!(health(true), r#"{"errors":[]}"#);
    assert_eq!(health(false), r#"{"errors":[{"kind":"own","of":"database-unreachable"}]}"#);
    assert!(nothing_here(HEALTH_PATH), "the public front answers 404");
}
