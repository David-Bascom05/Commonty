// What a device takes from the users Worker about a Git repository's record
// (docs/design/git.md, Public and private): only a place the names key signed,
// for the record asked about, in an answer to the question just asked.
use commonty_accounts::transport::{Answer, Local, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::log::{Action, Entry, Key};
use commonty_accounts_worker::service::Service as Worker;
use commonty_accounts_worker::visibility::{rule, HeadJson};
use commonty_accounts_worker::wire::{Act, SSH_NAMESPACE};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn admin() -> ssh_key::PrivateKey {
    ssh_key::PrivateKey::from(ssh_key::private::Ed25519Keypair::from_seed(&[42; 32]))
}

fn key(i: u8) -> SigningKey {
    SigningKey::from_bytes(&[i; 32])
}

type Edit = Box<dyn Fn(&mut Value) + Send>;

// answers from a Worker, those about repositories changed by `edit`
#[derive(Clone)]
struct Says {
    to: Local,
    edit: Arc<Mutex<Option<Edit>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Transport for Says {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        self.asked.lock().unwrap().push(path.to_string());
        let mut a = self.to.call(method, path, body)?;
        if path.starts_with("/v1/git/visibility") && a.status == 200 {
            if let Some(edit) = self.edit.lock().unwrap().as_ref() {
                let mut v: Value = serde_json::from_slice(&a.body).unwrap();
                edit(&mut v);
                a.body = v.to_string().into_bytes();
            }
        }
        Ok(a)
    }
}

// the first account, its device, and a Worker whose clock is `ahead` of ours
fn world(ahead: u64) -> (Says, Users, Key, SigningKey) {
    let fleet = Speaker::public(&key(200));
    let admins = vec![admin().public_key().to_openssh().unwrap()];
    let to = Local::new(Worker::new(fleet, admins.clone()));
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    *to.now.lock().unwrap() = real + ahead;
    to.service.lock().unwrap().set_names_key(key(77));
    let t = Says { to, edit: Default::default(), asked: Default::default() };
    let u = Users::new(Box::new(t.clone()), fleet, admins);
    u.set_names_key(Some(Speaker::public(&key(77))));
    let (david, dev) = (key(1), key(2));
    let st = u.state().unwrap();
    let act = Act::Names(Entry {
        signer: fleet,
        seq: Users::next_names_seq(&st, &fleet),
        action: Action::Invite(Speaker::public(&david)),
        at: 0,
    });
    let sig = ssh_key::SshSig::sign(&admin(), SSH_NAMESPACE, ssh_key::HashAlg::Sha512, &u.admin_bytes(&act)).unwrap();
    u.submit(vec![u.admin_signed(&act, sig.to_pem(ssh_key::LineEnding::LF).unwrap())], json!({})).unwrap();
    let d = u.sign_up(&david, "david", &key(5), &dev, None).unwrap();
    (t, u, d, dev)
}

#[test]
fn a_repositorys_record_is_ordered_read_and_every_answer_checked() {
    let (t, u, d, dev) = world(0);
    let (repo, meta) = ([7; 32], [8; 32]);
    assert_eq!(u.git_current(&d, &dev, &repo).unwrap(), (None, false));
    let h = u.git_order(&d, &dev, &repo, 1, &meta, false).unwrap();
    assert_eq!((h.seq, h.meta, h.public), (1, meta, false));
    assert_eq!(u.git_current(&d, &dev, &repo).unwrap(), (Some(h), false));
    u.git_migrated(&d, &dev).unwrap();
    assert_eq!(u.git_current(&d, &dev, &repo).unwrap(), (Some(h), true));

    let order = |e: Edit| {
        *t.edit.lock().unwrap() = Some(e);
        let got = u.git_order(&d, &dev, &repo, 1, &meta, false);
        *t.edit.lock().unwrap() = None;
        got.unwrap_err()
    };
    // a place the names key really signed, for a record that was not sent
    let resigned = |change: fn(&mut HeadJson)| -> Edit {
        let fleet = Speaker::public(&key(200));
        Box::new(move |v| {
            let mut j: HeadJson = serde_json::from_value(v["head"].clone()).unwrap();
            change(&mut j);
            let bytes = rule::place_bytes(&fleet, &d, &repo, &j.head().unwrap());
            j.attest = hex::encode(Signer::sign(&key(77), &bytes).to_bytes());
            v["head"] = serde_json::to_value(j).unwrap();
        })
    };
    for change in [(|j| j.seq = 2) as fn(&mut HeadJson), |j| j.meta = hex::encode([9; 32]), |j| j.public = true] {
        assert_eq!(order(resigned(change)), "the users service ordered another record");
    }
    assert_eq!(order(Box::new(|v| v["head"] = Value::Null)), "the users service ordered nothing");
    // and one it did not sign
    let err = order(Box::new(|v| v["head"]["public"] = json!(true)));
    assert!(err.contains("sign"), "{err}");

    let read = |e: Edit| {
        *t.edit.lock().unwrap() = Some(e);
        let got = u.git_current(&d, &dev, &repo);
        *t.edit.lock().unwrap() = None;
        got.unwrap_err()
    };
    let err = read(Box::new(|v| v["nonce"] = json!(hex::encode([0; 32]))));
    assert!(err.contains("another question"), "{err}");
    let err = read(Box::new(|v| v["migrated"] = json!(false)));
    assert!(err.contains("not signed"), "{err}");

    // a refusal is not asked again: only one about the clock is
    let sent = || t.asked.lock().unwrap().iter().filter(|p| *p == "/v1/git/visibility").count();
    let before = sent();
    assert!(u.git_order(&d, &dev, &repo, 0, &meta, false).is_err());
    assert_eq!(sent(), before + 1);
}

#[test]
fn a_device_whose_clock_is_behind_asks_again_at_the_workers_time() {
    let (_, u, d, dev) = world(100_000);
    let h = u.git_order(&d, &dev, &[7; 32], 1, &[8; 32], true).unwrap();
    assert_eq!(u.git_current(&d, &dev, &[7; 32]).unwrap().0, Some(h));
}

#[test]
fn numbers_come_one_after_another_and_the_guests_ledger_comes_signed() {
    let (_, u, d, dev) = world(0);
    let (first, ticket) = u.git_number(&d, &dev, &[3; 16], &[4; 32]).unwrap();
    let (second, other) = u.git_number(&d, &dev, &[3; 16], &[5; 32]).unwrap();
    assert_eq!(second, first + 1);
    assert_ne!(ticket, other);
    let ledger = u.guests_ledger(&d, &dev).unwrap();
    let ledger = &ledger["records"][0];
    assert!(ledger["body"].is_string() && ledger["sig"].is_string(), "{ledger}");
}
