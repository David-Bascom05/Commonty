//! A NAS let in, called, read and taken away, over a network in memory; and
//! what each threat in docs/design/nas.md gets
#![cfg(unix)]
use commonty_nas::client::{self, addr, Me};
use commonty_nas::folders::Folders;
use commonty_nas::join::{Joining, Relays};
use commonty_nas::pass::{Pass, Ticket, Word, JOINING, LASTS};
use commonty_nas::proto::{Folder, Order};
use commonty_nas::serve::{start, Candidate, Nas, Next};
use commonty_nas::{now, Key};
use commonty_storage::account::{Account, Member};
use commonty_storage::keys::{DeviceKey, FileDeviceKey, KeySigner, Keys};
use commonty_transport::mem::Hub;
use commonty_transport::{Conn, Kind, NodeKey, Peer, Roster, Transport};
use std::path::Path;
use std::sync::Arc;

fn dev(n: u8) -> (FileDeviceKey, Member) {
    let k = FileDeviceKey::from_secret([n; 32]);
    let m = Member { id: n as u64, name: format!("d{n}"), sign: k.public(), seal: k.seal_public() };
    (k, m)
}

fn account(devices: &[u8]) -> (Keys, Account) {
    let root = Keys::generate().unwrap();
    let mut a = Account::new(root.owner());
    a.append(root.signer(), 0, root.recovery_public(), devices.iter().map(|n| dev(*n).1).collect(), &root.gen0(), None, &[]).unwrap();
    (root, a)
}

fn drop_device(root: &Keys, a: &Account, left: &[u8]) -> Account {
    let mut b = a.clone();
    let next = commonty_storage::keys::GenKeys::from_secret(*b"naming key of the test, 32 bytes", &[9; 32]);
    b.append(root.signer(), 1, root.recovery_public(), left.iter().map(|n| dev(*n).1).collect(), &next, Some(&root.gen0()), &[]).unwrap();
    b
}

struct Phone {
    key: FileDeviceKey,
    t: Arc<dyn Transport>,
    may: Arc<Roster>,
}

fn phone(hub: &Arc<Hub>, n: u8) -> Phone {
    let (key, m) = dev(n);
    let may = Roster::new();
    let t = hub.node(NodeKey(m.sign), may.clone(), vec![]);
    Phone { key, t, may }
}

impl Phone {
    fn me<'a>(&'a self, chain: &'a [u8], a: &Account) -> Me<'a> {
        Me { owner: a.owner, chain, device: &self.key }
    }

    async fn dial(&self, k: &Key, alpn: &[u8]) -> Result<Conn, String> {
        self.may.set(NodeKey(*k), Peer { kind: Kind::Device, name: String::new(), owner: String::new() });
        self.t.dial(&addr(k, &Relays::default()), alpn).await.map_err(|e| e.to_string())
    }
}

fn open(names: &[&str], number: u64) -> Order {
    Order { number, name: "Attic".into(), open: names.iter().map(|n| (n.to_string(), Folder {})).collect() }
}

fn folders(d: &Path) -> Folders {
    for f in ["films", "taxes"] {
        std::fs::create_dir_all(d.join("folders").join(f)).unwrap();
    }
    std::fs::write(d.join("folders/films/one.txt"), b"hello from the attic").unwrap();
    std::fs::write(d.join("folders/taxes/2025.txt"), b"private").unwrap();
    Folders::new(d.join("folders"))
}

fn candidate(d: &Path, text: &str) -> Box<Candidate> {
    match start(d, folders(d), Some(text)).unwrap() {
        Next::Join(c) => c,
        _ => panic!("it does not wait to be let in"),
    }
}

fn serving(d: &Path, text: Option<&str>) -> Arc<Nas> {
    match start(d, folders(d), text).unwrap() {
        Next::Serve(n) => n,
        _ => panic!("it does not serve"),
    }
}

