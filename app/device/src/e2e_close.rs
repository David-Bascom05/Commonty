//! Closing an account, from end to end on the real path (docs/design/accounts.md,
//! Closing an account): the app's devices, real boxes (piece servers over the
//! loopback network, each with its own read of the users log) and the users
//! Worker's own code with its clock moved on (`local::serve_ahead`). Signed
//! time comes from stand-in Roughtime operators whose time the test sets
//! apart from everyone's clock (`time_evidence::fake`).
//!
//! - Only the recovery key closes: a stolen device alone cannot.
//! - Closed, the account reads, downloads everything and restores, and does
//!   nothing else; restored within the 90 days, it is as it was.
//! - Closed again and left: after the users Worker's 90 days it expires and
//!   nothing restores it; the boxes count its 90 days by signed time, never
//!   by the Worker's clock or their own, and once they are over every box
//!   still keeps its space while retention holds it (closed.rs: erasure waits
//!   for verified retirement evidence, as a removed member's does).
//! - Its username stays reserved, and its recovery key opens nothing.
use crate::device::Device;
use crate::signin::Config;
use commonty_accounts::transport::Http;
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::closing::CLOSE_SECONDS;
use commonty_accounts_worker::local::serve_ahead;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_keystore::FileStore;
use commonty_storage::boxes::{owner_prefix, DirStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::keys::Keys;
use commonty_storage::time_evidence::{fake, Evidence, Policy};
use commonty_storage_net::closed::{Closures, TimeSource};
use commonty_storage_net::config::place_id;
use commonty_storage_net::remote::{spec, Route};
use commonty_storage_net::removed::{RootGate, UsersLog};
use commonty_storage_net::server::PieceServer;
use commonty_storage_net::service::direct;
use ed25519_dalek::SigningKey;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

const PROTECTED: bool = commonty_storage::protection::ON;
const PIN: &str = "135790";
const DAY: u64 = 24 * 60 * 60;
// the stand-in operators' seed
const TIME: u8 = 60;

fn z(s: &str) -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(s.into()))
}

// what the stand-in operators sign: the time the test sets, nobody's clock
struct Signed(Arc<AtomicU64>);

impl TimeSource for Signed {
    fn evidence(&self, _: &Policy, nonce: &[u8; 32]) -> std::io::Result<Evidence> {
        Ok(fake::evidence(TIME, nonce, self.0.load(Ordering::SeqCst)))
    }
}

struct World {
    tmp: tempfile::TempDir,
    url: String,
    owner: Key,
    admins: Vec<String>,
    boxes: Vec<BoxRec>,
    // each box's data, its own read of the users log and its closures
    disks: Vec<(PathBuf, Arc<UsersLog>, Closures)>,
    service: Arc<Mutex<Service>>,
    ahead: Arc<AtomicU64>,
    signed: Arc<AtomicU64>,
    _rt: tokio::runtime::Runtime,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let (_, admin_public) = crate::testing::ssh_key(tmp.path());
        std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
        std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
        let owner = [6; 32];
        let admins = vec![admin_public];
        let (addr, service, ahead) = serve_ahead(Service::new(owner, admins.clone())).unwrap();
        let url = format!("http://{addr}");
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        // signed time starts at the real time: the operators' word, not the boxes'
        let signed = Arc::new(AtomicU64::new(crate::device::now()));
        let mut boxes = vec![];
        let mut disks = vec![];
        for i in 0..2u8 {
            let key = SigningKey::from_bytes(&[70 + i; 32]);
            let data = tmp.path().join(format!("box{i}"));
            let disk = Arc::new(DirStore::create(&data).unwrap());
            let log = Arc::new(UsersLog::new(&url, owner, admins.clone()).every(0));
            let gate = Arc::new(RootGate::new(Box::new(log.clone()), 0));
            let server = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30).with_roots(gate));
            let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
            let at = listener.local_addr().unwrap();
            rt.spawn(direct(listener, server, key.clone()));
            let public = key.verifying_key().to_bytes();
            boxes.push(BoxRec {
                place: place_id(&public),
                path: spec(&public, &[Route::Direct(format!("http://{at}"))]),
                region: format!("r{i}"),
                home: format!("h{i}"),
                name: format!("box{i}"),
            });
            let closures = Closures::load(&data, fake::policy(TIME), Box::new(Signed(signed.clone()))).unwrap();
            disks.push((data, log, closures));
        }
        // a box takes nothing signed in the second it started
        std::thread::sleep(std::time::Duration::from_millis(1100));
        World { tmp, url, owner, admins, boxes, disks, service, ahead, signed, _rt: rt }
    }

    fn device(&self, name: &str) -> Device {
        let dir = self.tmp.path().join(name);
        Device::with_parts(
            &dir,
            Box::new(FileStore::new(dir.join("keys"))),
            Config {
                transport: Arc::new(Http::new(&self.url)),
                owner: Some(self.owner),
                admins: self.admins.clone(),
                boxes: self.boxes.clone(),
                mail_url: None,
                mail_keys: vec![],
                names_key: None,
                users_url: None,
                storage_url: None,
                storage_key: None,
                transport_relays: Vec::new(),
                domain: "commonty.org".into(),
            },
            None,
            None,
        )
    }

    // the users Worker's clock, moved on
    fn later(&self, secs: u64) {
        self.ahead.fetch_add(secs, Ordering::SeqCst);
    }

    // each box's repair round, as far as closed accounts go (Repairer::erase_closed)
    // on how many boxes an erasure was due: done, or with home-loss protection
    // refused, as retention holds the space
    fn rounds(&self) -> usize {
        self.disks.iter().filter(|(data, log, c)| match c.pass(&DirStore::open(data).unwrap(), &log.closures().unwrap()) {
            Ok(n) => { assert!(n == 0 || !PROTECTED, "nothing is erased under retention"); n > 0 }
            Err(e) => { assert!(PROTECTED && e.to_string().contains("retention blocks"), "{e}"); true }
        }).count()
    }

    fn space_on_every_box(&self, storage: &Key) -> Vec<bool> {
        self.disks.iter().map(|(data, _, _)| !DirStore::open(data).unwrap().list(&owner_prefix(storage)).unwrap().is_empty()).collect()
    }
}

