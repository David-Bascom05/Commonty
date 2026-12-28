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
use commonty_git_box::access::{extend_record, may_push, repo_thing, Record};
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
    world_with(false)
}

// with `second`, carol is also given Manage by a grant naming the
// repository "SITE"
fn world_with(second: bool) -> (Users, Vec<Stored>, Key, Key) {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = now();
    local.service.lock().unwrap().set_names_key(names_key());
    let u = Users::new(Box::new(local), fleet, admins);
    u.set_names_key(Some(Speaker::public(&names_key())));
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
    if second {
        let at = json!({"thing": ["git", hexs(&repo_thing(&space, "SITE"))]});
        u.access_change(&rec, 2, &d, &key(2), &json!({"do": "grant", "who": {"person": hexs(&carol)}, "rung": "manage", "at": at})).unwrap();
    }
    let changes = u.access_read(&rec, &d, &key(2)).unwrap().changes;
    (u, changes, space, carol)
}

fn names_key() -> SigningKey {
    key(77)
}

fn checked(u: &Users) -> Checked {
    Checked {
        fleet: u.owner(),
        names_key: Some(Speaker::public(&names_key())),
        admins: u.admins().to_vec(),
        records: u.records(),
        state: u.state().unwrap(),
    }
}

fn checked_ok(r: Record) -> (commonty_accounts_core::access::Access, Vec<Stored>, Vec<Stored>) {
    match r {
        Record::Checked { access, taken, aside } => (*access, taken, aside),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_record_brought_by_a_device_is_checked_and_kept_for_good() {
    let (u, changes, space, carol) = world();
    let log = checked(&u);
    let repo = Where::Thing(Service::Git, repo_thing(&space, "site"));
    // first seen: the whole record is taken
    let (a, taken, _) = checked_ok(extend_record(&log, &[], &changes, &space, now()));
    assert!(allows(&a, &carol, &repo, Rung::Write));
    assert!(!allows(&a, &carol, &repo, Rung::Manage));
    assert_eq!(taken, changes);
    // a device brings the grant changed after the fact: it never checks,
    // the kept one stands
    let mut forged = changes[1].clone();
    forged.change.op = forged.change.op.replace("write", "manage");
    let (a, taken, aside) = checked_ok(extend_record(&log, &changes, &[forged.clone()], &space, now()));
    assert!(!allows(&a, &carol, &repo, Rung::Manage));
    assert!(taken.is_empty() && aside.is_empty());
    // or a shorter record: nothing goes back
    let (a, _, _) = checked_ok(extend_record(&log, &changes, &changes[..1], &space, now()));
    assert!(allows(&a, &carol, &repo, Rung::Write));
    // a next change that does not chain, beside one that does: only the real one
    let mut junk = changes[1].clone();
    junk.change.index = 2;
    let (_, taken, _) = checked_ok(extend_record(&log, &changes[..1], &[junk.clone(), changes[1].clone()], &space, now()));
    assert_eq!(taken, vec![changes[1].clone()]);
    // a kept change that never checked beside the real one is set aside
    let (a, _, aside) = checked_ok(extend_record(&log, &[changes[0].clone(), forged.clone(), changes[1].clone()], &[], &space, now()));
    assert!(allows(&a, &carol, &repo, Rung::Write));
    assert_eq!(aside, vec![forged.clone()]);
    // alone at its index it stops the record: nothing served from less
    assert!(matches!(extend_record(&log, &[changes[0].clone(), forged], &[], &space, now()), Record::Stopped(1)));
    // and a kept change the names log does not reach yet stops it too
    let short = Checked { records: log.records[..changes[1].names_at as usize - 1].to_vec(), ..checked(&u) };
    assert!(matches!(extend_record(&short, &changes, &[], &space, now()), Record::Stopped(_)));
}

// A change a newer version made: of a kind of thing this box does not know it
// is taken like any other, and what comes after it still counts. One the box
// cannot read at all stops the record, where the Worker placed it: the access
// from before it is not served, it may be the one that takes somebody out
#[test]
fn a_change_of_an_unknown_kind_never_leaves_the_old_access() {
    let (u, before, space, carol) = world();
    let (d, rec) = (u.state().unwrap().account_named("david").unwrap(), commonty_accounts::users::hex32(&before[0].change.record).unwrap());
    let repo = Where::Thing(Service::Git, repo_thing(&space, "site"));
    let at = json!({"thing": ["kind-9", hexs(&[7; 32])]});
    u.access_change(&rec, 2, &d, &key(2), &json!({"do": "grant", "who": {"person": hexs(&carol)}, "rung": "read", "at": at})).unwrap();
    u.access_change(&rec, 3, &d, &key(2), &json!({"do": "ungrant", "who": {"person": hexs(&carol)}, "at": commonty_accounts::worker::orgs::where_json(&repo)})).unwrap();
    let after = u.access_read(&rec, &d, &key(2)).unwrap().changes;
    let log = checked(&u);
    let (a, taken, _) = checked_ok(extend_record(&log, &before, &after, &space, now()));
    assert_eq!(taken.len(), 2);
    assert!(!allows(&a, &carol, &repo, Rung::Read), "the removal after it counts");

    // what no version here can read, with and without the Worker's word
    let mut odd = after[2].clone();
    odd.change.op = json!({"do": "somethingNew", "who": {"person": hexs(&carol)}}).to_string();
    let prev: [u8; 32] = commonty_accounts::users::hex32(&before[1].hash).unwrap();
    let hash = commonty_accounts::worker::orgs::stored_hash(&prev, &odd.change, odd.names_at);
    odd.hash = hexs(&hash);
    let (a, taken, _) = checked_ok(extend_record(&log, &before, &[odd.clone()], &space, now()));
    assert!(allows(&a, &carol, &repo, Rung::Write) && taken.is_empty(), "anybody's own words stop nothing");
    let word = commonty_accounts::worker::orgs::attest_bytes(&log.fleet, &rec, 2, &hash, &prev);
    odd.attest = hexs(&Speaker::sign(&names_key(), &word));
    assert!(matches!(extend_record(&log, &before, &[odd], &space, now()), Record::Stopped(2)));
}

#[test]
fn the_workers_word_orders_a_record_and_two_of_its_words_fail_closed() {
    // two Workers with the same names log, each taking another change at
    // index 1 of david's own record: both check
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let t = now();
    let mk = || {
        let local = Local::new(Worker::new(fleet, admins.clone()));
        *local.now.lock().unwrap() = t;
        local.service.lock().unwrap().set_names_key(names_key());
        let u = Users::new(Box::new(local), fleet, admins.clone());
        u.set_names_key(Some(Speaker::public(&names_key())));
        let st = u.state().unwrap();
        let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(Speaker::public(&key(1))), at: 0 });
        let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
        u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
        let d = u.sign_up(&key(1), "david", &key(5), &key(2), None).unwrap();
        let rec = u.access_create(&d, &key(2), &d, Kind::Personal).unwrap();
        (u, d, rec)
    };
    let (ua, d, rec) = mk();
    let (ub, _, _) = mk();
    assert_eq!(ua.records().last().unwrap().hash, ub.records().last().unwrap().hash);
    ua.access_change(&rec, 1, &d, &key(2), &json!({"do": "addTeam", "name": "one"})).unwrap();
    ub.access_change(&rec, 1, &d, &key(2), &json!({"do": "addTeam", "name": "two"})).unwrap();
    let a = ua.access_read(&rec, &d, &key(2)).unwrap().changes;
    let b = ub.access_read(&rec, &d, &key(2)).unwrap().changes;
    assert_eq!(a[0], b[0]);
    assert_ne!(a[1], b[1]);
    let log = checked(&ua);
    let space = Speaker::public(&key(5));
    let teams = |r: Record| match r {
        Record::Checked { access, taken, .. } => (access.teams.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), taken.len()),
        other => panic!("{other:?}"),
    };
    // the Worker signed both: it made two histories itself, and the box
    // serves neither, kept or brought
    assert!(matches!(extend_record(&log, &a, &b[1..], &space, now()), Record::Fork(1)));
    assert!(matches!(extend_record(&log, &a[..1], &[a[1].clone(), b[1].clone()], &space, now()), Record::Fork(1)));
    // a history the Worker did not sign is nothing, however long
    ub.access_change(&rec, 2, &d, &key(2), &json!({"do": "addTeam", "name": "three"})).unwrap();
    let mut unsigned = ub.access_read(&rec, &d, &key(2)).unwrap().changes;
    for s in unsigned.iter_mut() {
        s.attest.clear();
    }
    assert_eq!(teams(extend_record(&log, &a, &unsigned[1..], &space, now())), (vec![b"one".to_vec()], 0));
    // and what it signed past what is kept is taken
    ua.access_change(&rec, 2, &d, &key(2), &json!({"do": "addTeam", "name": "four"})).unwrap();
    let a2 = ua.access_read(&rec, &d, &key(2)).unwrap().changes;
    let log = checked(&ua);
    assert_eq!(teams(extend_record(&log, &a, &a2[2..], &space, now())), (vec![b"one".to_vec(), b"four".to_vec()], 1));
}