// let in by the phone, serving on the hub; its key
async fn let_in(hub: &Arc<Hub>, d: &Path, p: &Phone, a: &Account, order: Order) -> (Arc<Nas>, Key, String) {
    let chain = a.encode();
    let me = p.me(&chain, a);
    let (j, by) = me.text(&Relays::default()).unwrap();
    let text = j.encode();
    let mut c = candidate(d, &text);
    let t = hub.node(NodeKey(by), c.owners.clone(), vec![commonty_nas::join::ALPN.to_vec()]);
    let at = d.to_path_buf();
    let waits = tokio::spawn(async move { c.serve(&*t, &Folders::new(at.join("folders")), "Attic").await });
    let conn = p.dial(&by, commonty_nas::join::ALPN).await.unwrap();
    let (h, key) = client::hello(&conn, &by).await.unwrap();
    assert_eq!((h.name.as_str(), h.folders), ("Attic", vec!["films".to_string(), "taxes".into()]));
    client::allow(&conn, me.call(&key, &Relays::default(), order)).await.unwrap();
    conn.close("done");
    waits.await.unwrap().unwrap();
    let nas = serving(d, Some(&text));
    run(hub, &nas, &key);
    (nas, key, text)
}

fn run(hub: &Arc<Hub>, nas: &Arc<Nas>, key: &Key) {
    let t = hub.node(NodeKey(*key), nas.owners.clone(), vec![commonty_nas::proto::ALPN.to_vec()]);
    let n = nas.clone();
    tokio::spawn(async move { n.serve(&*t).await });
}

const NAS: &[u8] = commonty_nas::proto::ALPN;

