// Organisations end to end through the client and the users Worker's logic:
// founding a name, the access record made and changed by devices, read back
// and checked whole, a grant that reaches one service only, and a record the
// Worker shortens refused.
use commonty_accounts::transport::Local;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::access::{allows, keys_for, sections, Kind, Rung, Service, Where};
use commonty_accounts_core::log::{Action, Entry};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use ed25519_dalek::SigningKey;
use serde_json::json;

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

#[test]
fn an_organisation_from_founding_to_a_contractor() {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    // the Worker's clock is this machine's: changes carry the device's time
    // forty days back: the service's clock goes on below, and is never ahead of the app's
    *local.now.lock().unwrap() = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - 40 * 86400;
    local.service.lock().unwrap().set_names_key(key(77));
    let u = Users::new(Box::new(local.clone()), fleet, admins);
    u.set_names_key(Some(Speaker::public(&key(77))));
    // the first account, by the admin key's first invite
    let (david, david_dev, ravi, ravi_dev) = (key(1), key(2), key(3), key(4));
    let st = u.state().unwrap();
    let act = Act::Names(Entry {
        signer: fleet,
        seq: Users::next_names_seq(&st, &fleet),
        action: Action::Invite(Speaker::public(&david)),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let d = u.sign_up(&david, "david", &key(5), &david_dev, None).unwrap();
    u.invite(&d, &david_dev, &Speaker::public(&ravi), None, None).unwrap();
    let r = u.sign_up(&ravi, "ravi", &key(6), &ravi_dev, None).unwrap();

    let acme = u.found(&d, &david_dev, "acme").unwrap();
    // ravi can not start acme's record; david can
    assert!(u.access_create(&r, &ravi_dev, &acme, Kind::Work).is_err());
    let rec = u.access_create(&d, &david_dev, &acme, Kind::Work).unwrap();
    let (_, next) = u.access_state(&rec, &d, &david_dev).unwrap();
    u.access_change(&rec, next, &d, &david_dev, &json!({"do": "grant", "who": {"person": hex::encode(r)}, "rung": "write", "at": {"service": "git"}})).unwrap();

    let (a, _) = u.access_state(&rec, &d, &david_dev).unwrap();
    assert_eq!(sections(&a, &r), vec![Service::Git]);
    assert!(allows(&a, &r, &Where::Thing(Service::Git, [5; 32]), Rung::Write));
    assert_eq!(keys_for(&a, &r).len(), 1);
    let t = *local.now.lock().unwrap();
    let mine = u.access_mine(&r, &ravi_dev, t).unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].whose, acme);

    // a kind this version has no name for: only once everybody's app says it
    // takes it, ravi's too, and not while an app of theirs from before reads
    let later = Service::Later(4);
    assert!(u.everybody_knows(&rec, Service::Movies) && !u.everybody_knows(&rec, later), "ravi has not read yet");
    let older = Users::new(Box::new(Older(local.clone())), fleet, vec![admin().public_key().to_openssh().unwrap()]);
    older.set_names_key(Some(Speaker::public(&key(77))));
    older.access_read(&rec, &r, &ravi_dev).unwrap();
    u.access_read(&rec, &d, &david_dev).unwrap();
    assert!(!u.everybody_knows(&rec, later), "ravi's app is from before");
    u.access_read(&rec, &r, &ravi_dev).unwrap();
    u.access_read(&rec, &d, &david_dev).unwrap();
    assert!(u.everybody_knows(&rec, later), "ravi's app is new");

    // another device of ravi's, off since before the service asked: it may have an old
    // app, until it reads itself or 37 days of asking are over
    let tablet = key(44);
    u.add_way(&r, &ravi_dev, &tablet, commonty_accounts_core::signin::DEVICE, None).unwrap();
    u.access_read(&rec, &d, &david_dev).unwrap();
    assert!(!u.everybody_knows(&rec, later), "ravi's other device was never heard of");
    let day = 86400;
    *local.now.lock().unwrap() += 36 * day;
    u.access_read(&rec, &r, &ravi_dev).unwrap();
    u.access_read(&rec, &d, &david_dev).unwrap();
    assert!(!u.everybody_knows(&rec, later), "still within the 37 days");
    *local.now.lock().unwrap() += 2 * day;
    u.access_read(&rec, &d, &david_dev).unwrap();
    assert!(u.everybody_knows(&rec, later), "not heard of for 37 days");

    // taking it back moves Git's keys on
    let (_, next) = u.access_state(&rec, &d, &david_dev).unwrap();
    u.access_change(&rec, next, &d, &david_dev, &json!({"do": "ungrant", "who": {"person": hex::encode(r)}, "at": {"service": "git"}})).unwrap();
    let (a, _) = u.access_state(&rec, &d, &david_dev).unwrap();
    assert!(keys_for(&a, &r).is_empty());
    assert!(a.keys.iter().find(|k| k.at == Where::Service(Service::Git)).unwrap().epoch > 2);
}

