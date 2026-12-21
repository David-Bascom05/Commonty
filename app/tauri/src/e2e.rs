//! Signing in from end to end, headless: the users service's logic on this
//! machine over HTTP, the `commonty` command making the fleet's first
//! invite, and app devices (their key stores in files) signing up with a
//! held name (the first of them then inviting), joining by code with the
//! approval on a device already in, signing in with a security key, a
//! password and the recovery key, and a revoke cutting a device off at the
//! users service and at the boxes.
//!
//! The command is found at COMMONTY_CLI, else beside this test's binary
//! (`cargo build -p commonty` first).
use crate::device::Device;
use crate::signin::Config;
use commonty_accounts::transport::Http;
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::{Authenticator, Fake, Unlocked};
use commonty_app_core::commands::{Admin, Manage, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_keystore::FileStore;
use commonty_storage::catalog::BoxRec;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use zeroize::Zeroizing;

const PIN: &str = "654321";

fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new(PIN.into()))
}

// one key, plugged into one device after another
struct Plugged(Arc<Fake>);

impl Authenticator for Plugged {
    fn way(&self) -> &'static str {
        self.0.way()
    }
    fn available(&self) -> bool {
        self.0.available()
    }
    fn enroll(&self, user: &[u8], name: &str, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        self.0.enroll(user, name, salt, pin)
    }
    fn unlock_at(&self, rp: &str, salt: &[u8; 32], pin: Option<&str>) -> Result<Unlocked, String> {
        self.0.unlock_at(rp, salt, pin)
    }
}

struct World {
    tmp: tempfile::TempDir,
    url: String,
    owner: Key,
    admins: Vec<String>,
    boxes: Vec<BoxRec>,
    key: Arc<Fake>,
}

impl World {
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
            Some(Box::new(Plugged(self.key.clone()))),
            None,
        )
    }
}

pub(crate) fn cli() -> PathBuf {
    if let Some(p) = std::env::var_os("COMMONTY_CLI") {
        return PathBuf::from(p);
    }
    // target/debug/commonty, above this test wherever cargo put it
    // (target/debug/deps/, or target/debug/build/<crate>/<hash>/out/ in newer cargo)
    let me = std::env::current_exe().unwrap();
    me.ancestors()
        .skip(1)
        .map(|dir| dir.join("commonty"))
        .find(|p| p.is_file())
        .expect("build the command first (cargo build -p commonty) or set COMMONTY_CLI")
}

pub(crate) fn commonty(repo: &Path, url: &str, key: &Path, args: &[&str]) -> String {
    let out = Command::new(cli())
        .args(args)
        .args(["--repo", repo.to_str().unwrap(), "--url", url, "--key", key.to_str().unwrap()])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "commonty {args:?}: {text}");
    text
}

// `region` run while a sync holds the client, the sync given back only
// once `region` is done: nothing in it may wait for the client (counted
// where every wait for it begins, `Device::client_inner`, so a wait that
// gives up counts too), and one that waits on never finishes while it is
// out (the sync gives it back after SYNC_HELD at most): both fail by
// themselves, on any machine. And what `region` did, timed by
// this thread's time on a CPU, which a busy machine does not stretch: the
// wall clock also counted every moment the thread waited for a CPU, and an
// Intel Mac runner, four tests at once beside git pushes, timed 4 ms of
// work at 168 ms (2026-12-21, photos_an_older_library_upgrades_...)
const SYNC_HELD: std::time::Duration = std::time::Duration::from_secs(30);
fn with_a_sync_out<T>(laptop: &Device, region: impl FnOnce() -> T) -> (T, std::time::Duration, std::time::Duration) {
    std::thread::scope(|s| {
        let (out_tx, out_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let away = s.spawn(move || laptop.with_client_away(|_| {
            out_tx.send(()).unwrap();
            done_rx.recv_timeout(SYNC_HELD).is_ok()
        }));
        out_rx.recv().unwrap();
        let waits = laptop.client_waits.load(std::sync::atomic::Ordering::SeqCst);
        let (cpu, wall) = (thread_cpu(), std::time::Instant::now());
        let out = region();
        let (cpu, wall) = (thread_cpu() - cpu, wall.elapsed());
        let waited = laptop.client_waits.load(std::sync::atomic::Ordering::SeqCst) - waits;
        let _ = done_tx.send(());
        assert_eq!(away.join().unwrap(), Some(true), "it waited for the sync: done only after the sync gave the client back ({wall:?})");
        assert_eq!(waited, 0, "it waited for the client {waited} times behind a sync ({wall:?})");
        (out, cpu, wall)
    })
}

// this thread's time on a CPU (CLOCK_THREAD_CPUTIME_ID: 3 on Linux, 16 on
// the Mac)
fn thread_cpu() -> std::time::Duration {
    use std::ffi::{c_int, c_long};
    #[repr(C)]
    struct Timespec {
        sec: c_long,
        nsec: c_long,
    }
    unsafe extern "C" {
        fn clock_gettime(clock: c_int, at: *mut Timespec) -> c_int;
    }
    #[cfg(target_os = "macos")]
    const CLOCK_THREAD_CPUTIME_ID: c_int = 16;
    #[cfg(not(target_os = "macos"))]
    const CLOCK_THREAD_CPUTIME_ID: c_int = 3;
    let mut at = Timespec { sec: 0, nsec: 0 };
    // fills `at` and nothing else
    assert_eq!(unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut at) }, 0, "no thread CPU clock");
    std::time::Duration::new(at.sec as u64, at.nsec as u32)
}

// the groups of a shown recovery key a step asks back, typed
fn typed_groups(shown: &commonty_app_core::commands::Step) -> Zeroizing<String> {
    let key = shown.recovery.clone().unwrap();
    let groups: Vec<&str> = key.split('-').skip(1).collect();
    Zeroizing::new(shown.check.clone().unwrap().iter().map(|g| groups[*g as usize - 1]).collect::<Vec<_>>().join(" "))
}

pub(crate) fn ssh_key(dir: &Path) -> (PathBuf, String) {
    let key = dir.join("admin");
    assert!(Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "admin", "-f"])
        .arg(&key)
        .status()
        .unwrap()
        .success());
    let public = std::fs::read_to_string(key.with_extension("pub")).unwrap();
    (key, public.trim().to_string())
}

