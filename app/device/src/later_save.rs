//! A file saved through the client, by whatever call, is on top of what
//! was kept for it earlier: in the inbox, or by `Device::saves`
use crate::device::tests::unlocked_device;
use crate::device::Device;
use commonty_app_core::lock::Why;
use commonty_storage::client::Client;
use std::sync::{mpsc, Arc};

const PIN: Option<&str> = Some("654321");
type Save = fn(&Device, &str) -> Result<(), String>;

fn into(c: &mut Client, name: &str) -> Result<(), String> {
    c.put(name, b"newer").map_err(|e| e.to_string())?;
    c.save().map_err(|e| e.to_string())
}
const SAVES: [(&str, Save); 4] = [
    ("save_file", |d, n| d.save_file(n, b"newer")),
    ("lent", |d, n| d.with_client_lent(|c| into(c, n))),
    ("mut", |d, n| d.with_client_mut(|c| into(c, n))),
    ("away", |d, n| d.with_client_away(|c| into(c, n)).unwrap()),
];
fn newest(d: &Device, name: &str) -> String {
    String::from_utf8(d.get_file(name).unwrap()).unwrap()
}

#[test]
fn a_save_after_an_unlock_is_over_one_made_while_locked() {
    for (call, save) in SAVES {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        d.after_unlock();
        d.lock(Why::Asked);
        d.save_locked("notes/a.txt", b"older").unwrap();
        d.unlock_now(PIN, &|_| Ok(())).unwrap();
        save(&d, "notes/a.txt").unwrap();
        d.after_unlock();
        assert_eq!(newest(&d, "notes/a.txt"), "newer", "{call}");
        d.lock(Why::Asked);
    }
}

#[test]
fn a_save_after_an_unlock_is_over_one_made_while_the_client_was_out() {
    for (call, save) in SAVES {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        d.after_unlock();
        let (taken, is) = mpsc::channel();
        let (end, ends) = mpsc::channel::<()>();
        let e = d.clone();
        let out = std::thread::spawn(move || { e.with_client_away(|_| { taken.send(()).unwrap(); let _ = ends.recv(); }); });
        is.recv().unwrap();
        d.save_file("photos/settings", b"older").unwrap();
        d.lock(Why::Asked);
        end.send(()).unwrap();
        out.join().unwrap();
        d.unlock_now(PIN, &|_| Ok(())).unwrap();
        save(&d, "photos/settings").unwrap();
        d.after_unlock();
        assert_eq!(newest(&d, "photos/settings"), "newer", "{call}");
        d.lock(Why::Asked);
    }
}

#[test]
fn a_lent_call_that_saves_a_file_is_over_what_was_saved_while_it_had_the_client() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked_device(tmp.path());
    d.after_unlock();
    let e: Arc<Device> = d.clone();
    d.with_client_lent(|c| { e.save_file("photos/settings", b"older")?; into(c, "photos/settings") }).unwrap();
    assert_eq!(newest(&d, "photos/settings"), "newer");
    // and the other way round
    d.with_client_lent(|c| { into(c, "photos/settings")?; e.save_file("photos/settings", b"last") }).unwrap();
    assert_eq!(newest(&d, "photos/settings"), "last");
}

#[test]
fn a_save_is_over_an_app_s_own_that_waits() {
    for (call, save) in SAVES {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        d.after_unlock();
        crate::saves::folder(&d.storage_dir()).save("mail", "mail/x", b"older", None).unwrap();
        save(&d, "mail/x").unwrap();
        d.with_client_mut(|c| Ok(crate::saves::folder(&d.storage_dir()).give(c, true))).unwrap();
        assert_eq!(newest(&d, "mail/x"), "newer", "{call}");
        let heads = d.with_client(|c| Ok(c.heads_of("mail/x").len())).unwrap();
        assert_eq!(heads, 1, "{call}: no copy beside it");
        d.lock(Why::Asked);
    }
}

// saved by the app while a call has the client, which then saves the file too
#[test]
fn a_call_that_has_the_client_is_over_what_an_app_saved_meanwhile() {
    for lent in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let d = unlocked_device(tmp.path());
        d.after_unlock();
        let saves = crate::saves::folder(&d.storage_dir());
        let work = |c: &mut Client| {
            saves.save("mail", "mail/x", b"older", None).unwrap();
            c.delete("mail/x").unwrap();
            // a reader finds the text's end as soon as it no longer waits here
            assert!(d.read_copy().unwrap().versions_of("mail/x").iter().any(|v| !v.deleted));
            into(c, "mail/x")
        };
        if lent { d.with_client_lent(work).unwrap() } else { d.with_client_away(work).unwrap().unwrap() }
        d.with_client_mut(|c| Ok(saves.give(c, true))).unwrap();
        assert_eq!(newest(&d, "mail/x"), "newer");
        d.lock(Why::Asked);
    }
}

// what the client asks its device's saves by does not keep the device
#[test]
fn a_device_let_go_unlocked_lets_its_folder_go() {
    let tmp = tempfile::tempdir().unwrap();
    let d = unlocked_device(tmp.path());
    let weak = Arc::downgrade(&d.0);
    drop(d);
    assert!(weak.upgrade().is_none());
}