fn closed(d: &Device) -> Option<commonty_app_core::commands::ClosedView> {
    d.fresh_state().unwrap();
    d.status().account.unwrap().closed
}

#[test]
fn closed_restored_closed_again_then_erased_when_due_with_the_name_kept() {
    let w = World::new();
    // the fleet's owner, and ann, whom it invites
    let laptop = w.device("laptop");
    let first = crate::testing::commonty(
        w.tmp.path(),
        &w.url,
        &w.tmp.path().join("admin"),
        &["account", "first-invite", "--owner", &hex::encode(w.owner)],
    );
    let first = first.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(z(PIN)).unwrap();
    laptop.save_locked("david.txt", b"david's").unwrap();
    // a lock and an unlock: what was saved is on the boxes
    laptop.lock(Why::Asked);
    laptop.unlock(Some(PIN)).unwrap();
    let invite = laptop.test_invite(Some("ann@example.org"));
    let phone = w.device("phone");
    phone.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    let recovery = phone.test_sign_up(z(PIN)).unwrap().recovery.unwrap();
    let storage = Keys::from_recovery(&recovery).unwrap().owner();
    phone.save_locked("notes.txt", b"ann's notes").unwrap();
    phone.save_locked("photos/2026/beach.jpg", b"a photo").unwrap();
    phone.lock(Why::Asked);
    phone.unlock(Some(PIN)).unwrap();
    // a second device of ann's, approved by the phone: the one later stolen
    let tablet = w.device("tablet");
    let joining = tablet.sign_in(&SignIn::Join { name: "ann".into(), pin: z(PIN) }).unwrap().joining.unwrap();
    phone.manage(&Manage::Approve { code: joining.code }).unwrap();
    assert!(tablet.sign_in(&SignIn::Poll { pin: z(PIN) }).unwrap().done);
    assert_eq!(w.space_on_every_box(&storage), vec![true, true]);
    let david = laptop.test_storage_root();
    assert_eq!(w.space_on_every_box(&david), vec![true, true]);

    // before the close, a new device signing in with the recovery key reads them
    let before = w.device("before");
    before.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery.clone()), pin: z(PIN) }).unwrap();
    assert_eq!(before.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    drop(before);

    // downloading everything is the closed account's alone, and asks for
    // the device again
    let out = tempfile::tempdir().unwrap();
    let e = phone.download_everything(out.path()).unwrap_err();
    assert!(e.contains("closed account"), "{e}");
    assert!(phone.may_export_all(&z(PIN)).is_err());

    // -- a stolen device alone never closes it: only the recovery key does --
    let other = Keys::generate().unwrap().recovery_key();
    let e = tablet.manage(&Manage::CloseAccount { recovery: Zeroizing::new(other), pin: z(PIN) }).unwrap_err();
    assert!(e.contains("recovery key"), "{e}");
    assert!(closed(&tablet).is_none());
    // nor can the fleet's owner close theirs: the fleet needs one
    let david_key = Keys::generate().unwrap().recovery_key();
    assert!(laptop.manage(&Manage::CloseAccount { recovery: Zeroizing::new(david_key), pin: z(PIN) }).is_err());

    // -- closed, then restored within the 90 days --
    phone.manage(&Manage::CloseAccount { recovery: Zeroizing::new(recovery.clone()), pin: z(PIN) }).unwrap();
    let c = closed(&phone).expect("closed");
    assert_eq!(c.until, c.since + CLOSE_SECONDS);
    assert!(!c.expired);
    {
        let s = w.service.lock().unwrap();
        assert!(s.outbox().iter().any(|e| e.event == "account-closed" && e.to == "ann@example.org"));
    }
    // every box notes the close and asks signed time when it starts counting
    assert_eq!(w.rounds(), 0);
    // it reads and downloads everything; nothing new goes up
    assert_eq!(phone.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    phone.save_locked("after-close.txt", b"local only").unwrap();
    assert!(phone.view("after-close.txt").is_err(), "nothing new reaches the boxes");
    assert!(phone.may_export_all(&z("000000")).is_err(), "the wrong PIN");
    phone.may_export_all(&z(PIN)).unwrap();
    let crate::download::Downloaded { folder, files, missing } = phone.download_everything(out.path()).unwrap();
    assert_eq!((files, missing), (3, vec![]));
    // what is only on this device is in it too
    assert_eq!(std::fs::read(folder.join("after-close.txt")).unwrap(), b"local only");
    assert_eq!(std::fs::read(folder.join("notes.txt")).unwrap(), b"ann's notes");
    assert_eq!(std::fs::read(folder.join("photos/2026/beach.jpg")).unwrap(), b"a photo");
    // a new device still signs in to take it all out
    let cafe = w.device("cafe");
    cafe.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery.clone()), pin: z(PIN) }).unwrap();
    assert_eq!(cafe.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    // a day short of the 90 days, the tablet restores it
    w.later(CLOSE_SECONDS - DAY);
    tablet.manage(&Manage::RestoreAccount { pin: z(PIN) }).unwrap();
    assert!(closed(&phone).is_none());
    phone.save_locked("restored.txt", b"back").unwrap();
    assert_eq!(phone.view("restored.txt").unwrap().text.as_deref(), Some("back"));

    // -- closed again and left: the users Worker's 90 days pass --
    phone.lock(Why::Asked);
    phone.unlock(Some(PIN)).unwrap();
    phone.manage(&Manage::CloseAccount { recovery: Zeroizing::new(recovery.clone()), pin: z(PIN) }).unwrap();
    assert_eq!(w.rounds(), 0);
    let anchored = w.signed.load(Ordering::SeqCst);
    w.later(CLOSE_SECONDS + 1);
    let e = tablet.manage(&Manage::RestoreAccount { pin: z(PIN) }).unwrap_err();
    assert!(e.contains("NoAccount") || e.contains("Expired"), "{e}");
    assert!(laptop.fresh_state().unwrap().member_named("ann").is_none());
    // the log says expired, but signed time is a day short of the 90 days
    // since the boxes saw the close: the Worker's clock alone erases nothing
    w.signed.store(anchored + CLOSE_SECONDS - DAY, Ordering::SeqCst);
    assert_eq!(w.rounds(), 0);
    assert_eq!(w.space_on_every_box(&storage), vec![true, true]);
    // and once the operators agree it is due on every box: it goes there,
    // or with home-loss protection stays while retention holds it
    w.signed.store(anchored + CLOSE_SECONDS + 2, Ordering::SeqCst);
    assert_eq!(w.rounds(), 2);
    assert_eq!(w.space_on_every_box(&storage), vec![PROTECTED, PROTECTED]);
    assert_eq!(w.space_on_every_box(&david), vec![true, true]);
    assert_eq!(laptop.view("david.txt").unwrap().text.as_deref(), Some("david's"));

    // -- the username stays reserved, and the recovery key opens nothing --
    let again = laptop.test_invite(None);
    let thief = w.device("thief");
    let e = thief.sign_in(&SignIn::Hold { invite: again, name: "ann".into() }).unwrap_err();
    assert!(e.contains("NameHeld") || e.contains("HeldByOther") || e.contains("taken"), "{e}");
    let late = w.device("late");
    assert!(late.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: z(PIN) }).is_err());
}
