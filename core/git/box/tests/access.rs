// An organisation's repository judged by its access record at the box: the
// record a device brings is checked against the names log, what the box
// kept is never replaced, and changes that conflict or do not check are
// passed over.
use commonty_accounts::transport::Local;
use commonty_accounts::worker::orgs::Stored;
use commonty_accounts::worker::service::Service as Worker;
use commonty_accounts::worker::ssh_key;
use commonty_accounts::worker::wire::{Act, SSH_NAMESPACE};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::access::{allows, Kind, Rung, Service, Where};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_git_box::access::{extend_record, repo_thing};
use commonty_git_box::names::Checked;
use ed25519_dalek::SigningKey;
use serde_json::json;

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn hexs(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

// david (root key 5) founds acme and gives carol Write on its repository
// "site", kept in his space
fn world() -> (Users, Vec<Stored>, Key, Key) {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = now();
    let u = Users::new(Box::new(local), fleet, admins);
    let st = u.state().unwrap();
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(Speaker::public(&key(1))), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let d = u.sign_up(&key(1), "david", &key(5), &key(2), None).unwrap();
    u.invite(&d, &key(2), &Speaker::public(&key(10)), None, None).unwrap();
    let carol = u.sign_up(&key(10), "carol", &key(11), &key(12), None).unwrap();
    let acme = u.found(&d, &key(2), "acme").unwrap();
    let rec = u.access_create(&d, &key(2), &acme, Kind::Work).unwrap();
    let space = Speaker::public(&key(5));
    let at = json!({"thing": ["git", hexs(&repo_thing(&space, "site"))]});
    u.access_change(&rec, 1, &d, &key(2), &json!({"do": "grant", "who": {"person": hexs(&carol)}, "rung": "write", "at": at})).unwrap();
    let changes = u.access_read(&rec, &d, &key(2)).unwrap().changes;
    (u, changes, space, carol)
}

fn checked(u: &Users) -> Checked {
    Checked { fleet: u.owner(), admins: u.admins().to_vec(), records: u.records(), state: u.state().unwrap() }
}

#[test]
fn a_record_brought_by_a_device_is_checked_and_kept_for_good() {
    let (u, changes, space, carol) = world();
    let log = checked(&u);
    let repo = Where::Thing(Service::Git, repo_thing(&space, "site"));
    // first seen: the whole record is taken
    let (a, taken) = extend_record(&log, &[], &changes, &space, now()).unwrap();
    assert!(allows(&a, &carol, &repo, Rung::Write));
    assert!(!allows(&a, &carol, &repo, Rung::Manage));
    assert_eq!(taken, changes);
    // a device brings the grant changed after the fact: the kept one stands
    let mut forged = changes[1].clone();
    forged.change.op = forged.change.op.replace("write", "manage");
    let (a, taken) = extend_record(&log, &changes, &[forged.clone()], &space, now()).unwrap();
    assert!(!allows(&a, &carol, &repo, Rung::Manage));
    assert!(taken.is_empty());
    // or a shorter record: nothing goes back
    let (a, _) = extend_record(&log, &changes, &changes[..1], &space, now()).unwrap();
    assert!(allows(&a, &carol, &repo, Rung::Write));
    // a next change that does not chain, beside one that does: only the real one
    let mut junk = changes[1].clone();
    junk.change.index = 2;
    let (_, taken) = extend_record(&log, &changes[..1], &[junk, changes[1].clone()], &space, now()).unwrap();
    assert_eq!(taken, vec![changes[1].clone()]);
    // first seen with a forged change: it never checks, the start is taken
    let (a, taken) = extend_record(&log, &[], &[changes[0].clone(), forged], &space, now()).unwrap();
    assert!(!allows(&a, &carol, &repo, Rung::Write));
    assert_eq!(taken.len(), 1);
}

#[test]
fn a_record_is_only_its_owners_spaces() {
    let (u, changes, _, _) = world();
    let log = checked(&u);
    // carol's root is not the founder's: her space takes none of acme's
    assert!(extend_record(&log, &[], &changes, &Speaker::public(&key(11)), now()).is_none());
}
