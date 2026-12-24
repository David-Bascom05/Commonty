//! What commonty-accounts promises the app and the command: invite codes
//! survive typing and catch typos, way secrets and passwords follow fixed
//! rules, the users service is reached only over https or on this machine,
//! and a log is believed only when it checks under the fleet's admin keys.
use commonty_accounts::codes::{base32, invite_code, invite_key, parse_invite_code, unbase32};
use commonty_accounts::ownership::{open, seal, sign_record};
use commonty_accounts::strength::{check, Weak};
use commonty_accounts_local::Local;
use commonty_accounts::transport::safe_url;
use commonty_accounts::ways::{salt, way_secret};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts::worker::wire::{Act, SSH_NAMESPACE};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_core::signin::{PASSKEY, PASSWORD, SECURITY_KEY};
use ed25519_dalek::SigningKey;
use serde_json::json;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn admins() -> Vec<String> {
    vec![admin().public_key().to_openssh().unwrap()]
}

fn fleet() -> [u8; 32] {
    Speaker::public(&key(200))
}

fn local() -> Local {
    let l = Local::new(Worker::new(fleet(), admins()));
    *l.now.lock().unwrap() = 1_800_000_000;
    l
}

// the admin key's first invite for key `i`, then its sign-up as `name`
fn first_sign_up(u: &Users, i: u8, name: &str) -> Result<[u8; 32], String> {
    let st = u.state()?;
    let act = Act::Names(Entry {
        signer: fleet(),
        seq: Users::next_names_seq(&st, &fleet()),
        action: Action::Invite(Speaker::public(&key(i))),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({}))?;
    u.sign_up(&key(i), name, &key(i + 1), &key(i + 2), None)
}

#[test]
fn an_invite_code_reads_back_as_typed_and_catches_a_typo() {
    let secret = [0x3c; 16];
    let code = invite_code(&secret);
    assert_eq!(*parse_invite_code(&code).unwrap(), secret);
    // case, dashes and the misread letters do not matter
    let loose = code.to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l");
    assert_eq!(*parse_invite_code(&loose).unwrap(), secret);
    let mut typo = code.clone().into_bytes();
    typo[0] = if typo[0] == b'Z' { b'Y' } else { b'Z' };
    assert!(parse_invite_code(std::str::from_utf8(&typo).unwrap()).is_err());
    assert!(parse_invite_code(&code[..code.len() - 2]).is_err());
    assert!(parse_invite_code("UUUUU").is_err());
    assert!(parse_invite_code("").is_err());
}

#[test]
fn the_invite_key_comes_from_the_code_alone() {
    let a = invite_key(&[1; 16]);
    assert_eq!(a.verifying_key(), invite_key(&[1; 16]).verifying_key());
    assert_ne!(a.verifying_key(), invite_key(&[2; 16]).verifying_key());
}

#[test]
fn base32_round_trips_any_bytes() {
    for n in 0..40u8 {
        let bytes: Vec<u8> = (0..n).map(|i| i.wrapping_mul(37).wrapping_add(n)).collect();
        assert_eq!(unbase32(&base32(&bytes)).unwrap(), bytes);
    }
    assert_eq!(unbase32("U"), None);
}

#[test]
fn a_way_secret_is_fixed_per_kind_and_a_salt_per_fleet_and_kind() {
    let unlocked = [5u8; 32];
    assert_eq!(*way_secret(PASSKEY, &unlocked), *way_secret(PASSKEY, &unlocked));
    let kinds = [SECURITY_KEY, PASSKEY, PASSWORD];
    for a in kinds {
        for b in kinds.iter().filter(|b| **b != a) {
            assert_ne!(*way_secret(a, &unlocked), *way_secret(*b, &unlocked));
            assert_ne!(salt(&[0; 32], a), salt(&[0; 32], *b));
        }
        assert_ne!(salt(&[0; 32], a), salt(&[1; 32], a));
    }
}

#[test]
fn a_password_is_long_unlisted_and_hard_to_guess() {
    assert_eq!(check("short", &[]), Err(Weak::TooShort));
    assert_eq!(check("passwordpassword", &[]), Err(Weak::Common));
    assert_eq!(check("lingyunexample2026", &["lingyunexample"]), Err(Weak::Guessable));
    assert_eq!(check("copper-lantern-drifts-north-17", &[]), Ok(()));
}

#[test]
fn the_users_service_is_reached_over_https_or_on_this_machine_only() {
    assert!(safe_url("https://users.commonty.org").is_ok());
    for ok in ["http://127.0.0.1:8787", "http://localhost/v1", "http://[::1]:9"] {
        assert!(safe_url(ok).is_ok(), "{ok}");
    }
    for bad in ["http://users.commonty.org", "http://127.0.0.1.evil.org", "ftp://127.0.0.1", "users.commonty.org"] {
        assert!(safe_url(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_signed_up_name_is_the_accounts_and_its_invite_key_dies() {
    let u = Users::new(Box::new(local()), fleet(), admins());
    let account = first_sign_up(&u, 10, "lingyun").unwrap();
    let st = u.state().unwrap();
    assert_eq!(st.account_named("lingyun"), Some(account));
    assert_eq!(Users::account_of_way(&st, &Speaker::public(&key(12))), Some(account));
    assert!(u.sign_up(&key(10), "other", &key(11), &key(12), None).is_err());
}

#[test]
fn a_log_is_believed_only_under_the_fleets_admin_keys() {
    let l = local();
    let u = Users::new(Box::new(l.clone()), fleet(), admins());
    first_sign_up(&u, 10, "lingyun").unwrap();
    let stranger = Users::new(Box::new(l), fleet(), vec![]);
    assert!(stranger.state().is_err());
}

#[test]
fn an_ownership_record_opens_for_each_admin_it_was_sealed_to_and_nobody_else() {
    let record = sign_record(&fleet(), &[3; 32], &[4; 32], &key(5), 7);
    let secrets = [crypto_box::SecretKey::from([20; 32]), crypto_box::SecretKey::from([21; 32])];
    let publics: Vec<[u8; 32]> = secrets.iter().map(|s| *s.public_key().as_bytes()).collect();
    let copies = seal(&record, &publics).unwrap();
    for s in &secrets {
        assert_eq!(open(&copies, s).unwrap(), record);
    }
    assert!(open(&copies, &crypto_box::SecretKey::from([22; 32])).is_err());
    assert!(seal(&record, &[]).is_err());
}