#[test]
fn first_invite_sign_up_join_approve_ways_in_and_revoke() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(
        tmp.path().join("fleet/fleet.json"),
        serde_json::json!({ "adminKeys": [admin_public] }).to_string(),
    )
    .unwrap();

    // the fleet's key: no one's
    let owner = [3; 32];
    let (addr, service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let ann_box = tmp.path().join("ann-box");
    let mut w = World {
        url: url.clone(),
        owner,
        admins: vec![admin_public],
        // what a new device signing in with a way learns from the storage service
        boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")),
        tmp,
    };
    let repo = w.tmp.path();

    // the admin key makes the first invite; the first person joins like anyone
    let out = commonty(repo, &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    // the recovery key is shown and two of its groups typed back before
    // anything is made; it is the same key however often it is shown
    let shown = laptop.sign_in(&SignIn::Prepare).unwrap();
    let key = shown.recovery.clone().unwrap();
    assert_eq!(laptop.sign_in(&SignIn::Prepare).unwrap().recovery, Some(key.clone()));
    let bad = laptop.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new("AAAAA BBBBB".into()) }).unwrap_err();
    assert!(bad.contains("not the recovery key"), "{bad}");
    assert!(service.lock().unwrap().state().account_named("david").is_none(), "nothing made before the key is typed back");
    let groups: Vec<&str> = key.split('-').skip(1).collect();
    let typed = shown.check.unwrap().iter().map(|g| groups[*g as usize - 1]).collect::<Vec<_>>().join(" ");
    // a stop after the users service took the sign-up keeps the key: the
    // next try goes on with it, and is not refused as signed in already
    crate::account::CRASH_AT.with(|c| c.set(Some("signed-up")));
    assert!(laptop.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed.clone()) }).is_err());
    crate::account::CRASH_AT.with(|c| c.set(None));
    assert!(service.lock().unwrap().state().account_named("david").is_some());
    assert_eq!(laptop.sign_in(&SignIn::Prepare).unwrap().recovery, Some(key.clone()));
    let s = laptop.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed) }).unwrap();
    assert!(s.done && s.recovery.is_none(), "the key is never handed out again");
    assert_eq!(laptop.test_storage_root(), commonty_storage::keys::Keys::from_recovery(&key).unwrap().owner());
    let a = laptop.status().account.expect("the laptop has its account");
    assert_eq!(a.username, "david");
    assert!(a.reminder);
    assert!(a.admin, "the first account is the fleet's owner, an admin");
    // whoever joined first owns the fleet; the admin key invites no one now
    {
        let st = service.lock().unwrap().state().clone();
        assert_eq!(Some(st.names.owner), st.account_named("david"));
    }
    let again = Command::new(cli())
        .args(["account", "first-invite", "--repo", repo.to_str().unwrap(), "--url", &url, "--key", admin.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("already has accounts"));

    // david invites, one by email
    let invite = laptop.test_invite(Some("ann@example.org"));
    let other_invite = laptop.test_invite(None);
    // the window's invite: the code goes only to the address, by the users service
    assert!(laptop.admin(&Admin::Invite { email: "not an address".into() }).is_err());
    laptop.admin(&Admin::Invite { email: "bo@example.org".into() }).unwrap();
    {
        let s = service.lock().unwrap();
        assert!(s.outbox().iter().any(|e| e.event == "invite-created" && e.to == "bo@example.org" && e.code.is_some()));
    }

    // sign-up: the name first, held; nobody else gets it meanwhile
    let phone = w.device("phone");
    let s = phone.sign_in(&SignIn::Hold { invite: invite.clone(), name: "ann".into() }).unwrap();
    assert!(s.holding.is_some());
    let stranger = w.device("stranger");
    let err = stranger
        .sign_in(&SignIn::Hold { invite: other_invite, name: "ann".into() })
        .unwrap_err();
    assert!(err.contains("HeldByOther"), "{err}");
    let s = phone.test_sign_up(pin()).unwrap();
    let recovery = s.recovery.clone().unwrap();
    let a = phone.status().account.unwrap();
    assert_eq!(a.username, "ann");
    assert!(a.reminder, "one device and the recovery key: reminded");
    // a member is no admin: no members list, no invites
    assert!(!a.admin);
    assert!(phone.admin(&Admin::Members).is_err());
    assert!(phone.admin(&Admin::Invite { email: "x@example.org".into() }).is_err());
    // the owner makes ann an admin: proposed and approved at once
    let members: Vec<serde_json::Value> = serde_json::from_value(laptop.admin(&Admin::Members).unwrap()).unwrap();
    let ann_key = members.iter().find(|m| m["name"] == "ann").unwrap()["key"].as_str().unwrap().to_string();
    assert!(members.iter().any(|m| m["name"] == "david" && m["owner"] == true && m["me"] == true));
    assert_eq!(laptop.admin(&Admin::MakeAdmin { key: ann_key }).unwrap()["admin"], true);
    phone.fresh_state().unwrap();
    assert!(phone.status().account.unwrap().admin);
    // the invite is spent
    assert!(stranger.sign_in(&SignIn::Hold { invite, name: "ann2".into() }).is_err());
    // the open invites, with their addresses, for admins only; bo's cancelled
    let open: Vec<serde_json::Value> = serde_json::from_value(laptop.admin(&Admin::Invites).unwrap()).unwrap();
    assert_eq!(open.len(), 2, "{open:?}");
    let bo = open.iter().find(|i| i["email"] == "bo@example.org").unwrap()["key"].as_str().unwrap().to_string();
    assert!(open.iter().all(|i| i["sent"].as_u64().is_some()));
    laptop.admin(&Admin::CancelInvite { key: bo.clone() }).unwrap();
    let open: Vec<serde_json::Value> = serde_json::from_value(laptop.admin(&Admin::Invites).unwrap()).unwrap();
    assert!(open.iter().all(|i| i["key"] != bo.as_str()) && open.len() == 1);
    {
        let s = service.lock().unwrap();
        assert!(!s.outbox().iter().any(|e| e.to == "bo@example.org"), "the cancelled invite's email is not sent");
    }
    // ann's storage on a box of her own
    phone.test_add_box(&ann_box).unwrap();
    w.boxes = phone.test_boxes();
    phone.save_locked("notes.txt", b"ann's notes").unwrap();
    phone.lock(Why::Asked);
    phone.unlock(Some(PIN)).unwrap();

    // a second device: it shows a code, the phone approves it
    let tablet = w.device("tablet");
    let s = tablet.sign_in(&SignIn::Join { name: "ann".into(), pin: pin() }).unwrap();
    let joining = s.joining.unwrap();
    assert!(!joining.qr.is_empty());
    let waiting = tablet.sign_in(&SignIn::Poll { pin: pin() }).unwrap();
    assert!(!waiting.done, "not approved yet");
    let approved = phone.manage(&Manage::Approve { code: joining.code.clone() }).unwrap();
    let done = tablet.sign_in(&SignIn::Poll { pin: pin() }).unwrap();
    assert!(done.done);
    assert_eq!(done.fingerprint, approved.fingerprint, "both screens show the same");
    assert_eq!(tablet.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    let a = phone.status().account.unwrap();
    assert!(!a.reminder, "two devices");
    // the mail side hears of the new device, at ann's address from the invite
    {
        let s = service.lock().unwrap();
        let ev: Vec<_> = s.outbox().into_iter().filter(|e| e.event == "device-added").collect();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].to, "ann@example.org");
    }

    // a security key, added from the phone (asked again), then signing in a new device with it
    assert!(phone.manage(&Manage::AddSecurityKey { pin: Some(Zeroizing::new("000000".into())), key_pin: Some(Zeroizing::new("2468".into())) }).is_err(), "a wrong device PIN when asked again");
    phone
        .manage(&Manage::AddSecurityKey { pin: pin(), key_pin: Some(Zeroizing::new("2468".into())) })
        .unwrap();
    let desk = w.device("desk");
    desk.sign_in(&SignIn::SecurityKey { name: "ann".into(), pin: pin(), key_pin: Some(Zeroizing::new("2468".into())) })
        .unwrap();
    assert_eq!(desk.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));

    // a key made before keys moved to their own host: signed in with once at
    // the old relying party, made again at the new one, the old way's
    // removal asked
    w.key.age_to_legacy();
    let old_way = {
        let s = commonty_accounts::ways::salt(&w.owner, commonty_accounts_core::signin::SECURITY_KEY);
        let out = w.key.unlock_at(commonty_app_authn::LEGACY_RP_ID, &s, Some("2468")).unwrap();
        let secret = commonty_accounts::ways::way_secret(commonty_accounts_core::signin::SECURITY_KEY, out.secret.as_ref());
        commonty_storage::keys::KeySigner::public(&commonty_storage::keys::FileDeviceKey::from_secret(*secret))
    };
    let den = w.device("den");
    let moved = den
        .sign_in(&SignIn::SecurityKey { name: "ann".into(), pin: pin(), key_pin: Some(Zeroizing::new("2468".into())) })
        .unwrap();
    assert!(moved.done);
    assert!(moved.pending.as_deref().unwrap_or_default().contains("now belongs"), "{moved:?}");
    assert_eq!(w.key.rps().last().map(String::as_str), Some(commonty_app_authn::RP_ID));
    {
        let st = service.lock().unwrap().state().clone();
        let ann = st.account_named("ann").unwrap();
        let i = commonty_accounts_core::signin::find(&st.signin, &ann).unwrap();
        let a = &st.signin.accounts[i];
        let gone = !commonty_accounts_core::signin::listed(&a.ways, &old_way);
        assert!(gone || commonty_accounts_core::signin::pending_of(&a.pending, &old_way).is_some(), "the old way's removal is asked");
    }
    // the key signs in at its new host from now on
    let attic = w.device("attic");
    let plain = attic
        .sign_in(&SignIn::SecurityKey { name: "ann".into(), pin: pin(), key_pin: Some(Zeroizing::new("2468".into())) })
        .unwrap();
    assert!(plain.done && plain.pending.is_none(), "{plain:?}");

    // a password: weak ones refused; then a new device signs in with it
    let weak = phone.manage(&Manage::SetPassword { password: Zeroizing::new("password1234".into()), pin: pin() });
    assert!(weak.is_err());
    phone
        .manage(&Manage::SetPassword { password: Zeroizing::new("violet-tractor-unwinds-slowly-42".into()), pin: pin() })
        .unwrap();
    let library = w.device("library");
    assert!(library
        .sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new("violet-tractor-unwinds-slowly-41".into()), pin: pin() })
        .is_err());
    library
        .sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new("violet-tractor-unwinds-slowly-42".into()), pin: pin() })
        .unwrap();
    assert_eq!(library.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));

    // everything lost but the recovery key
    let new_phone = w.device("new-phone");
    new_phone
        .sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery.clone()), pin: pin() })
        .unwrap();
    assert_eq!(new_phone.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    // the boxes it found kept by how they are reached, which the feed and
    // the private networks follow, never as stores in memory
    let paths = new_phone.with_client(|c| Ok(c.cat.boxes.iter().map(|b| b.path.clone()).collect::<Vec<_>>())).unwrap();
    assert!(!paths.is_empty() && paths.iter().all(|p| !p.starts_with("mem:")), "{paths:?}");

    // the tablet is stolen: the phone revokes it (asked again)
    let tablet_key = tablet.test_device_key();
    assert!(phone.status().account.unwrap().ways.iter().any(|w| w.key == tablet_key));
    let asked = phone.manage(&Manage::Revoke { key: tablet_key.clone(), pin: pin() }).unwrap();
    // from another approved device it waits a day at the users service, shown
    // on every device; the recovery key decides it at once
    assert!(!asked.done && asked.pending.is_some(), "{asked:?}");
    let k = commonty_accounts::users::hex32(&tablet_key).unwrap();
    let st = service.lock().unwrap().state().clone();
    let ann_i = commonty_accounts_core::signin::find(&st.signin, &st.account_named("ann").unwrap()).unwrap();
    assert!(commonty_accounts_core::signin::listed(&st.signin.accounts[ann_i].ways, &k), "still listed while it waits");
    assert!(commonty_accounts_core::signin::speaker_ok(&st.signin, &st.names, &st.account_named("ann").unwrap(), &k), "it still speaks: no device silences another");
    let waiting = phone.status().account.unwrap().removals;
    assert_eq!((waiting.len(), waiting[0].key.as_str(), waiting[0].by_me), (1, tablet_key.as_str(), true));
    let other = commonty_storage::keys::Keys::generate().unwrap().recovery_key();
    assert!(phone
        .manage(&Manage::DecideRemoval { key: tablet_key.clone(), recovery: Zeroizing::new(other), remove: true, pin: pin() })
        .is_err());
    phone
        .manage(&Manage::DecideRemoval { key: tablet_key.clone(), recovery: Zeroizing::new(recovery.clone()), remove: true, pin: pin() })
        .unwrap();
    assert!(phone.status().account.unwrap().removals.is_empty());
    // the recovery key typed once: the devices may make the full run of changes again
    assert!(phone.status().account.unwrap().device_changes_left < commonty_storage::account::DEVICE_RUN as u64);
    phone.manage(&Manage::RenewWithRecovery { recovery: Zeroizing::new(recovery.clone()), pin: pin() }).unwrap();
    assert_eq!(phone.status().account.unwrap().device_changes_left, commonty_storage::account::DEVICE_RUN as u64);
    // refused at the users service and at the boxes
    let st = service.lock().unwrap().state().clone();
    assert!(!commonty_accounts_core::signin::speaker_ok(&st.signin, &st.names, &st.account_named("ann").unwrap(), &k));
    tablet.lock(Why::Asked);
    let err = tablet.unlock(Some(PIN)).unwrap_err();
    assert!(err.contains("removed"), "{err}");
    assert!(phone.status().account.unwrap().ways.iter().all(|w| w.key != tablet_key));
    // what the phone writes next, the tablet's old keys do not open
    phone.save_locked("after.txt", b"new").unwrap();
    assert_eq!(phone.view("after.txt").unwrap().text.as_deref(), Some("new"));

    // the recovery key replaced from the phone: the current one typed (and
    // the device PIN asked again), the new one shown, then saved
    assert!(phone.manage(&Manage::NewRecovery { key: Zeroizing::new("CRK1-00000".into()), pin: pin() }).is_err());
    let other = commonty_storage::keys::Keys::generate().unwrap().recovery_key();
    assert!(phone.manage(&Manage::NewRecovery { key: Zeroizing::new(other), pin: pin() }).is_err(), "another key");
    let shown = phone.manage(&Manage::NewRecovery { key: Zeroizing::new(recovery.clone()), pin: pin() }).unwrap();
    let replaced = shown.recovery.clone().unwrap();
    assert!(!shown.done && replaced != recovery);
    // two groups of the new key typed back first; a wrong one leaves it waiting
    let typed = typed_groups(&shown);
    assert!(phone.manage(&Manage::ReplaceRecovery { check: Zeroizing::new("AAAAA BBBBB".into()) }).is_err());
    phone.manage(&Manage::ReplaceRecovery { check: typed.clone() }).unwrap();
    assert!(phone.manage(&Manage::ReplaceRecovery { check: typed }).is_err(), "nothing waiting a second time");
    // the periodic check: only the key in force passes
    assert!(phone.manage(&Manage::CheckRecovery { key: Zeroizing::new(recovery.clone()) }).is_err());
    phone.manage(&Manage::CheckRecovery { key: Zeroizing::new(replaced.clone()) }).unwrap();
    assert!(!phone.status().account.unwrap().recovery_check_due);
    assert!(phone.recovery_check_due(crate::device::now() + crate::account::RECOVERY_CHECK_DAYS * 86_400 + 1));
    // the users service took the new root; the boxes hold the hand-over
    let st = service.lock().unwrap().state().clone();
    let ann = st.account_named("ann").unwrap();
    let i = commonty_accounts_core::signin::find(&st.signin, &ann).unwrap();
    let new_root = commonty_storage::keys::Keys::from_recovery(&replaced).unwrap().owner();
    let old_root = commonty_storage::keys::Keys::from_recovery(&recovery).unwrap().owner();
    assert_eq!(st.signin.accounts[i].root, new_root);
    assert_eq!(st.signin.accounts[i].storage, old_root, "the storage name stays");
    assert!(!commonty_accounts_core::signin::speaker_ok(&st.signin, &st.names, &ann, &old_root));
    // the old key signs in nowhere; the new one does and opens the files
    let lost = w.device("lost-paper");
    let err = lost.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery.clone()), pin: pin() }).unwrap_err();
    assert!(err.contains("replaced") || err.contains("not this account"), "{err}");
    let found = w.device("new-paper");
    found
        .sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(replaced.clone()), pin: pin() })
        .unwrap();
    assert_eq!(found.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    // the devices still in read everything, old and new
    assert_eq!(phone.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    phone.save_locked("after-key.txt", b"newer").unwrap();
    assert_eq!(phone.view("after-key.txt").unwrap().text.as_deref(), Some("newer"));
    assert!(!phone.status().account.unwrap().recovery_unfinished);

    // the replacement stopped after each of its steps, as a crash would, and
    // the app opened again: the key in force is one key at the boxes and the
    // users service, the step saved first finishes what was started, and the
    // other key is refused
    let users_root = || {
        let st = service.lock().unwrap().state().clone();
        let i = commonty_accounts_core::signin::find(&st.signin, &ann).unwrap();
        st.signin.accounts[i].root
    };
    let mut current = replaced.clone();
    let mut phone = phone;
    for at in ["saved", "sent", "handed", "worker"] {
        let shown = phone.manage(&Manage::NewRecovery { key: Zeroizing::new(current.clone()), pin: pin() }).unwrap();
        let next = shown.recovery.clone().unwrap();
        crate::account::CRASH_AT.with(|c| c.set(Some(at)));
        let r = phone.manage(&Manage::ReplaceRecovery { check: typed_groups(&shown) });
        crate::account::CRASH_AT.with(|c| c.set(None));
        assert!(r.is_err(), "{at}");
        drop(phone);
        phone = w.device("phone");
        phone.unlock(Some(PIN)).unwrap();
        // the saved step goes to the users service at the unlock: from there
        // the new key is in force for signing in, and Finish takes it to the
        // boxes wherever it stopped
        if phone.status().account.unwrap().recovery_unfinished {
            phone
                .manage(&Manage::FinishRecovery { old: Zeroizing::new(current.clone()), new: Zeroizing::new(next.clone()), pin: pin() })
                .unwrap();
        }
        let next_root = commonty_storage::keys::Keys::from_recovery(&next).unwrap().owner();
        assert_eq!(phone.test_storage_root(), next_root, "{at}: the boxes");
        assert_eq!(users_root(), next_root, "{at}: the users service");
        assert!(!phone.status().account.unwrap().recovery_unfinished, "{at}");
        let lost = w.device(&format!("lost-{at}"));
        assert!(lost.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(current.clone()), pin: pin() }).is_err(), "{at}");
        current = next;
    }
    let found = w.device("found-last");
    found.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(current.clone()), pin: pin() }).unwrap();
    assert_eq!(found.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));

    // The owner is protected; Ann loses uploads, not her export/recovery access.
    let ann_key = members.iter().find(|m| m["name"] == "ann").unwrap()["key"].as_str().unwrap().to_string();
    let david_key = members.iter().find(|m| m["name"] == "david").unwrap()["key"].as_str().unwrap().to_string();
    assert!(phone.admin(&Admin::Remove { key: david_key.clone() }).is_err());
    assert!(phone.admin(&Admin::MakeMember { key: david_key }).is_err());
    laptop.admin(&Admin::MakeMember { key: ann_key.clone() }).unwrap();
    phone.fresh_state().unwrap();
    assert!(!phone.status().account.unwrap().admin);
    laptop.admin(&Admin::Remove { key: ann_key.clone() }).unwrap();
    let members: Vec<serde_json::Value> = serde_json::from_value(laptop.admin(&Admin::Members).unwrap()).unwrap();
    let banned = members.iter().find(|m| m["name"] == "ann").unwrap();
    let deadline = banned["exportDeadline"].as_u64().unwrap();
    assert!(deadline > crate::device::now());
    phone.save_locked("forbidden.txt", b"local capture").unwrap();
    assert!(phone.view("forbidden.txt").is_err(), "banned capture stays in the local sealed inbox");
    phone.lock(Why::Asked);
    phone.unlock(Some(PIN)).unwrap();
    assert_eq!(phone.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    laptop.admin(&Admin::ExtendExport { key: ann_key, deadline: deadline + 86400 }).unwrap();
    phone.save_locked("still-forbidden.txt", b"local capture").unwrap();
    assert!(phone.view("still-forbidden.txt").is_err());
    assert!(phone.view("forbidden.txt").is_err(), "unlock did not replay banned content");
    // banned, she still signs in to take her files out (accounts.md, Bans and
    // download access): her password works, and nothing she saves goes up
    let cafe = w.device("cafe");
    cafe.sign_in(&SignIn::Password { name: "ann".into(), password: Zeroizing::new("violet-tractor-unwinds-slowly-42".into()), pin: pin() })
        .unwrap();
    assert_eq!(cafe.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    cafe.save_locked("cafe-upload.txt", b"local only").unwrap();
    assert!(cafe.view("cafe-upload.txt").is_err());
    let kiosk = w.device("kiosk");
    assert!(kiosk.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(recovery), pin: pin() }).is_err(), "the earlier revoked recovery key stays revoked");
    kiosk.sign_in(&SignIn::Recovery { name: "ann".into(), key: Zeroizing::new(current), pin: pin() }).unwrap();
    assert_eq!(kiosk.view("notes.txt").unwrap().text.as_deref(), Some("ann's notes"));
    kiosk.save_locked("recovery-upload.txt", b"local only").unwrap();
    assert!(kiosk.view("recovery-upload.txt").is_err());
}