#[test]
fn a_record_is_only_its_owners_spaces() {
    let (u, changes, _, _) = world();
    let log = checked(&u);
    // carol's root is not the founder's: her space takes none of acme's
    assert!(matches!(extend_record(&log, &[], &changes, &Speaker::public(&key(11)), now()), Record::None));
}

// Names are shown as typed and found in any case, so every spelling of one
// is one repository with one set of grants: a grant made naming "SITE" is a
// grant on "site", and is read the same through any spelling
#[test]
fn every_spelling_of_a_name_is_one_repository_for_access() {
    for s in ["Site", "SITE", "sItE"] {
        assert_eq!(repo_thing(&[5; 32], s), repo_thing(&[5; 32], "site"), "{s}");
    }
    assert_ne!(repo_thing(&[5; 32], "site"), repo_thing(&[5; 32], "site2"));
    let (u, changes, space, carol) = world_with(true);
    let (a, _, _) = checked_ok(extend_record(&checked(&u), &[], &changes, &space, now()));
    for spelling in ["site", "Site", "SITE"] {
        let at = Where::Thing(Service::Git, repo_thing(&space, spelling));
        // Write from the grant on "site" and Manage from the one on "SITE",
        // both on the one repository whichever spelling is asked
        assert!(allows(&a, &carol, &at, Rung::Write), "{spelling}");
        assert!(allows(&a, &carol, &at, Rung::Manage), "{spelling}");
        assert!(may_push(&a, &space, spelling, &carol, "refs/heads/main", &Default::default(), &[]), "{spelling}");
    }
}
