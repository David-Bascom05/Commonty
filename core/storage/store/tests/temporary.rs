// Temporary devices in the account chain (docs/design/device-backups.md,
// Signing in on a blank machine): the Commonty USB joins for a day, reads the
// owner's files, grants nothing, takes itself out when done, and a lasting
// device takes it out at its sync once its day is over.
use commonty_storage::account::{Account, TEMPORARY_LIFE};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{finish_join, request_join, Client};
use commonty_storage::keys::Keys;
use std::sync::Arc;
use tempfile::TempDir;

const T0: u64 = 1_000_000;

fn boxes(n: usize) -> Vec<Arc<MemStore>> {
    (0..n).map(|_| Arc::new(MemStore::new(1 << 40))).collect()
}

fn rec(i: usize) -> BoxRec {
    BoxRec {
        place: i as u64 + 1,
        path: format!("mem:{}", i + 1),
        region: format!("r{i}"),
        home: format!("h{i}"),
        name: format!("b{i}"),
    }
}

fn attach(c: &mut Client, bs: &[Arc<MemStore>]) {
    for (i, b) in bs.iter().enumerate() {
        let r = rec(i);
        c.attach(r.place, &r.region, &r.home, &r.name, b.clone());
    }
}

fn laptop(dir: &TempDir, bs: &[Arc<MemStore>]) -> Client {
    laptop_and_root(dir, bs).0
}

fn laptop_and_root(dir: &TempDir, bs: &[Arc<MemStore>]) -> (Client, Keys) {
    let (mut c, rk) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    c.clock = Some(T0);
    attach(&mut c, bs);
    c.put("doc", b"the owner's file").unwrap();
    c.sync().unwrap();
    (c, Keys::from_recovery(&rk).unwrap())
}

// a device joined through `by`, as a temporary one or not
fn join(dir: &TempDir, bs: &[Arc<MemStore>], by: &mut Client, name: &str, temporary: bool) -> Client {
    let d = dir.path().join(name);
    let code = request_join(&d, name, bs[0].clone(), &rec(0)).unwrap();
    if temporary {
        by.approve_temporary(&code, None).unwrap();
    } else {
        by.approve(&code).unwrap();
    }
    let (mut c, _) = finish_join(&d, bs[0].clone()).unwrap();
    c.clock = Some(T0 + 60);
    attach(&mut c, bs);
    c.sync().unwrap();
    c
}

fn listed(a: &Account, c: &Client) -> bool {
    a.member(&c.device_key().public()).is_some()
}

#[test]
fn a_temporary_device_reads_for_a_day_and_grants_nothing() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    let mut usb = join(&dir, &bs, &mut a, "usb", true);
    assert_eq!(usb.get("doc").unwrap(), b"the owner's file");
    let acc = a.account().clone();
    assert!(acc.valid());
    let me = usb.device_key().public();
    assert_eq!(acc.temporary().len(), 1);
    assert_eq!(acc.temporary()[0].sign, me);
    assert_eq!(acc.temporary()[0].until, T0 + TEMPORARY_LIFE);
    assert!(acc.signers_at(T0 + TEMPORARY_LIFE - 1).accepts(&me));
    assert!(!acc.signers_at(T0 + TEMPORARY_LIFE).accepts(&me));
    assert!(acc.signers_at(T0 + TEMPORARY_LIFE).accepts(&a.device_key().public()));
    // the chain round-trips with it, and a link after keeps what it says
    assert_eq!(Account::decode(&acc.encode()).unwrap(), acc);
    // it approves no device of its own
    let d = dir.path().join("other");
    let code = request_join(&d, "other", bs[0].clone(), &rec(0)).unwrap();
    assert!(usb.approve(&code).is_err());
    assert!(usb.revoke("laptop").is_err());
    // a lasting device's next change carries it as it was
    let mut phone = join(&dir, &bs, &mut a, "phone", false);
    phone.sync().unwrap();
    let acc = a.account().clone();
    assert!(acc.valid());
    assert_eq!(acc.temporary().len(), 1);
    assert_eq!(acc.temporary()[0].until, T0 + TEMPORARY_LIFE);
}

#[test]
fn usb_takes_itself_out() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    let mut usb = join(&dir, &bs, &mut a, "usb", true);
    let gen = usb.account().gen();
    let r = usb.leave().unwrap();
    assert_eq!(r.gen, gen + 1, "the generation moves past what it held");
    a.sync().unwrap();
    assert!(!listed(a.account(), &usb));
    assert!(a.account().temporary().is_empty());
    assert!(a.account().valid());
    assert_eq!(a.get("doc").unwrap(), b"the owner's file");
    // a lasting device never takes itself out this way
    assert!(a.leave().is_err());
}

#[test]
fn a_lasting_device_takes_an_expired_one_out_at_its_sync() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    let usb = join(&dir, &bs, &mut a, "usb", true);
    a.clock = Some(T0 + TEMPORARY_LIFE - 1);
    a.sync().unwrap();
    assert!(listed(a.account(), &usb), "still its day");
    a.clock = Some(T0 + TEMPORARY_LIFE);
    a.sync().unwrap();
    assert!(!listed(a.account(), &usb));
    assert!(a.account().valid());
    assert!(a.account().temporary().is_empty());
}

#[test]
fn a_chain_cannot_make_a_temporary_device_last() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(1);
    let (mut a, root) = laptop_and_root(&dir, &bs);
    let _usb = join(&dir, &bs, &mut a, "usb", true);
    let acc = a.account().clone();
    let n = acc.links.len();
    // a link after, signed by the root itself: keeping what the one before
    // said of the device is a chain; dropping it, or a longer day, is not
    let again = |change: &dyn Fn(&mut commonty_storage::account::Link)| {
        let mut c = acc.clone();
        let mut l = c.links[n - 1].clone();
        change(&mut l);
        c.links.push(l);
        c.resigned_from(n, root.signer())
    };
    assert!(again(&|_| {}).valid());
    assert!(!again(&|l| l.temporary.clear()).valid());
    assert!(!again(&|l| l.temporary[0].until += 1).valid());
    // a box takes a day at most from its own clock
    assert!(acc.temporary_fresh(0, T0));
    assert!(!acc.temporary_fresh(0, T0 - TEMPORARY_LIFE));
}