// Photos in the app (photos.rs): files come only from the person's own pick,
// nothing answers while locked, and the hidden folder asks the device again
#[test]
fn photos_answer_only_unlocked_and_hidden_ones_ask_again() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();

    // pictures the person picked (the dialog stands aside in a test)
    let jpeg = |shade: u8| {
        let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, shade]));
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
        out
    };
    let added = laptop.photos_add(vec![("beach.jpg".into(), jpeg(60), 1_700_000_000), ("secret.jpg".into(), jpeg(200), 1_700_000_100)]).unwrap();
    let (id, secret) = (added[0]["id"].as_str().unwrap().to_string(), added[1]["id"].as_str().unwrap().to_string());
    let ask = |v: serde_json::Value| laptop.photos(&v);
    let token = ask(serde_json::json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    let pic = |size: &str, i: &str| laptop.photo_bytes(&format!("/{token}/{size}/{i}"));
    assert_eq!(ask(serde_json::json!({ "do": "summary" })).unwrap()[0]["count"], 2);
    let (bytes, kind, keep) = pic("g", &id).unwrap();
    assert!(bytes.starts_with(&[0xff, 0xd8]) && kind == "image/jpeg" && keep);
    // fitted to the viewer: asked ahead, then opened at that size
    ask(serde_json::json!({ "do": "ahead", "ids": [id], "fit": "160x100" })).unwrap();
    let (fitted, _, keep) = pic("v/160x100", &id).unwrap();
    let f = image::load_from_memory(&fitted).unwrap();
    assert!((f.width(), f.height()) == (133, 100) && keep);
    for bad in ["v/0x100", "v/160x", "v/99999x100", "v/160x100x3", "v"] { assert!(pic(bad, &id).is_err(), "{bad}"); }
    assert!(laptop.photo_bytes(&format!("/{}/g/{id}", "0".repeat(32))).is_err(), "another opening's token");
    // the window cannot name a file to read
    assert!(ask(serde_json::json!({ "do": "add", "paths": ["/etc/passwd"] })).is_err());

    // a sync holding the client (2026-12-10: it uploaded a 21 GB import
    // inside one sync and Photos stayed blank throughout): Photos opens,
    // for the first time since the unlock too, and shows from this
    // device's copies without waiting for it
    // as at a restart: locked, unlocked, Photos not opened yet
    laptop.lock(Why::Asked);
    let p = pin();
    laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
    let t = std::time::Instant::now();
    while !crate::photos::keys_kept(&laptop.dir) {
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "the unlock kept no Photos keys");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    crate::photos::close_library(&laptop);
    let ((), took, wall) = with_a_sync_out(&laptop, || {
        let o = ask(serde_json::json!({ "do": "open", "view": "timeline" })).unwrap();
        let token = o["token"].as_str().unwrap().to_string();
        assert_eq!(o["summary"][0]["count"], 2);
        assert!(laptop.photo_bytes(&format!("/{token}/g/{id}")).is_ok());
    });
    assert!(took < std::time::Duration::from_millis(100), "Photos took {took:?} behind a sync ({wall:?} by the wall clock)");
    // Movies the same (2026-12-11: an empty library stayed blank behind a
    // sync): used here once, then after an unlock it opens from this
    // device's copy, empty, without waiting for the client
    let movies = |d: &str| laptop.movies(&serde_json::json!({ "do": d }));
    assert_eq!(movies("open").unwrap()["films"], serde_json::json!([]));
    laptop.lock(Why::Asked);
    assert!(!crate::movies::keys_kept(&laptop.dir), "Movies' keys outlived the lock");
    assert!(movies("open").is_err());
    let p = pin();
    laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
    let t = std::time::Instant::now();
    while !crate::movies::keys_kept(&laptop.dir) {
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "the unlock kept no Movies keys");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    crate::movies::close_libraries(&laptop);
    let ((), took, wall) = with_a_sync_out(&laptop, || {
        let home = movies("open").unwrap();
        assert!(home["token"].is_string() && home["titles"] == serde_json::json!({}));
    });
    assert!(took < std::time::Duration::from_millis(100), "Movies took {took:?} behind a sync ({wall:?} by the wall clock)");
    let token = ask(serde_json::json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    let pic = |size: &str, i: &str| laptop.photo_bytes(&format!("/{token}/{size}/{i}"));

    // Hidden: with it closed, every action is walked and nothing of the
    // hidden photo leaks: no id, no count, no byte
    ask(serde_json::json!({ "do": "albumNew", "album": "a".repeat(32), "name": "Both" })).unwrap();
    ask(serde_json::json!({ "do": "albumAdd", "album": "a".repeat(32), "ids": [id, secret] })).unwrap();
    ask(serde_json::json!({ "do": "hide", "id": secret, "on": true })).unwrap();
    let leaks = |v: &serde_json::Value| v.to_string().contains(&secret);
    for view in ["timeline", "favourites", "trash"] {
        let s = ask(serde_json::json!({ "do": "summary", "view": view })).unwrap();
        assert!(!leaks(&s));
        for m in s.as_array().unwrap() {
            assert!(!leaks(&ask(serde_json::json!({ "do": "month", "view": view, "month": m["month"] })).unwrap()));
        }
    }
    assert_eq!(ask(serde_json::json!({ "do": "summary" })).unwrap()[0]["count"], 1);
    assert!(ask(serde_json::json!({ "do": "summary", "view": "hidden" })).unwrap().as_array().unwrap().is_empty());
    let albums = ask(serde_json::json!({ "do": "albums" })).unwrap();
    assert!(!leaks(&albums) && albums[0]["count"] == 1);
    for action in ["details", "favourite", "hide", "trash", "restore", "caption"] {
        assert!(ask(serde_json::json!({ "do": action, "id": secret, "on": false, "text": "x" })).is_err(), "{action}");
    }
    assert!(ask(serde_json::json!({ "do": "edit", "id": secret, "recipe": null })).is_err());
    assert!(ask(serde_json::json!({ "do": "albumRemove", "album": "a".repeat(32), "ids": [secret] })).is_err());
    assert!(ask(serde_json::json!({ "do": "albumAdd", "album": "a".repeat(32), "ids": [secret] })).is_err());
    for size in ["g", "g2", "s", "v/160x100"] { assert!(pic(size, &secret).is_err()); }
    // asked ahead while closed, it is never made for later
    ask(serde_json::json!({ "do": "ahead", "ids": [secret], "fit": "160x100" })).unwrap();
    // open: there, never kept by the window's cache; Empty Trash with it in
    // Trash asks for Hidden too
    assert!(laptop.photos_open_hidden(&Some(Zeroizing::new("000000".into()))).is_err());
    laptop.photos_open_hidden(&pin()).unwrap();
    let (_, _, keep) = pic("s", &secret).unwrap();
    assert!(!keep, "a hidden picture is no-store");
    let (_, _, keep) = pic("v/160x100", &secret).unwrap();
    assert!(!keep, "a hidden fitted picture is no-store");
    ask(serde_json::json!({ "do": "trash", "id": secret })).unwrap();
    laptop.lock(Why::Asked);
    assert!(ask(serde_json::json!({ "do": "summary" })).is_err());
    assert!(pic("g", &id).is_err());
    assert!(pic("v/160x100", &id).is_err());
    let p = pin();
    laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
    assert_eq!(ask(serde_json::json!({ "do": "emptyTrash" })).unwrap()["gone"], 0, "Hidden closed: the hidden photo stays");
    let fresh = ask(serde_json::json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    assert_ne!(fresh, token, "a lock changes every picture's address");
    assert!(ask(serde_json::json!({ "do": "details", "id": secret })).is_err());
    // Photos' keys kept from the unlock (never the device key) go at a lock,
    // and reads with them
    let t = std::time::Instant::now();
    while !crate::photos::keys_kept(&laptop.dir) {
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "the unlock kept no Photos keys");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    laptop.lock(Why::Asked);
    assert!(!crate::photos::keys_kept(&laptop.dir), "the keys outlived the lock");
    assert!(ask(serde_json::json!({ "do": "open", "view": "timeline" })).is_err());
    crate::photos::close_library(&laptop);
    assert!(ask(serde_json::json!({ "do": "open", "view": "timeline" })).is_err(), "nothing opens Photos while locked");
}

// An older version's library, upgraded (2026-12-11: Photos went blank on
// David's laptop): a library made before the device kept no copy (every
// pack, screen and half kept here whole), its import interrupted with its
// bundles only in this device's storage cache (no boxes took them), then
// part of that copy gone as the version that trimmed it left it. The new
// version opens, while a sync holds the client, and draws every tile at
// once, from the storage cache, with no client; it deletes nothing before
// it has opened (going back finds what was left), and after, nothing whose
// other copy is not Stored on the boxes, however small the cap
#[test]
fn photos_an_older_library_upgrades_without_waiting_or_losing_anything() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    // pictures that do not shrink, over six months
    let noisy = |seed: u32| {
        let mut s = seed.wrapping_mul(2_654_435_761) | 1;
        let img = image::RgbImage::from_fn(1600, 1200, |_, _| { s ^= s << 13; s ^= s >> 17; s ^= s << 5; image::Rgb([s as u8, (s >> 8) as u8, (s >> 16) as u8]) });
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&img).unwrap();
        out
    };
    let files: Vec<(String, Vec<u8>, i64)> = (0..8u32).map(|i| (format!("IMG_{i}.jpg"), noisy(i), 1_700_000_000 - i64::from(i) * 2_700_000)).collect();
    let added = laptop.photos_add(files).unwrap();
    let ids: Vec<String> = added.as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids.len(), 8);
    // the older version's copy: every picture kept here whole (it kept each
    // pack and screen picture it wrote or read)
    let token = laptop.photos(&serde_json::json!({ "do": "session" })).unwrap()["token"].as_str().unwrap().to_string();
    for id in &ids { laptop.photo_bytes(&format!("/{token}/s/{id}")).unwrap(); }
    // what a read keeps is written behind it
    crate::photos::library_of(&laptop).unwrap().read().unwrap().flush_kept();
    // "Space for recent things" now far below what the older version kept
    laptop.set_setting("recentMb", &serde_json::json!(1)).unwrap();
    let cache = laptop.dir.join("photos/cache");
    let names = || -> std::collections::BTreeSet<String> { std::fs::read_dir(&cache).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect() };
    let size = || -> u64 { std::fs::read_dir(&cache).unwrap().map(|e| e.unwrap().metadata().unwrap().len()).sum() };
    assert!(names().iter().filter(|n| n.starts_with("photos_s_")).count() == 8 && size() > 2 << 20, "the older version's whole copy: {:?}", names());
    // as the trimming version left it: the grid's packs gone from here
    for n in names().iter().filter(|n| n.starts_with("photos_p_")) { std::fs::remove_file(cache.join(n)).unwrap(); }
    let left = names();

    // a restart: locked, unlocked, Photos not opened yet
    crate::photos::close_library(&laptop);
    laptop.lock(Why::Asked);
    let p = pin();
    laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
    let t = std::time::Instant::now();
    while !crate::photos::keys_kept(&laptop.dir) {
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "the unlock kept no Photos keys");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    crate::photos::close_library(&laptop);
    let ask = |v: serde_json::Value| laptop.photos(&v);
    let ((), took, wall) = with_a_sync_out(&laptop, || {
        let o = ask(serde_json::json!({ "do": "open", "view": "timeline", "dpr": 2 })).unwrap();
        let token = o["token"].as_str().unwrap().to_string();
        let total: u64 = o["summary"].as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum();
        assert_eq!(total, 8);
        for id in &ids {
            for size in ["g", "g2"] {
                let (bytes, kind, _) = laptop.photo_bytes(&format!("/{token}/{size}/{id}")).unwrap();
                assert!(bytes.starts_with(&[0xff, 0xd8]) && kind == "image/jpeg", "{size} {id}");
            }
        }
    });
    assert!(took < std::time::Duration::from_millis(100), "Photos took {took:?} behind a sync ({wall:?} by the wall clock)");
    // opened: settled, yet nothing went, for nothing here is on the boxes
    let now = names();
    for n in &left { assert!(now.contains(n), "{n} was deleted, with no other copy on the boxes"); }
    // and a lock and unlock later, still all there
    laptop.lock(Why::Asked);
    let p = pin();
    laptop.unlock(p.as_ref().map(|s| s.as_str())).unwrap();
    crate::photos::close_library(&laptop);
    for _ in 0..50 { if ask(serde_json::json!({ "do": "open", "view": "timeline" })).is_ok() { break; } std::thread::sleep(std::time::Duration::from_millis(100)); }
    let now = names();
    for n in &left { assert!(now.contains(n), "{n} was deleted after a restart"); }

    // plans hold keys: a lock during a slow renew keeps none from coming
    // back after it, and nothing reads by a plan while locked
    let pack = laptop.with_client(|c| Ok(c.list().into_iter().find(|l| l.name.starts_with("photos/p/")).unwrap().name)).unwrap();
    assert!(crate::plans::read(&laptop, &pack, 0, 16).is_ok());
    assert!(crate::plans::count(&laptop.dir) > 0);
    let epoch = laptop.session().unwrap();
    let fresh = laptop.with_client(|c| Ok(c.plans(crate::plans::PREFIXES))).unwrap();
    laptop.lock(Why::Asked);
    assert_eq!(crate::plans::count(&laptop.dir), 0, "the lock took every plan");
    crate::plans::keep(&laptop, epoch, fresh);
    assert_eq!(crate::plans::count(&laptop.dir), 0, "a renew that began before the lock kept its plans");
    assert!(crate::plans::read(&laptop, &pack, 0, 16).is_err(), "read while locked");
}

