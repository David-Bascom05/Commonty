//! Passwords kept on this device (docs/design/passwords.md, Kept on this
//! device). Passwords says which stored files are its, the device brings and
//! keeps them (docs/design/storage.md, Kept on this device).
use crate::passwords::FOLDER;
use commonty_app_device::device::Device;

/// `all`: every entry and every file attached to one. None while Passwords is
/// off here: what was kept goes, and comes again once it is on
pub(crate) fn kept_files(device: &Device, id: &str) -> Result<Option<Vec<String>>, String> {
    if id != "all" || !device.settings().passwords { return Ok(None); }
    // by its path: what two devices saved of one entry is listed under two names
    Ok(Some(device.read_copy()?.list().into_iter().filter(|l| l.path.starts_with(FOLDER)).map(|l| l.name).collect()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::passwords::DeviceStore;
    use commonty_app_core::lock::Why;
    use commonty_app_device::testing::{again, until_whole, with_slow_box, PIN};
    use commonty_passwords::vault::Store;
    use serde_json::{json, Value};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    // what Passwords tells the shared piece, and nothing else of
    // `crate::register`: its server is one for the process, and a lock here
    // would shut the one another test has open
    struct KeptOnly;
    impl commonty_app_device::hooks::Service for KeptOnly {
        fn forget(&self, _: &Device, _: u64) {}
        fn kept_files(&self, d: &Device, id: &str) -> Result<Option<Vec<String>>, String> { kept_files(d, id) }
    }

    struct One(Device);
    impl crate::passwords::Shell for One {
        fn device(&self, f: &mut dyn FnMut(&Device)) { f(&self.0) }
        fn tell(&self, _: &str) {}
        fn show(&self) {}
    }
    fn store(d: &Device) -> DeviceStore { DeviceStore::new(Arc::new(One(d.clone()))) }
    fn until(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        while !f() {
            assert!(Instant::now() < end, "never: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn here(d: &Device, what: &str) -> Value {
        d.here(&json!({ "do": what, "things": [{ "app": "passwords", "id": "all", "title": "Passwords" }] })).unwrap()
    }
    // asked again only once it has looked
    fn looked(d: &Device, is: impl Fn(&Value) -> bool) -> bool {
        let now = here(d, "list");
        if now["busy"] == true { return false; }
        d.here_soon();
        is(&now["things"][0])
    }
    fn whole(d: &Device, files: u64) -> bool { looked(d, |t| t["files"] == files && t["have"] == t["bytes"]) }
    fn deed(n: u8) -> Vec<u8> { (0..3_000_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8 ^ n).collect() }
    const A: &str = "files/item/a";
    const B: &str = "files/item/b";

    #[test]
    fn kept_passwords_have_their_files_with_no_box_and_off_lets_go() {
        commonty_app_device::hooks::register("passwords", &KeptOnly);
        let tmp = tempfile::tempdir().unwrap();
        let (d, slow) = with_slow_box(&tmp.path().join("d"));
        // nothing stays only because it was opened
        d.set_setting("cacheMb", &json!(0)).unwrap();
        d.change_settings(|s| s.passwords = true).unwrap();
        let s = store(&d);
        s.put("items/one", b"{}").unwrap();
        s.put(A, &deed(1)).unwrap();
        // the person's own file is none of it
        d.with_client_mut(|c| c.put_on("Trip/plan.pdf", b"x", None).map(drop).map_err(|e| e.to_string())).unwrap();
        until_whole(&d);
        here(&d, "keep");
        until("both", || whole(&d, 2));
        s.put(B, &deed(2)).unwrap();
        until_whole(&d);
        until("the one attached later", || whole(&d, 3));
        slow.off(true);
        for folder in ["cache", "keep"] {
            let folder = d.read_copy().unwrap().dir().join(folder);
            for f in std::fs::read_dir(folder).into_iter().flatten().flatten() { std::fs::remove_file(f.path()).unwrap(); }
        }
        d.lock(Why::Asked);
        assert!(s.get(A).is_err(), "locked");
        drop((s, d));
        let d = again(&tmp.path().join("d"));
        d.unlock(Some(PIN)).unwrap();
        let s = store(&d);
        assert_eq!(s.get("items/one").unwrap(), b"{}");
        assert!(s.get(A).unwrap() == deed(1) && s.get(B).unwrap() == deed(2));
        // turned off here: let go of
        d.change_settings(|s| s.passwords = false).unwrap();
        d.here_soon();
        until("off", || looked(&d, |t| t["gone"] == true));
        d.with_client_mut(|c| { for _ in 0..50 { c.reclaim_cache(); } Ok(()) }).unwrap();
        assert!(s.get(A).is_err(), "still here once off");
    }

    #[test]
    fn only_all_of_it_is_kept() {
        commonty_app_device::hooks::register("passwords", &KeptOnly);
        let tmp = tempfile::tempdir().unwrap();
        let (d, _slow) = with_slow_box(&tmp.path().join("d"));
        d.change_settings(|s| s.passwords = true).unwrap();
        for bad in ["", "item", "../all"] { assert_eq!(kept_files(&d, bad).unwrap(), None, "{bad}"); }
        assert_eq!(kept_files(&d, "all").unwrap(), Some(vec![]));
    }
}
