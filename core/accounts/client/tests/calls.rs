// Each call a device makes of the users service, by what it changes there and
// who it is refused to.
use commonty_accounts::transport::{Answer, Local, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry, Key, HEARTBEAT_GAP};
use commonty_accounts_core::{policy, signin};
use commonty_accounts_worker::closing;
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

fn public(i: u8) -> Key {
    Speaker::public(&key(i))
}

fn machine_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

// answers may be changed on their way back
#[derive(Clone)]
struct Lies {
    w: Local,
    change: Arc<Mutex<Option<Value>>>,
}

impl Transport for Lies {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        let mut a = self.w.call(method, path, body)?;
        if path.starts_with("/v1/mail-key/") {
            if let Some(v) = self.change.lock().unwrap().clone() {
                a.body = v.to_string().into_bytes();
                a.status = 200;
            }
        }
        Ok(a)
    }
}

// david, the fleet's owner, and ravi, a member: invite key `i`, root `i + 1`,
// device `i + 2`
struct Fleet {
    t: Lies,
    u: Users,
    david: Key,
    ravi: Key,
}

const DAVID: (u8, u8) = (2, 3); // root, device
const RAVI: (u8, u8) = (11, 12);

fn fleet_of_two() -> Fleet {
    let owner = public(200);
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let w = Local::new(Worker::new(owner, admins.clone()));
    *w.now.lock().unwrap() = machine_now();
    w.service.lock().unwrap().set_names_key(key(77));
    let t = Lies { w, change: Default::default() };
    let u = Users::new(Box::new(t.clone()), owner, admins);
    u.set_names_key(Some(public(77)));
    let act = Act::Names(Entry {
        signer: owner,
        seq: Users::next_names_seq(&u.state().unwrap(), &owner),
        action: Action::Invite(public(1)),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let david = u.sign_up(&key(1), "david", &key(DAVID.0), &key(DAVID.1), None).unwrap();
    u.invite(&david, &key(DAVID.1), &public(10), None, None).unwrap();
    let ravi = u.sign_up(&key(10), "ravi", &key(RAVI.0), &key(RAVI.1), None).unwrap();
    Fleet { t, u, david, ravi }
}

impl Fleet {
    fn later(&self, secs: u64) {
        self.t.w.advance(secs);
    }

    fn admin(&self, who: &Key) -> bool {
        self.u.state().unwrap().names.accounts.iter().find(|a| a.key == *who).unwrap().admin
    }

    fn policy(&self, who: &Key) -> policy::Status {
        policy::current(&self.u.state().unwrap().policies, who).status
    }

    fn closed(&self, who: &Key) -> bool {
        closing::current(&self.u.state().unwrap().closing, who).status != closing::Status::Open
    }

    fn ways(&self, who: &Key) -> signin::Ways {
        let st = self.u.state().unwrap();
        st.signin.accounts[signin::find(&st.signin, who).unwrap()].clone()
    }
}

#[test]
fn admins_are_made_and_unmade() {
    let f = fleet_of_two();
    let (d, r) = (key(DAVID.1), key(RAVI.1));
    assert!(f.u.make_admin(&f.david, &d, &f.ravi).unwrap());
    assert!(f.admin(&f.ravi));
    f.u.invite(&f.david, &d, &public(20), None, None).unwrap();
    let mia = f.u.sign_up(&key(20), "mia", &key(21), &key(22), None).unwrap();
    // an admin proposes, and only the owner approves
    assert!(!f.u.make_admin(&f.ravi, &r, &mia).unwrap());
    assert!(!f.admin(&mia));
    assert!(!f.u.make_admin(&f.ravi, &r, &mia).unwrap(), "proposed already: nothing to send");
    assert!(f.u.make_admin(&f.david, &d, &mia).unwrap());
    assert!(f.admin(&mia));
    f.u.make_member(&f.david, &d, &mia).unwrap();
    assert!(!f.admin(&mia));
}

#[test]
fn an_invite_is_listed_until_it_is_taken_back() {
    let f = fleet_of_two();
    let d = key(DAVID.1);
    f.u.invite(&f.david, &d, &public(30), Some("mia@example.net"), None).unwrap();
    let open = f.u.open_invites(&f.david, &d, machine_now()).unwrap();
    let mia = open.iter().find(|i| i.key == public(30)).expect("listed");
    assert_eq!(mia.email.as_deref(), Some("mia@example.net"));
    assert!(mia.at.is_some());
    assert!(f.u.open_invites(&f.ravi, &key(RAVI.1), machine_now()).is_err(), "not for a member");
    f.u.cancel_invite(&f.david, &d, &public(30)).unwrap();
    assert!(!f.u.open_invites(&f.david, &d, machine_now()).unwrap().iter().any(|i| i.key == public(30)));
    f.u.change_email(&f.david, &d, 1, "david@example.net").unwrap();
    assert!(f.u.change_email(&f.david, &key(RAVI.1), 2, "not-david@example.net").is_err());
}

#[test]
fn a_ban_is_extended_and_purged_by_an_admin() {
    let f = fleet_of_two();
    let d = key(DAVID.1);
    assert!(f.u.ban_member(&f.ravi, &key(RAVI.1), &f.david).is_err());
    f.u.ban_member(&f.david, &d, &f.ravi).unwrap();
    let policy::Status::Export { since, deadline } = f.policy(&f.ravi) else { panic!("not banned") };
    f.u.extend_export(&f.david, &d, &f.ravi, deadline + 100).unwrap();
    assert_eq!(f.policy(&f.ravi), policy::Status::Export { since, deadline: deadline + 100 });
    assert!(f.u.purge_member(&f.david, &d, &f.ravi).is_err(), "before its time");
    f.later(31 * 86_400);
    f.u.purge_member(&f.david, &d, &f.ravi).unwrap();
    assert!(matches!(f.policy(&f.ravi), policy::Status::Purged { .. }));
}

#[test]
fn an_account_is_closed_by_its_recovery_key_and_opened_again() {
    let f = fleet_of_two();
    assert!(f.u.close_account(&f.ravi, &key(RAVI.1)).is_err(), "a device closes nothing");
    assert!(!f.closed(&f.ravi));
    f.u.close_account(&f.ravi, &key(RAVI.0)).unwrap();
    assert!(f.closed(&f.ravi));
    f.u.restore_account(&f.ravi, &key(RAVI.1)).unwrap();
    assert!(!f.closed(&f.ravi));
}

#[test]
fn a_device_counts_as_signed_in_once_a_day() {
    let f = fleet_of_two();
    let r = key(RAVI.1);
    let seen = |f: &Fleet| f.u.state().unwrap().names.accounts.iter().find(|a| a.key == f.ravi).unwrap().seen;
    let first = seen(&f);
    assert!(!f.u.heartbeat_if_due(&f.ravi, &r, first + HEARTBEAT_GAP - 1).unwrap());
    assert!(!f.u.heartbeat_if_due(&public(99), &r, first + HEARTBEAT_GAP).unwrap(), "no such account");
    f.later(HEARTBEAT_GAP);
    assert!(f.u.heartbeat_if_due(&f.ravi, &r, first + HEARTBEAT_GAP).unwrap());
    assert_eq!(seen(&f), first + HEARTBEAT_GAP);
}

#[test]
fn a_removal_is_contested_cancelled_or_disputed() {
    let f = fleet_of_two();
    let (root, device) = (key(RAVI.0), key(RAVI.1));
    let listed = |k: u8| f.ways(&f.ravi).ways.iter().any(|w| w.key == public(k));
    let asked = |k: u8| f.ways(&f.ravi).pending.iter().any(|p| p.key == public(k));
    // two more devices the first one approves
    f.u.add_way(&f.ravi, &device, &key(40), signin::DEVICE, None).unwrap();
    let w = signin::Way { key: public(41), kind: signin::DEVICE };
    f.u.add_way_proven(&f.ravi, &device, w, f.u.proof(&f.ravi, &w, &key(41))).unwrap();
    assert!(listed(40) && listed(41));
    f.u.remove_way(&f.ravi, &root, &public(40)).unwrap();
    assert!(asked(40));
    f.u.contest(&f.ravi, &device).unwrap();
    assert!(!asked(40) && listed(40));
    f.later(2 * 3600);
    f.u.remove_way(&f.ravi, &device, &public(40)).unwrap();
    assert!(asked(40));
    f.u.dispute_removal(&f.ravi, &key(41), &public(40)).unwrap();
    assert!(f.ways(&f.ravi).pending.iter().any(|p| p.key == public(40) && p.disputed));
    f.u.cancel_removal(&f.ravi, &root, &public(40)).unwrap();
    assert!(!asked(40) && listed(40));
}

#[test]
fn only_the_device_that_asked_for_a_new_recovery_key_completes_it_with_that_key() {
    let f = fleet_of_two();
    let (device, other, new) = (key(RAVI.1), key(40), key(50));
    f.t.w.service.lock().unwrap().set_root_ask(true);
    f.u.add_way(&f.ravi, &device, &other, signin::DEVICE, None).unwrap();
    f.u.ask_root(&f.ravi, &device, &new).unwrap();
    assert!(f.u.rotate_root_by_device(&f.ravi, &other, &new).is_err());
    assert!(f.u.rotate_root_by_device(&f.ravi, &device, &key(51)).is_err());
    assert!(f.u.rotate_root_by_device(&public(99), &device, &new).is_err());
    let step = f.u.rotate_root_by_device(&f.ravi, &device, &new).unwrap();
    assert!(f.u.send_signed(&step).is_err(), "before the wait");
    f.u.cancel_root(&f.ravi, &other).unwrap();
    assert!(f.ways(&f.ravi).root_ask.is_none());
    assert!(f.u.rotate_root_by_device(&f.ravi, &device, &new).is_err());
}

#[test]
fn the_tmdb_token_is_given_to_a_members_way_and_checked() {
    let f = fleet_of_two();
    let ask = |who: &Key, by: u8| f.u.tmdb_token(who, &key(by), machine_now());
    assert_eq!(ask(&f.ravi, RAVI.1).unwrap(), None);
    let set = |t: &str| f.t.w.service.lock().unwrap().set_tmdb(Some(t.to_string()));
    set("abc.DEF-1");
    assert_eq!(ask(&f.ravi, RAVI.1).unwrap().as_deref(), Some("abc.DEF-1"));
    assert!(ask(&f.ravi, 99).is_err());
    let long = "a".repeat(4097);
    for bad in ["", "a b", "a\nb", long.as_str()] {
        set(bad);
        assert!(ask(&f.ravi, RAVI.1).map_or(true, |t| t.is_none()), "{:?}", &bad[..bad.len().min(8)]);
    }
    set(&"a".repeat(4096));
    assert!(ask(&f.ravi, RAVI.1).unwrap().is_some());
}

#[test]
fn mail_is_sealed_only_to_a_key_the_members_own_device_published() {
    let f = fleet_of_two();
    let device = key(RAVI.1);
    let st = f.u.state().unwrap();
    assert_eq!(f.u.mail_key(&f.ravi).unwrap(), None);
    assert!(f.u.publish_mail_key(&f.ravi, &device, 1, &[8; 32]).unwrap());
    assert!(!f.u.publish_mail_key(&f.ravi, &device, 1, &[8; 32]).unwrap(), "unmoved");
    assert_eq!(f.u.mail_key(&f.ravi).unwrap(), Some((1, [8; 32], 1)));
    assert_eq!(f.u.verified_mail_key(&st, &f.ravi).unwrap(), (1, [8; 32]));
    assert_eq!(f.u.mail_keys_seen(), [(f.ravi, 1, 1, Some([8; 32]))]);
    // as any signer would have the answer read
    let answer = |by: u8, signs: u8, seq: u64, gen: u64, k: [u8; 32]| {
        let msg = commonty_accounts_worker::mailside::mail_key_bytes(&f.u.owner(), &f.ravi, &public(by), seq, gen, &k);
        json!({ "gen": gen, "key": hex::encode(k), "seq": seq, "by": hex::encode(public(by)),
            "sig": hex::encode(Speaker::sign(&key(signs), &msg)) })
    };
    let told = |v: Value| {
        *f.t.change.lock().unwrap() = Some(v);
        f.u.verified_mail_key(&st, &f.ravi)
    };
    assert_eq!(told(answer(RAVI.0, RAVI.0, 1, 1, [8; 32])).unwrap(), (1, [8; 32]), "the recovery key may");
    assert!(told(answer(DAVID.1, DAVID.1, 2, 2, [9; 32])).is_err(), "another member's device");
    assert!(told(answer(RAVI.1, DAVID.1, 2, 2, [9; 32])).is_err(), "not its signature");
    *f.t.change.lock().unwrap() = None;
    assert!(f.u.publish_mail_key(&f.ravi, &device, 2, &[9; 32]).unwrap());
    assert_eq!(f.u.verified_mail_key(&st, &f.ravi).unwrap(), (2, [9; 32]));
    // never an older generation; within one, another key only with a higher
    // count, and the same key whatever its count, which is then the one held
    assert!(told(answer(RAVI.1, RAVI.1, 3, 1, [8; 32])).is_err());
    for seq in [1, 2] {
        assert!(told(answer(RAVI.1, RAVI.1, seq, 2, [6; 32])).is_err());
    }
    assert_eq!(told(answer(RAVI.1, RAVI.1, 1, 2, [9; 32])).unwrap(), (2, [9; 32]));
    assert_eq!(f.u.mail_keys_seen(), [(f.ravi, 1, 2, Some([9; 32]))]);
    assert_eq!(told(answer(RAVI.1, RAVI.1, 2, 2, [9; 32])).unwrap(), (2, [9; 32]));
    // what is kept across runs only moves forward
    f.u.remember_mail_keys(&[(f.ravi, 1, 9, None)]);
    f.u.remember_mail_keys(&[(f.david, 4, 5, None)]);
    assert!(told(answer(RAVI.1, RAVI.1, 2, 8, [9; 32])).is_err());
    let mut seen = f.u.mail_keys_seen();
    seen.sort_by_key(|s| s.1);
    assert_eq!(seen, [(f.ravi, 1, 9, None), (f.david, 4, 5, None)]);
    // the count starts again once the device that published the last key is
    // removed: a newer generation is newer whatever its count, an older one never
    assert_eq!(told(answer(RAVI.1, RAVI.1, 1, 10, [7; 32])).unwrap(), (10, [7; 32]));
    assert!(told(answer(RAVI.1, RAVI.1, 3, 9, [9; 32])).is_err());
    assert!(told(answer(DAVID.1, DAVID.1, 1, 11, [6; 32])).is_err(), "another member's device");
    // what was kept before does not take the place of what was seen since
    f.u.remember_mail_keys(&[(f.ravi, 2, 9, None), (f.ravi, 5, 10, Some([4; 32]))]);
    assert!(f.u.mail_keys_seen().contains(&(f.ravi, 1, 10, Some([7; 32]))));
    assert_eq!(told(answer(RAVI.1, RAVI.1, 2, 10, [5; 32])).unwrap(), (10, [5; 32]));
    *f.t.change.lock().unwrap() = None;
    assert!(f.u.verified_mail_key(&st, &public(99)).is_err());
}

#[test]
fn a_months_tokens_are_taken_from_the_wallet_once_each() {
    use commonty_accounts::tokens::Wallet;
    let f = fleet_of_two();
    let month = commonty_accounts_worker::allowance::month_of(machine_now());
    f.t.w.service.lock().unwrap().set_allowance(Some([44; 32]), Some(public(93)));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tokens.json");
    let w = Wallet::at(path.clone(), &commonty_accounts_worker::allowance::ALLOWANCE).unwrap();
    assert_eq!((w.left(), w.take_tokens(1)), (0, vec![]));
    let witness = f.u.token_key(&commonty_accounts_worker::allowance::ALLOWANCE, month).unwrap();
    assert!(w.refill(&f.u, &f.ravi, &key(RAVI.1), &[1; 32]).is_err(), "a key the boxes did not see");
    let n = w.refill(&f.u, &f.ravi, &key(RAVI.1), &witness).unwrap();
    assert!(n > 2);
    assert_eq!(w.left(), n);
    let two = w.take_tokens(2);
    assert_eq!(two.len(), 2);
    assert!(two[0] != two[1] && two[0].len() > 20);
    assert_eq!(Wallet::at(path.clone(), &commonty_accounts_worker::allowance::ALLOWANCE).unwrap().left(), n - 2);
    // a later month's none of these
    assert!(w.take_tokens_at(1, machine_now() + 40 * 86_400).is_empty());
    assert_eq!(Wallet::at(path, &commonty_accounts_worker::allowance::ALLOWANCE).unwrap().left(), 0);
    // a wallet that cannot be read now is an error, not an empty one
    assert!(Wallet::at(dir.path().to_path_buf(), &commonty_accounts_worker::allowance::ALLOWANCE).is_err());
}

// Stamps (docs/design/people.md): a few at a time, by any device, until the
// account's month is used up
#[test]
fn stamps_come_a_few_at_a_time_until_the_month_is_used_up() {
    use commonty_accounts::tokens::Wallet;
    use commonty_accounts_worker::allowance::{month_of, STAMP};
    let f = fleet_of_two();
    f.t.w.service.lock().unwrap().set_allowance(Some([44; 32]), Some(public(93)));
    let witness = f.u.token_key(&STAMP, month_of(machine_now())).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut had = std::collections::BTreeSet::new();
    for n in 0..STAMP.batches {
        // another device each time: a wallet of its own
        let w = Wallet::at(dir.path().join(n.to_string()), &STAMP).unwrap();
        assert_eq!(w.refill(&f.u, &f.ravi, &key(RAVI.1), &witness).unwrap(), STAMP.units as usize);
        // some left: nothing more is asked
        assert_eq!(w.take_tokens(2).len(), 2);
        assert_eq!(w.refill(&f.u, &f.ravi, &key(RAVI.1), &witness).unwrap(), STAMP.units as usize - 2);
        had.extend(w.take_tokens(9));
    }
    assert_eq!(had.len(), STAMP.batches * (STAMP.units as usize - 2));
    let w = Wallet::at(dir.path().join("more"), &STAMP).unwrap();
    assert!(w.refill(&f.u, &f.ravi, &key(RAVI.1), &witness).unwrap_err().contains("given already"));
}