// Photos' videos from end to end on a device (David 2026-12-14): a silent
// video made by ffmpeg, its file copied long after it was made, added; it
// shows under the month its own header says, and the mending pass gives
// it a grid picture of its own, made by ffmpeg in its sandbox. On Linux,
// where the checks have ffmpeg
#[cfg(target_os = "linux")]
#[test]
fn photos_videos_show_when_made_and_get_a_picture_of_their_own() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [5; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [6; 32]).with_pin("1357")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();

    let clip = w.tmp.path().join("clip.mp4");
    let made = Command::new(std::env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".into()))
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=25",
            "-an", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-metadata", "creation_time=2019-06-08T13:20:00Z"]).arg(&clip).status()
        .expect("ffmpeg, for the test's video (FFMPEG or on PATH)");
    assert!(made.success());
    // copied to a backup in September 2024
    let added = laptop.photos_add(vec![("clip.mp4".into(), std::fs::read(&clip).unwrap(), 1_727_200_800)]).unwrap();
    let id = added[0]["id"].as_str().unwrap().to_string();
    let ask = |v: serde_json::Value| laptop.photos(&v);
    let open = ask(serde_json::json!({ "do": "open" })).unwrap();
    assert_eq!(open["summary"][0]["month"], 201906, "{open}");
    assert_eq!(open["first"]["entries"][0]["tile"], false);
    laptop.photos_mend();
    let open = ask(serde_json::json!({ "do": "open" })).unwrap();
    let token = open["token"].as_str().unwrap().to_string();
    // ffmpeg only ever runs contained: where this computer cannot contain it
    // (Ubuntu 24.04's runners refuse bubblewrap its namespaces), no frame is
    // made, the marked tile stays, and the entry is not tried again here
    let contained = commonty_movies_convert::sandbox::command("ffmpeg", &["-version".to_string()]).is_ok_and(|mut c| {
        c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
    });
    if contained {
        assert_eq!(open["first"]["entries"][0]["tile"], true, "a picture of its own");
        let (bytes, kind, _) = laptop.photo_bytes(&format!("/{token}/g/{id}")).unwrap();
        assert!(bytes.starts_with(&[0xff, 0xd8]) && kind == "image/jpeg");
    } else {
        assert_eq!(open["first"]["entries"][0]["tile"], false, "no frame made outside the sandbox");
        let tried = std::fs::read_to_string(laptop.dir.join("photos").join("frames-tried")).unwrap();
        assert!(tried.lines().any(|l| l == id), "noted as tried here: {tried}");
    }
    // still a video, still playing from its own bytes
    assert_eq!(open["first"]["entries"][0]["media"], 1);
    assert!(laptop.video_bytes(&format!("/{token}/m/{id}"), 0, 64).is_ok());
}