// The service holds the invitations; a device takes nobody in on its word:
// not without the person's yes, not by one nobody signed, and not by one from
// before the person was taken out
#[test]
fn a_device_takes_nobody_in_on_the_services_word() {
    use commonty_accounts_worker::invited::{mark_key, stored_key, Invitation};
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - commonty_accounts_core::signin::DAY;
    local.service.lock().unwrap().set_names_key(key(77));
    let u = Users::new(Box::new(local.clone()), fleet, admins);
    u.set_names_key(Some(Speaker::public(&key(77))));
    let st = u.state().unwrap();
    let act = Act::Names(Entry { signer: fleet, seq: Users::next_names_seq(&st, &fleet), action: Action::Invite(Speaker::public(&key(1))), at: 0 });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let (boss, way) = (u.sign_up(&key(1), "david", &key(5), &key(2), None).unwrap(), key(2));
    u.invite(&boss, &way, &Speaker::public(&key(3)), None, None).unwrap();
    let (ravi, his) = (u.sign_up(&key(3), "ravi", &key(6), &key(4), None).unwrap(), key(4));
    let acme = u.found(&boss, &way, "acme").unwrap();
    let rec = u.access_create(&boss, &way, &acme, Kind::Work).unwrap();
    let member = json!({"do": "add", "key": hex::encode(ravi), "role": "member"});
    let slot = stored_key(&ravi, &rec);
    let held = || serde_json::from_str::<Invitation>(&local.service.lock().unwrap().access.cold[&slot]).unwrap();
    let put = |i: &Invitation| {
        let cold = &mut local.service.lock().unwrap().access.cold;
        cold.insert(slot.clone(), serde_json::to_string(i).unwrap());
        cold.insert(mark_key(&rec, &ravi), "1".into());
    };
    let comes = || u.access_take_in(&rec, &boss, &way).unwrap();

    u.access_invite(&rec, 1, &ravi, &member, &boss, &way).unwrap();
    assert_eq!(comes(), 0);
    // a yes the service made up, a role it raised, an inviter it named
    let real = held();
    let mut lie = real.clone();
    lie.yes = Some(real.said.clone());
    put(&lie);
    assert_eq!(comes(), 0);
    put(&real);
    u.access_answer(&u.access_invited(None, &ravi, &his).unwrap()[0], commonty_accounts_worker::invited::Say::Accept, &ravi, &his).unwrap();
    let real = held();
    lie = real.clone();
    lie.op = real.op.replace("member", "owner");
    put(&lie);
    assert_eq!(comes(), 0);
    lie = real.clone();
    lie.account = hex::encode(ravi);
    put(&lie);
    assert_eq!(comes(), 0);
    // as they said it, he comes in
    put(&real);
    assert_eq!(comes(), 1);
    // taken out, the same invitation and yes shown again bring nobody back
    let (_, next) = u.access_state(&rec, &boss, &way).unwrap();
    u.access_change(&rec, next, &boss, &way, &json!({"do": "remove", "key": hex::encode(ravi)})).unwrap();
    put(&real);
    assert_eq!(comes(), 0);
    local.service.lock().unwrap().access.cold.remove(&slot);
    // invited again, his yes to the first one is not to this one, whenever the
    // service says this one was made
    u.access_invite(&rec, next + 1, &ravi, &member, &boss, &way).unwrap();
    lie = Invitation { yes: real.yes.clone(), at: real.at, ..held() };
    put(&lie);
    assert_eq!(comes(), 0);
    local.service.lock().unwrap().access.cold.remove(&slot);
    // nor any other way of taking what they had, in a team or by themselves
    let boss_does = |op: serde_json::Value| {
        let (_, next) = u.access_state(&rec, &boss, &way).unwrap();
        u.access_change(&rec, next, &boss, &way, &op).unwrap();
    };
    let (git, ravi_hex) = (json!({"service": "git"}), hex::encode(ravi));
    let team = u.access_state(&rec, &boss, &way).unwrap().0.next_team;
    boss_does(json!({"do": "addTeam", "name": "Ops"}));
    let given = |who: &serde_json::Value, rung: &str| json!({"do": "grant", "who": who, "rung": rung, "at": git});
    let (his_own, ops) = (json!({"person": ravi_hex}), json!({"team": team}));
    boss_does(given(&ops, "write"));
    let join = json!({"do": "join", "team": team, "key": ravi_hex});
    for (give, take) in [
        (given(&his_own, "write"), json!({"do": "ungrant", "who": his_own, "at": git})),
        (given(&his_own, "manage"), given(&his_own, "read")),
        (join.clone(), json!({"do": "part", "team": team, "key": ravi_hex})),
        (join.clone(), json!({"do": "ungrant", "who": ops, "at": git})),
        (json!({"do": "grant", "who": his_own, "rung": "write", "at": {"service": "files"}}), json!({"do": "dropTeam", "team": team})),
    ] {
        boss_does(give.clone());
        let (_, next) = u.access_state(&rec, &boss, &way).unwrap();
        u.access_invite(&rec, next, &ravi, &member, &boss, &way).unwrap();
        u.access_answer(&u.access_invited(None, &ravi, &his).unwrap()[0], commonty_accounts_worker::invited::Say::Accept, &ravi, &his).unwrap();
        let real = held();
        boss_does(take.clone());
        put(&real);
        assert_eq!(comes(), 0, "{take}");
        local.service.lock().unwrap().access.cold.remove(&slot);
    }
    // what somebody else lost since is nothing to his
    let (_, next) = u.access_state(&rec, &boss, &way).unwrap();
    u.access_invite(&rec, next, &ravi, &member, &boss, &way).unwrap();
    u.access_answer(&u.access_invited(None, &ravi, &his).unwrap()[0], commonty_accounts_worker::invited::Say::Accept, &ravi, &his).unwrap();
    boss_does(json!({"do": "addTeam", "name": "Others"}));
    boss_does(json!({"do": "dropTeam", "team": team + 1}));
    // his device goes, and his yes with it, also if the service shows it on
    let tablet = key(40);
    u.add_way(&ravi, &his, &tablet, commonty_accounts_core::signin::DEVICE, None).unwrap();
    let real = held();
    u.remove_way(&ravi, &tablet, &Speaker::public(&his)).unwrap();
    *local.now.lock().unwrap() += commonty_accounts_core::signin::DAY;
    u.remove_way(&ravi, &tablet, &Speaker::public(&his)).unwrap();
    put(&real);
    assert_eq!(comes(), 0);
    let asked = &u.access_invited(None, &ravi, &tablet).unwrap()[0];
    assert!(asked.what.yes.is_none(), "he is not asked again");
    u.access_answer(asked, commonty_accounts_worker::invited::Say::Accept, &ravi, &tablet).unwrap();
    assert_eq!(comes(), 1);
}