#[tokio::test(flavor = "multi_thread")]
async fn let_in_opened_read_and_taken_away() {
    let (d, hub, (_, a)) = (tempfile::tempdir().unwrap(), Hub::new(), account(&[1]));
    let p = phone(&hub, 1);
    let (nas, key, text) = let_in(&hub, d.path(), &p, &a, open(&["films"], 1)).await;
    let c = p.dial(&key, NAS).await.unwrap();

    let l = client::list(&c, "films", "", "").await.unwrap();
    assert_eq!(l.entries.iter().map(|e| (e.name.as_str(), e.dir, e.size)).collect::<Vec<_>>(), [("one.txt", false, 20)]);
    let mut got = vec![];
    let part = client::read(&c, "films", "one.txt", 6, 1000, &mut got).await.unwrap();
    assert_eq!((got.as_slice(), part.size), (&b"from the attic"[..], 20));

    // a folder not opened
    assert!(client::list(&c, "taxes", "", "").await.is_err());
    assert!(client::read(&c, "taxes", "2025.txt", 0, 10, &mut vec![]).await.is_err());

    // another order, and an older one after it, which changes nothing
    let chain = a.encode();
    let me = p.me(&chain, &a);
    let s = client::call(&c, me.call(&key, &Relays::default(), open(&["taxes"], 5))).await.unwrap();
    assert_eq!(s.order.number, 5);
    assert!(client::list(&c, "taxes", "", "").await.is_ok() && client::list(&c, "films", "", "").await.is_err());
    let s = client::call(&c, me.call(&key, &Relays::default(), open(&["films"], 4))).await.unwrap();
    assert_eq!(s.order, open(&["taxes"], 5));

    // only it can read what it keeps, and it is the same after a restart
    use std::os::unix::fs::PermissionsExt;
    let kept = d.path().join("nas.json");
    assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(serving(d.path(), Some(&text)).secret(), nas.secret());

    // taken away: nothing more is opened, the key is gone, the text not good again
    let secret = hex::encode(nas.secret().unwrap());
    assert!(std::fs::read_to_string(&kept).unwrap().contains(&secret));
    client::forget(&c).await.unwrap();
    assert!(client::list(&c, "taxes", "", "").await.is_err());
    assert!(nas.secret().is_none() && !std::fs::read_to_string(&kept).unwrap().contains(&secret));
    assert!(matches!(start(d.path(), folders(d.path()), Some(&text)).unwrap(), Next::Wait(_)));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_accounts_devices_are_answered_and_a_removed_one_no_more() {
    let (d, hub, (root, a)) = (tempfile::tempdir().unwrap(), Hub::new(), account(&[1, 2]));
    let (p, tablet, stranger) = (phone(&hub, 1), phone(&hub, 2), phone(&hub, 7));
    let (nas, key, _) = let_in(&hub, d.path(), &p, &a, open(&["films"], 1)).await;
    let t = tablet.dial(&key, NAS).await.unwrap();
    assert!(client::list(&t, "films", "", "").await.is_ok());
    // no other key gets a connection
    match stranger.dial(&key, NAS).await {
        Err(_) => {}
        Ok(c) => assert!(client::list(&c, "films", "", "").await.is_err()),
    }

    // the tablet is removed; the phone calls with the newer chain
    let b = drop_device(&root, &a, &[1]);
    let chain = b.encode();
    let c = p.dial(&key, NAS).await.unwrap();
    client::call(&c, p.me(&chain, &b).call(&key, &Relays::default(), open(&["films"], 1))).await.unwrap();
    assert!(client::list(&t, "films", "", "").await.is_err(), "its open connection is closed at its next ask");
    let old = a.encode();
    if let Ok(t) = tablet.dial(&key, NAS).await {
        assert!(client::call(&t, tablet.me(&old, &a).call(&key, &Relays::default(), open(&["taxes"], 9))).await.is_err());
    }
    // the older chain is not taken from a device that is still there either
    client::call(&c, p.me(&old, &a).call(&key, &Relays::default(), Order::default())).await.unwrap();
    assert!(tablet.dial(&key, NAS).await.is_err() || client::list(&t, "films", "", "").await.is_err());
    // the pass it shows is by the phone, over the newer chain
    let pass = Pass::parse(&nas.token().unwrap()).unwrap();
    assert_eq!(pass.chain, chain);
    assert_eq!(pass.word.by(), Some(p.key.public()));
}

#[tokio::test(flavor = "multi_thread")]
async fn another_account_neither_lets_it_in_nor_commands_it() {
    let (d, hub, (_, a), (_, other)) = (tempfile::tempdir().unwrap(), Hub::new(), account(&[1]), account(&[1]));
    let p = phone(&hub, 1);
    // the same device key in another account: only the account differs
    let (chain, theirs) = (a.encode(), other.encode());
    let (j, by) = p.me(&chain, &a).text(&Relays::default()).unwrap();
    let mut c = candidate(d.path(), &j.encode());
    let t = hub.node(NodeKey(by), c.owners.clone(), vec![commonty_nas::join::ALPN.to_vec()]);
    let f = folders(d.path());
    tokio::spawn(async move { c.serve(&*t, &f, "Attic").await });
    let conn = p.dial(&by, commonty_nas::join::ALPN).await.unwrap();
    let (_, key) = client::hello(&conn, &by).await.unwrap();
    assert!(client::allow(&conn, p.me(&theirs, &other).call(&key, &Relays::default(), open(&["films"], 1))).await.is_err());
    // a pass for another key does not hold
    assert!(client::allow(&conn, p.me(&chain, &a).call(&by, &Relays::default(), open(&["films"], 1))).await.is_err());
    // nothing was kept: it still waits
    assert!(!d.path().join("nas.json").exists());

    let (d, hub) = (tempfile::tempdir().unwrap(), Hub::new());
    let p = phone(&hub, 1);
    let (_, key, _) = let_in(&hub, d.path(), &p, &a, open(&["films"], 1)).await;
    let c = p.dial(&key, NAS).await.unwrap();
    assert!(client::call(&c, p.me(&theirs, &other).call(&key, &Relays::default(), open(&["taxes"], 9))).await.is_err());
    assert!(client::list(&c, "taxes", "", "").await.is_err());
}

#[test]
fn a_text_is_good_for_an_hour_and_no_longer() {
    let (d, (_, a)) = (tempfile::tempdir().unwrap(), account(&[1]));
    let chain = a.encode();
    let good = |by: u8, until: u64| {
        let (k, _) = dev(by);
        let (j, joining) = Me { owner: a.owner, chain: &chain, device: &k }.text(&Relays::default()).unwrap();
        let word = Word::sign(&a.owner, &joining, until, k.public(), |m| k.sign(m));
        Joining { ticket: Ticket { owner: a.owner, word }.token(), ..j }.encode()
    };
    let waits = |t: &str| matches!(start(d.path(), folders(d.path()), Some(t)).unwrap(), Next::Wait(_));
    assert!(waits(&good(1, now())), "it has run out");
    assert!(waits(&good(1, now() + 3 * JOINING)), "it would last too long");
    assert!(waits("half a te"));
    assert!(matches!(start(d.path(), folders(d.path()), Some(&good(1, now() + 60))).unwrap(), Next::Join(_)));
}

// let in by the same account a second time, as in `let_in`, but its key was
// copied before and it was off when it was taken away
#[tokio::test(flavor = "multi_thread")]
async fn removed_while_off_and_let_in_again_it_has_a_new_key_and_the_old_one_is_refused() {
    let (d, hub, (_, a)) = (tempfile::tempdir().unwrap(), Hub::new(), account(&[1]));
    let p = phone(&hub, 1);
    let (_, old, first) = let_in(&hub, d.path(), &p, &a, open(&["films"], 1)).await;
    let thief = tempfile::tempdir().unwrap();
    std::fs::copy(d.path().join("nas.json"), thief.path().join("nas.json")).unwrap();
    // off, and taken away: the phone's list has it no more, and it hears nothing
    p.may.remove(&NodeKey(old));

    let hub = Hub::new();
    let p = phone(&hub, 1);
    let chain = a.encode();
    let me = p.me(&chain, &a);
    let (j, by) = me.text(&Relays::default()).unwrap();
    let text = j.encode();
    let code = candidate(d.path(), &text).code();
    let mut c = candidate(d.path(), &text);
    assert_eq!(c.code(), code, "the same new key after a restart");
    let t = hub.node(NodeKey(by), c.owners.clone(), vec![commonty_nas::join::ALPN.to_vec()]);
    let f = folders(d.path());
    let waits = tokio::spawn(async move { c.serve(&*t, &f, "Attic").await });
    let conn = p.dial(&by, commonty_nas::join::ALPN).await.unwrap();
    let (h, new) = client::hello(&conn, &by).await.unwrap();
    assert_ne!(new, old);
    // it proves the old one, which the app takes off the list; nobody else can say so
    assert_eq!(h.replaces(&by), Some(old));
    let mut lies = h.clone();
    lies.before.as_mut().unwrap().key = hex::encode(p.key.public());
    assert_eq!(lies.replaces(&by), None);
    client::allow(&conn, me.call(&new, &Relays::default(), open(&["films"], 1))).await.unwrap();
    conn.close("done");
    waits.await.unwrap().unwrap();
    let nas = serving(d.path(), Some(&text));
    run(&hub, &nas, &new);
    let c = p.dial(&new, NAS).await.unwrap();
    assert!(client::list(&c, "films", "", "").await.is_ok());

    // nothing of the old key is left on it
    let copied = std::fs::read_to_string(thief.path().join("nas.json")).unwrap();
    let secret = serde_json::from_str::<serde_json::Value>(&copied).unwrap()["seed"].as_str().unwrap().to_string();
    for e in std::fs::read_dir(d.path()).unwrap().flatten().filter(|e| e.path().is_file()) {
        assert!(!std::fs::read_to_string(e.path()).unwrap().contains(&secret), "{:?}", e.path());
    }
    // the copy runs with the old key: the phone takes nothing from it, and
    // the first text does not bring it back
    let copy = serving(thief.path(), Some(&first));
    run(&hub, &copy, &old);
    assert!(p.t.dial(&addr(&old, &Relays::default()), NAS).await.is_err(), "the old key is refused");
    let from = hub.node(NodeKey(old), copy.owners.clone(), vec![]);
    assert!(from.dial(&addr(&p.key.public(), &Relays::default()), NAS).await.is_err());
}

// what is pasted into a NAS, and lies in its settings, tells of the account
// and of the one device that made it
#[tokio::test(flavor = "multi_thread")]
async fn the_text_tells_nothing_of_the_owners_other_devices_and_waits_for_its_maker_alone() {
    let (d, hub, (_, a)) = (tempfile::tempdir().unwrap(), Hub::new(), account(&[1, 2]));
    let (p, tablet) = (phone(&hub, 1), phone(&hub, 2));
    let chain = a.encode();
    let (j, by) = p.me(&chain, &a).text(&Relays::default()).unwrap();
    let ticket = Ticket::parse(&j.ticket).unwrap();
    assert_eq!((ticket.owner, ticket.word.by()), (a.owner, Some(p.key.public())));
    assert!(j.encode().len() < 1200, "{}", j.encode().len());
    let mut c = candidate(d.path(), &j.encode());
    let kept = std::fs::read_to_string(d.path().join("joining.json")).unwrap();
    let other = dev(2).1;
    for told in [serde_json::to_string(&j).unwrap(), serde_json::to_string(&ticket.word).unwrap(), kept] {
        assert!(!told.contains(&hex::encode(other.sign)) && !told.contains(&hex::encode(other.seal)) && !told.contains("\"d2\""));
    }
    // even the owner's other device does not get to it
    let t = hub.node(NodeKey(by), c.owners.clone(), vec![commonty_nas::join::ALPN.to_vec()]);
    let f = folders(d.path());
    tokio::spawn(async move { c.serve(&*t, &f, "Attic").await });
    match tablet.dial(&by, commonty_nas::join::ALPN).await {
        Err(_) => {}
        Ok(c) => assert!(client::hello(&c, &by).await.is_err()),
    }
    let conn = p.dial(&by, commonty_nas::join::ALPN).await.unwrap();
    assert!(client::hello(&conn, &by).await.unwrap().0.before.is_none(), "it was let in by nobody before");
}

// a stranger's text for somebody's account: the NAS would wait for the
// stranger, who cannot let it in to that account
#[tokio::test(flavor = "multi_thread")]
async fn a_text_by_a_stranger_lets_nobody_in() {
    let (d, hub, (_, a)) = (tempfile::tempdir().unwrap(), Hub::new(), account(&[1]));
    let stranger = phone(&hub, 5);
    let chain = a.encode();
    let me = stranger.me(&chain, &a);
    let (j, by) = me.text(&Relays::default()).unwrap();
    let mut c = candidate(d.path(), &j.encode());
    let t = hub.node(NodeKey(by), c.owners.clone(), vec![commonty_nas::join::ALPN.to_vec()]);
    let f = folders(d.path());
    tokio::spawn(async move { c.serve(&*t, &f, "Attic").await });
    let conn = stranger.dial(&by, commonty_nas::join::ALPN).await.unwrap();
    let (_, key) = client::hello(&conn, &by).await.unwrap();
    assert!(client::allow(&conn, me.call(&key, &Relays::default(), open(&["films"], 1))).await.is_err());
    assert!(!d.path().join("nas.json").exists());
}

#[test]
fn a_pass_is_for_one_key_by_a_device_of_the_chain_and_ends() {
    let (_, a) = account(&[1]);
    let (k, _) = dev(1);
    let (s, _) = dev(5);
    let pass = |by: &FileDeviceKey, until| Pass { chain: a.encode(), word: Word::sign(&a.owner, &[3; 32], until, by.public(), |m| by.sign(m)) };
    let p = Pass::parse(&pass(&k, now() + 100).token()).unwrap();
    assert!(p.checked(&[3; 32]).is_some());
    assert!(p.checked(&[4; 32]).is_none());
    assert!(pass(&s, now() + 100).checked(&[3; 32]).is_none());
    assert!(pass(&k, now()).checked(&[3; 32]).is_none());
    assert!(pass(&k, now() + 2 * LASTS).checked(&[3; 32]).is_none(), "none for ever");
    let mut longer = p.clone();
    longer.word.until += 1;
    assert!(longer.checked(&[3; 32]).is_none());
}

// nothing outside the opened folder is reached, however it is asked for
#[test]
fn no_path_and_no_link_leads_out_of_a_folder() {
    use std::os::unix::fs::symlink;
    let d = tempfile::tempdir().unwrap();
    let f = folders(d.path());
    let films = d.path().join("folders/films");
    std::fs::write(d.path().join("secret"), b"out").unwrap();
    symlink(d.path().join("secret"), films.join("link")).unwrap();
    symlink(d.path().join("folders/taxes"), films.join("dir")).unwrap();
    std::fs::create_dir(films.join("sub")).unwrap();
    rustix::fs::mknodat(rustix::fs::CWD, films.join("pipe"), rustix::fs::FileType::Fifo, 0o600.into(), 0).unwrap();
    for (folder, path) in [
        ("films", "../taxes/2025.txt"),
        ("films", "/etc/passwd"),
        ("films", "sub/../one.txt"),
        ("films", "./one.txt"),
        ("films", "link"),
        ("films", "dir/2025.txt"),
        ("films", "pipe"),
        ("films", "sub"),
        ("films", "one.txt\0"),
        ("..", "secret"),
        ("films/sub", ""),
        ("", "films/one.txt"),
    ] {
        assert!(f.open(folder, path, 0, 10).is_err(), "{folder} {path}");
    }
    assert!(f.list("films", "dir", "").is_err());
    let names: Vec<String> = f.list("films", "", "").unwrap().entries.into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["one.txt", "sub"]);
}

#[test]
fn a_long_folder_comes_in_pages_whole() {
    let d = tempfile::tempdir().unwrap();
    let f = folders(d.path());
    for i in 0..1203 {
        std::fs::write(d.path().join(format!("folders/films/f{i:04}")), b"").unwrap();
    }
    let (mut all, mut after) = (vec![], String::new());
    loop {
        let l = f.list("films", "", &after).unwrap();
        all.extend(l.entries.into_iter().map(|e| e.name));
        after = l.last;
        if !l.more {
            break;
        }
    }
    assert_eq!(all.len(), 1204);
    all.dedup();
    assert_eq!(all.len(), 1204);
}