// Movies from end to end on a device (David 2026-12-14): a small silent
// video made by ffmpeg, picked as Import picks it, added, listed on Movies'
// home, and played as the window plays it, by ranges from the `photo:`
// scheme, every byte the file's own. On Linux, where the checks have ffmpeg
#[cfg(target_os = "linux")]
#[test]
fn movies_add_a_silent_video_list_and_play_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [4; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [8; 32]).with_pin("1357")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();

    // two seconds of picture and no sound track at all
    let film = w.tmp.path().join("films").join("Quiet Test (2024).mp4");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    let made = Command::new(std::env::var("FFMPEG").unwrap_or_else(|_| "ffmpeg".into()))
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=25",
            "-an", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]).arg(&film).status()
        .expect("ffmpeg, for the test's video (FFMPEG or on PATH)");
    assert!(made.success());
    let original = std::fs::read(&film).unwrap();

    let movies = |v: serde_json::Value| laptop.movies(&v);
    let home = movies(serde_json::json!({ "do": "open" })).unwrap();
    assert_eq!(home["films"], serde_json::json!([]));
    // picked as the Import screen's "Add films" picks: one file, one film
    let picked = laptop.movies_import_picked(vec![film.clone()], false).unwrap();
    assert_eq!(picked["plan"].as_array().unwrap().len(), 1, "{picked}");
    assert_eq!((picked["plan"][0]["kind"].as_str(), picked["plan"][0]["name"].as_str(), picked["plan"][0]["year"].as_u64()), (Some("film"), Some("Quiet Test"), Some(2024)));
    laptop.movies_import_run(&serde_json::json!({ "titles": [{ "at": 0 }] })).unwrap();
    let st = laptop.movies_import_state();
    assert_eq!((st["running"].as_bool(), st["done"].as_u64(), st["errors"].as_array().map(Vec::len)), (Some(false), Some(1), Some(0)), "{st}");

    // listed on Movies' home, under its name, with its length
    let home = movies(serde_json::json!({ "do": "open" })).unwrap();
    let films = home["films"].as_array().unwrap();
    assert_eq!(films.len(), 1, "{home}");
    let title = films[0].as_str().unwrap();
    assert_eq!(home["titles"][title]["name"], "Quiet Test");
    let video = &home["film"][title];
    let id = video["id"].as_str().unwrap();
    assert_eq!(video["file"].as_str(), Some("Quiet Test (2024).mp4"));

    // played as the window asks for it: the opening range, then the rest
    let token = home["token"].as_str().unwrap();
    let path = format!("/{token}/mv/{id}");
    let head = laptop.movie_bytes(&path, 0, 4096).unwrap();
    assert_eq!((head.start, head.total), (0, original.len() as u64));
    let mut all = head.bytes.clone();
    while (all.len() as u64) < head.total {
        let more = laptop.movie_bytes(&path, all.len() as u64, 64 << 10).unwrap();
        assert_eq!(more.start, all.len() as u64);
        all.extend_from_slice(&more.bytes);
    }
    assert!(all == original, "the film played back is not the file added");
    assert!(laptop.movie_bytes(&format!("/{}/mv/{id}", "0".repeat(32)), 0, 16).is_err(), "another opening's token");
}