// An app from before it said how many kinds it knows.
struct Older(Local);
impl commonty_accounts::transport::Transport for Older {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<commonty_accounts::transport::Answer, String> {
        let old = serde_json::from_slice::<serde_json::Value>(body).ok().map(|mut v| {
            v.as_object_mut().map(|o| o.remove("knows"));
            v.to_string().into_bytes()
        });
        self.0.call(method, path, old.as_deref().unwrap_or(body))
    }
}

// Answers from Worker `a`, but the access records from `b` once `lie` is set:
// a Worker showing one device another history of the same length.
struct Fork {
    a: Local,
    b: Local,
    lie: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl commonty_accounts::transport::Transport for Fork {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<commonty_accounts::transport::Answer, String> {
        use std::sync::atomic::Ordering;
        if path == "/v1/access/read" && self.lie.load(Ordering::SeqCst) {
            return self.b.call(method, path, body);
        }
        self.a.call(method, path, body)
    }
}

fn fleet_with(u: &Users, admins_key: &ssh_key::PrivateKey) -> (commonty_accounts_core::log::Key, SigningKey) {
    let fleet = u.owner();
    let (david, david_dev) = (key(1), key(2));
    let st = u.state().unwrap();
    let act = Act::Names(Entry {
        signer: fleet,
        seq: Users::next_names_seq(&st, &fleet),
        action: Action::Invite(Speaker::public(&david)),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(admins_key, SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let d = u.sign_up(&david, "david", &key(5), &david_dev, None).unwrap();
    (d, david_dev)
}

#[test]
fn another_history_of_the_same_length_is_refused_even_after_a_restart() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let a = Local::new(Worker::new(fleet, admins.clone()));
    let b = Local::new(Worker::new(fleet, admins.clone()));
    *a.now.lock().unwrap() = real;
    *b.now.lock().unwrap() = real;
    a.service.lock().unwrap().set_names_key(key(77));
    b.service.lock().unwrap().set_names_key(key(77));
    let lie = Arc::new(AtomicBool::new(false));
    let ua = Users::new(Box::new(Fork { a: a.clone(), b: b.clone(), lie: lie.clone() }), fleet, admins.clone());
    let ub = Users::new(Box::new(b.clone()), fleet, admins.clone());
    ua.set_names_key(Some(Speaker::public(&key(77))));
    ub.set_names_key(Some(Speaker::public(&key(77))));
    // the same names log at both
    let (d, dev) = fleet_with(&ua, &admin());
    assert_eq!(fleet_with(&ub, &admin()).0, d);
    assert_eq!(ua.records().last().unwrap().hash, ub.records().last().unwrap().hash);
    let rec = ua.access_create(&d, &dev, &d, Kind::Personal).unwrap();
    ub.access_change(&rec, 0, &d, &dev, &json!({"do": "create", "kind": "personal", "whose": hex::encode(d)})).unwrap();
    // then two histories: a grant at one, another at the other
    ua.access_change(&rec, 1, &d, &dev, &json!({"do": "addTeam", "name": "one"})).unwrap();
    ub.access_change(&rec, 1, &d, &dev, &json!({"do": "addTeam", "name": "two"})).unwrap();
    assert_eq!(ua.access_read(&rec, &d, &dev).unwrap().changes.len(), 2);
    lie.store(true, Ordering::SeqCst);
    assert!(ua.access_read(&rec, &d, &dev).unwrap_err().contains("not the one seen before"));
    // a restarted device remembers what it saw
    let kept = ua.access_seen();
    let again = Users::new(Box::new(Fork { a: a.clone(), b: b.clone(), lie: lie.clone() }), fleet, admins);
    again.set_names_key(Some(Speaker::public(&key(77))));
    again.remember_access(&kept);
    assert!(again.access_read(&rec, &d, &dev).unwrap_err().contains("not the one seen before"));
    lie.store(false, Ordering::SeqCst);
    assert_eq!(again.access_read(&rec, &d, &dev).unwrap().changes.len(), 2);
}

#[test]
fn a_device_takes_access_changes_only_with_the_workers_word_on_their_place() {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    for signs in [false, true] {
        let local = Local::new(Worker::new(fleet, admins.clone()));
        *local.now.lock().unwrap() = real;
        if signs {
            local.service.lock().unwrap().set_names_key(key(77));
        }
        let u = Users::new(Box::new(local), fleet, admins.clone());
        u.set_names_key(Some(Speaker::public(&key(77))));
        let (d, dev) = fleet_with(&u, &admin());
        let rec = u.access_create(&d, &dev, &d, Kind::Personal);
        // the create itself reads the record back for its time: refused
        // there already when the Worker does not sign
        match (signs, rec) {
            (true, Ok(rec)) => assert_eq!(u.access_read(&rec, &d, &dev).unwrap().changes.len(), 1),
            (false, Ok(rec)) => assert!(u.access_read(&rec, &d, &dev).is_err()),
            (true, Err(e)) => panic!("{e}"),
            (false, Err(_)) => {}
        }
    }
}

#[test]
fn missing_or_changed_names_anchor_never_reuses_an_unattested_prefix() {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    local.service.lock().unwrap().set_names_key(key(77));
    let u = Users::new(Box::new(local), fleet, admins);
    let (d, dev) = fleet_with(&u, &admin());
    let rec = commonty_accounts_worker::orgs::record_id(&fleet, &d);
    u.access_change(&rec, 0, &d, &dev, &json!({"do": "create", "kind": "personal", "whose": hex::encode(d)})).unwrap();
    assert!(u.access_read(&rec, &d, &dev).unwrap_err().contains("no pinned users names key"));
    u.set_names_key(Some(Speaker::public(&key(78))));
    assert!(u.access_read(&rec, &d, &dev).is_err());
    u.set_names_key(Some(Speaker::public(&key(77))));
    assert_eq!(u.access_read(&rec, &d, &dev).unwrap().changes.len(), 1);
    // The already cached prefix must not make another key appear valid.
    u.set_names_key(Some(Speaker::public(&key(78))));
    assert!(u.access_read(&rec, &d, &dev).is_err());
    u.set_names_key(None);
    assert!(u.access_read(&rec, &d, &dev).unwrap_err().contains("no pinned users names key"));
    u.set_names_key(Some(Speaker::public(&key(77))));
    assert_eq!(u.access_read(&rec, &d, &dev).unwrap().changes.len(), 1);
}

// Answers from a Worker, with its pages of an access record changed by `edit`
// (given the request's `from`).
type Edit = Box<dyn Fn(u64, &mut serde_json::Value) + Send>;

struct Pages {
    to: Local,
    edit: std::sync::Arc<std::sync::Mutex<Option<Edit>>>,
}

impl commonty_accounts::transport::Transport for Pages {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<commonty_accounts::transport::Answer, String> {
        let mut a = self.to.call(method, path, body)?;
        if path == "/v1/access/read" {
            if let Some(edit) = self.edit.lock().unwrap().as_ref() {
                let from = serde_json::from_slice::<serde_json::Value>(body).unwrap()["from"].as_u64().unwrap();
                let mut v: serde_json::Value = serde_json::from_slice(&a.body).unwrap();
                edit(from, &mut v);
                a.body = v.to_string().into_bytes();
            }
        }
        Ok(a)
    }
}

#[test]
fn a_record_is_read_page_by_page_and_a_page_that_cannot_be_is_refused() {
    use commonty_accounts_worker::orgs::{PAGE, RECORD_CHANGES};
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let local = Local::new(Worker::new(fleet, admins.clone()));
    *local.now.lock().unwrap() = real;
    local.service.lock().unwrap().set_names_key(key(77));
    let edit = std::sync::Arc::new(std::sync::Mutex::new(None::<Edit>));
    let through = || {
        let u = Users::new(Box::new(Pages { to: local.clone(), edit: edit.clone() }), fleet, admins.clone());
        u.set_names_key(Some(Speaker::public(&key(77))));
        u
    };
    let u = through();
    let (d, dev) = fleet_with(&u, &admin());
    let rec = u.access_create(&d, &dev, &d, Kind::Personal).unwrap();
    for (i, name) in ["one", "two", "three", "four"].into_iter().enumerate() {
        u.access_change(&rec, i as u64 + 1, &d, &dev, &json!({"do": "addTeam", "name": name})).unwrap();
    }
    // a new device each time: nothing of the record kept
    let read = |e: Edit| {
        *edit.lock().unwrap() = Some(e);
        let got = through().access_read(&rec, &d, &dev).map(|c| c.changes.len());
        *edit.lock().unwrap() = None;
        got
    };

    // what a device offers its box: each record it has checked, whole
    let reader = through();
    assert!(reader.access_held().is_empty());
    reader.access_read(&rec, &d, &dev).unwrap();
    let held = reader.access_held();
    assert_eq!(held.iter().map(|(k, c)| (*k, c.len())).collect::<Vec<_>>(), vec![(rec, 5)]);

    // two changes a page: each page is asked for where the last one ended
    let two = |_: u64, v: &mut serde_json::Value| v["changes"].as_array_mut().unwrap().truncate(2);
    assert_eq!(read(Box::new(two)).unwrap(), 5);

    // as many changes as a page may hold are read and checked (and these do
    // not check out); one more is not a page
    let copies = |n: u64| -> Edit {
        Box::new(move |_, v| {
            let one = v["changes"][0].clone();
            v["changes"] = serde_json::Value::Array(vec![one; n as usize]);
        })
    };
    let err = read(copies(PAGE)).unwrap_err();
    assert!(err.contains("does not check out"), "{err}");
    let err = read(copies(PAGE + 1)).unwrap_err();
    assert!(err.contains("is not a record"), "{err}");

    // the longest record a Worker may tell of, and one change longer
    let tells = |n: u64| -> Edit { Box::new(move |_, v| v["count"] = n.into()) };
    assert_eq!(read(tells(RECORD_CHANGES * 2)).unwrap(), 5);
    let err = read(tells(RECORD_CHANGES * 2 + 1)).unwrap_err();
    assert!(err.contains("is not a record"), "{err}");

    // a count that changes between two pages
    let err = read(Box::new(|from, v| {
        v["changes"].as_array_mut().unwrap().truncate(2);
        v["count"] = (5 + from).into();
    }))
    .unwrap_err();
    assert!(err.contains("is not a record"), "{err}");

    // changes made since a device read: all of them are read, three a page
    let behind = through();
    assert_eq!(behind.access_read(&rec, &d, &dev).unwrap().changes.len(), 5);
    for (i, name) in ["five", "six", "seven"].into_iter().enumerate() {
        u.access_change(&rec, i as u64 + 5, &d, &dev, &json!({"do": "addTeam", "name": name})).unwrap();
    }
    *edit.lock().unwrap() = Some(Box::new(|_, v| v["changes"].as_array_mut().unwrap().truncate(3)));
    assert_eq!(behind.access_read(&rec, &d, &dev).unwrap().changes.len(), 8);
    *edit.lock().unwrap() = None;

    // and one shorter than what this device has already checked
    let kept = through();
    assert_eq!(kept.access_read(&rec, &d, &dev).unwrap().changes.len(), 8);
    *edit.lock().unwrap() = Some(Box::new(|_, v| v["count"] = 7.into()));
    let err = kept.access_read(&rec, &d, &dev).unwrap_err();
    assert!(err.contains("is not a record"), "{err}");
}
