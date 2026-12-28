//! Signing in from end to end, headless (testing.rs): the first invite, signing up with a held name, joining by code with the approval on a device already in, a security key, a password and the recovery key, and a revoke cutting a device off at the users service and at the boxes
#![allow(unused_imports)]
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
use crate::testing::*;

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
    let k = commonty_accounts::users::hex32(&tablet_key).unwrap();
    phone.fresh_state().unwrap();
    assert!(phone.net.own().has(&k), "one of ann's own devices until then");
    let asked = phone.manage(&Manage::Revoke { key: tablet_key.clone(), pin: pin() }).unwrap();
    // from another approved device it waits a day at the users service, shown
    // on every device; the recovery key decides it at once
    assert!(!asked.done && asked.pending.is_some(), "{asked:?}");
    let st = service.lock().unwrap().state().clone();
    let ann_i = commonty_accounts_core::signin::find(&st.signin, &st.account_named("ann").unwrap()).unwrap();
    assert!(commonty_accounts_core::signin::listed(&st.signin.accounts[ann_i].ways, &k), "still listed while it waits");
    // no app of the phone's serves it or asks it anything, before and after the log is read again
    for _ in 0..2 {
        assert!(!phone.net.own().has(&k) && phone.net.own_dial(&k).is_none(), "neither served nor asked");
        assert!(!phone.net.own().hex().contains(&tablet_key));
        phone.fresh_state().unwrap();
    }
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

// A brand-new member, with real waits: the box read the accounts log just
// before the sign-up (its worst moment), and the first file is still on a
// second device within half a minute of signing up, with nobody doing anything
#[test]
fn a_new_members_first_file_is_on_a_second_device_within_half_a_minute() {
    use commonty_storage::boxes::DirStore;
    use commonty_storage_net::removed::{RootGate, UsersLog, LOG_EVERY};
    use commonty_storage_net::server::PieceServer;
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");

    // a box of the fleet's: it serves who the accounts log names
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let key = ed25519_dalek::SigningKey::from_bytes(&[11; 32]);
    let gate = Arc::new(RootGate::new(Box::new(UsersLog::new(&url, owner, vec![admin_public.clone()])), LOG_EVERY));
    let disk = Arc::new(DirStore::create(&tmp.path().join("box")).unwrap());
    let server = Arc::new(PieceServer::new(disk, key.clone(), &[], &[], &[], 1 << 30).with_roots(gate.clone()));
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    rt.spawn(commonty_storage_net::service::direct(listener, server, key.clone()));
    let public = key.verifying_key().to_bytes();
    let spec = commonty_storage_net::remote::spec(&public, &[commonty_storage_net::remote::Route::Direct(at)]);
    let boxes = vec![BoxRec { place: commonty_storage_net::config::place_id(&public), path: spec, region: "r".into(), home: "h".into(), name: "box".into() }];
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));

    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes,
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = Arc::new(w.device("laptop"));
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    // the box's copy of the log: read now, without the account
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    gate.refresh(now());
    let began = std::time::Instant::now();
    let recovery = laptop.test_sign_up(pin()).unwrap().recovery.unwrap();
    let signed_up = began.elapsed();
    let sending = laptop.clone();
    std::thread::spawn(move || sending.upload_loop());
    laptop.save_file("first.txt", b"the first file").unwrap();
    while laptop.send_now(std::time::Duration::from_secs(1)).is_err() {
        assert!(began.elapsed() < std::time::Duration::from_secs(30), "not stored: {:?}", laptop.status().uploads);
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    let stored = began.elapsed();
    let phone = w.device("phone");
    phone.sign_in(&SignIn::Recovery { name: "david".into(), key: Zeroizing::new(recovery), pin: pin() }).unwrap();
    assert_eq!(phone.view("first.txt").unwrap().text.as_deref(), Some("the first file"));
    let readable = began.elapsed();
    eprintln!("sign-up {signed_up:?}, stored {stored:?}, readable on the second device {readable:?}");
    assert!(readable < std::time::Duration::from_secs(30), "{readable:?}");
    phone.lock(Why::Asked);
    laptop.lock(Why::Asked);
    rt.shutdown_background();
}

#[test]
fn the_s3_address_answers_only_while_unlocked() {
    use crate::buckets::{act, serve as start, Action};
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World {
        url: url.clone(),
        owner,
        admins: vec![admin_public],
        boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")),
        tmp,
    };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let device = Arc::new(w.device("laptop"));
    device.sign_in(&SignIn::Hold { invite, name: "ann".into() }).unwrap();
    device.test_sign_up(pin()).unwrap();

    // keys kept in the buckets' file, as before they had their own
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let grant = serde_json::json!({ "name": "nightly", "reach": [{ "service": "bucket", "thing": vec![7; 32], "parts": ["*"] }],
        "actions": ["bucket.read"], "level": "all", "no_asking": false, "made": now, "ends": now + 86_400, "from": [], "max_bytes": 0 });
    let old = old_bucket_state(serde_json::from_value(grant).unwrap(), now);
    crate::buckets::save_sealed(&device, &crate::buckets::state_name(&device, "buckets").unwrap(), &old).unwrap();

    let view = act(&device, 0, Action::List {}).unwrap();
    assert_eq!(view["keys"][0]["name"], "nightly", "{view}");
    let at: std::net::SocketAddr = view["address"].as_str().unwrap().strip_prefix("http://").unwrap().parse().unwrap();
    std::net::TcpStream::connect(at).unwrap();

    // what else is served this sitting is stopped with it: git over HTTP
    // (app/git keys.rs) is dropped from the device
    struct Dropped(Arc<std::sync::atomic::AtomicBool>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
    *device.git_address() = Some((at, Box::new(Dropped(gone.clone()))));
    device.lock(Why::Asked);
    // the listener is closed as its runtime goes, which is not waited for
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::net::TcpStream::connect(at).is_ok() {
        assert!(std::time::Instant::now() < until, "still listening after a lock");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(act(&device, 0, Action::List {}).is_err());
    assert!(start(&device, 0).is_err());
    assert!(device.s3.lock().unwrap().is_none());
    assert!(device.keys.lock().unwrap().is_none());
    assert!(gone.load(std::sync::atomic::Ordering::SeqCst) && device.git_address().is_none());
}

// the buckets' state as it was when it held the keys too
fn old_bucket_state(grant: commonty_accounts_limited::rules::Grant, now: u64) -> Vec<u8> {
    use commonty_accounts_limited::store::{Keep, Store};
    #[derive(Clone, Default)]
    struct Memory(Arc<std::sync::Mutex<Vec<u8>>>);
    impl Keep for Memory {
        fn load(&self) -> Result<Option<Vec<u8>>, String> {
            Ok(None)
        }
        fn save(&self, state: &[u8]) -> Result<(), String> {
            *self.0.lock().unwrap() = state.to_vec();
            Ok(())
        }
    }
    let kept = Memory::default();
    Store::open(Box::new(kept.clone())).unwrap().make(grant, now).unwrap();
    let mut state: serde_json::Value = serde_json::from_slice(&kept.0.lock().unwrap()).unwrap();
    state["buckets"] = serde_json::json!({});
    state.to_string().into_bytes()
}