// Importing: the old system's Ente files with its records, with the master
// key's albums, captions and places, and a Takeout folder; a wrong key
// stops the import before anything is stored
#[test]
fn photos_import_ente_with_its_key_and_takeout() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    let ask = |v: serde_json::Value| laptop.photos(&v).unwrap();
    ask(serde_json::json!({ "do": "session" }));
    // the old system's files: a photo matched by its bytes, a video by its id
    let src = tempfile::tempdir().unwrap();
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/photos/import/tests");
    std::fs::create_dir_all(src.path().join("rescued")).unwrap();
    std::fs::write(src.path().join("rescued/DSC_1.JPG"), b"photo one").unwrap();
    std::fs::write(src.path().join("rescued/5002-clip.mp4"), b"video two").unwrap();
    laptop.photos_import_picked("folders", vec![src.path().join("rescued")]);
    laptop.photos_import_picked("records", vec![fixtures.join("ente-results.jsonl")]);
    laptop.photos_import_picked("dump", vec![fixtures.join("ente-dump.sql")]);
    let key = |k: [u8; 32]| Some(Zeroizing::new(base64::Engine::encode(&base64::engine::general_purpose::STANDARD, k)));
    assert!(laptop.photos_import_plan("ente", key([8; 32])).unwrap_err().contains("master key"));
    let found = laptop.photos_import_plan("ente", key([9; 32])).unwrap();
    laptop.photos_import_run(found);
    let st = laptop.photos_import_state();
    assert_eq!((st["running"].as_bool(), st["total"].as_u64(), st["done"].as_u64()), (Some(false), Some(2), Some(2)), "{st}");
    let albums = ask(serde_json::json!({ "do": "albums" }));
    assert_eq!((albums[0]["name"].as_str(), albums[0]["count"].as_u64()), (Some("Birthday 90"), Some(2)));
    let months = ask(serde_json::json!({ "do": "summary" }));
    let all: Vec<serde_json::Value> = months.as_array().unwrap().iter()
        .flat_map(|m| ask(serde_json::json!({ "do": "month", "month": m["month"] })).as_array().unwrap().clone()).collect();
    let details: Vec<serde_json::Value> = all.iter().map(|e| ask(serde_json::json!({ "do": "details", "id": e["id"] }))).collect();
    let photo = details.iter().find(|d| d["name"] == "IMG_0001.JPG").unwrap();
    assert_eq!((photo["taken"].as_i64(), photo["caption"].as_str(), photo["favourite"].as_bool()), (Some(1_665_117_712), Some("The long walk\twith a tab"), Some(true)));
    assert_eq!((photo["place"]["lat"].as_f64(), photo["place"]["lon"].as_f64()), (Some(10.5), Some(20.25)));
    assert!(details.iter().any(|d| d["name"] == "clip.mp4" && d["taken"] == 1_600_000_000));
    // Takeout: the sidecar's date and description, the album folder
    let t = src.path().join("Takeout");
    std::fs::create_dir_all(t.join("Trip")).unwrap();
    std::fs::write(t.join("Trip/IMG_9.PNG"), b"nine").unwrap();
    std::fs::write(t.join("Trip/IMG_9.PNG.json"), br#"{"photoTakenTime":{"timestamp":"1500000000"},"description":"a day"}"#).unwrap();
    std::fs::write(t.join("Trip/metadata.json"), br#"{"title":"Summer trip"}"#).unwrap();
    // a camera's raw file beside its JPEG: its own grid picture, from the
    // JPEG it carries, dated by its own EXIF
    let preview = commonty_photos_render::sample(640, 480, 40);
    std::fs::write(t.join("Trip/DSC_6052.NEF"), commonty_photos_core::raw::sample(&preview, 1, "2024:09:29 21:41:45")).unwrap();
    laptop.photos_import_picked("takeout", vec![t]);
    let found = laptop.photos_import_plan("takeout", None).unwrap();
    laptop.photos_import_run(found);
    let albums = ask(serde_json::json!({ "do": "albums" }));
    assert!(albums.as_array().unwrap().iter().any(|a| a["name"] == "Summer trip" && a["count"] == 2));
    let when = commonty_photos_core::exif::parse_local("2024:09:29 21:41:45").unwrap();
    let month = ask(serde_json::json!({ "do": "month", "month": 202409 }));
    let nef = month.as_array().unwrap().iter().find(|e| e["taken"] == when).expect("the raw file under its own month");
    assert_eq!((nef["media"].as_u64(), nef["tile"].as_bool()), (Some(2), Some(true)), "{nef}");
    let token = ask(serde_json::json!({ "do": "session" }))["token"].as_str().unwrap().to_string();
    let (tile, _, _) = laptop.photo_bytes(&format!("/{token}/g/{}", nef["id"].as_str().unwrap())).unwrap();
    assert!(tile.starts_with(&[0xff, 0xd8]));
    // locked: nothing to plan
    laptop.lock(Why::Asked);
    assert!(laptop.photos_import_plan("takeout", None).is_err());
}

// Backup from this computer: new photos in a watched folder go up once; a
// touched file with the same bytes is not sent again; a changed one is; a
// file still being written waits; a deleted one stays in Photos
#[test]
fn photos_backup_sends_new_files_once_and_one_way() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    let ask = |v: serde_json::Value| laptop.photos(&v).unwrap();
    ask(serde_json::json!({ "do": "session" }));
    let count = || ask(serde_json::json!({ "do": "summary" })).as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).sum::<u64>();
    let cam = tempfile::tempdir().unwrap();
    std::fs::write(cam.path().join("IMG_1.JPG"), b"one").unwrap();
    std::fs::write(cam.path().join("notes.txt"), b"not a photo").unwrap();
    laptop.photos_backup_add(vec![cam.path().to_path_buf()]).unwrap();
    let later = crate::device::now() as i64 + 3600;
    laptop.photos_backup_pass(later);
    assert_eq!(count(), 1);
    assert_eq!(laptop.photos_backup_view().unwrap()["lastSent"], 1);
    // nothing new: nothing sent; touched, same bytes: not sent again
    laptop.photos_backup_pass(later);
    let f = std::fs::File::options().write(true).open(cam.path().join("IMG_1.JPG")).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(7200)).unwrap();
    laptop.photos_backup_pass(later);
    assert_eq!(count(), 1);
    // changed, and a new one: both go up; one still being written waits
    std::fs::write(cam.path().join("IMG_1.JPG"), b"one, edited").unwrap();
    std::fs::write(cam.path().join("IMG_2.JPG"), b"two").unwrap();
    laptop.photos_backup_pass(crate::device::now() as i64 + 10);
    assert_eq!(count(), 1, "files changed a moment ago wait");
    laptop.photos_backup_pass(later);
    assert_eq!(count(), 3);
    // one way: deleting here deletes nothing there
    std::fs::remove_file(cam.path().join("IMG_2.JPG")).unwrap();
    laptop.photos_backup_pass(later);
    assert_eq!(count(), 3);
    assert_eq!(laptop.photos_backup_remove(0).unwrap()["folders"].as_array().unwrap().len(), 0);
}

