//! How many files are on this device alone, read with no key (unsent.rs):
//! what Forgot PIN says it leaves behind.
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use commonty_storage::unsent::files_alone;
use std::path::Path;
use std::sync::Arc;

fn attach(c: &mut Client, stores: &[Arc<MemStore>]) {
    for (i, s) in stores.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), s.clone());
    }
    c.upload_elsewhere = true;
}

fn upload(c: &mut Client) {
    c.seal_open().unwrap();
    while let Some(up) = c.take_upload() {
        let p = up.prepare().unwrap();
        assert!(c.start_upload(&p).unwrap());
        p.send().unwrap();
        c.finish_upload(p).unwrap();
    }
}

fn tell(c: &mut Client) {
    let n = c.writes().now().count;
    assert!(c.send_catalog(n).unwrap());
}

fn reopened(c: Client, dir: &Path, stores: &[Arc<MemStore>]) -> Client {
    drop(c);
    let mut c = Client::open(dir).unwrap();
    attach(&mut c, stores);
    c
}

#[test]
fn only_what_no_box_has_or_nobody_was_told_of_is_counted() {
    for restart in [false, true] {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = tmp.path().join("device");
        let stores: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
        let (mut c, _) = Client::init(&dir, "device").unwrap();
        attach(&mut c, &stores);
        c.sync().unwrap();
        upload(&mut c);
        tell(&mut c);
        let next = |c: Client| if restart { reopened(c, &dir, &stores) } else { c };
        let mut c = next(c);
        assert_eq!(files_alone(&dir), Some([0, 0]));

        c.put("a", &[1; 5000]).unwrap();
        c.put("b", &[2; 5000]).unwrap();
        c.put("b", &[3; 5000]).unwrap();
        c.put(".hidden", b"a file too").unwrap();
        c.put(".commonty/passwords/1", b"an app's own").unwrap();
        c.put(".commonty/pages/1", b"an app's own").unwrap();
        c.save().unwrap();
        assert_eq!(files_alone(&dir), Some([3, 2]), "a name counts once");
        c.delete(".hidden").unwrap();
        // one whose text is kept beside the catalog comes along
        let kept = c.put(".commonty/pages/2", b"kept beside").unwrap();
        c.carried(".commonty/pages/2", kept);
        assert_eq!(files_alone(&dir), Some([2, 2]));
        assert!(!c.told_of(".commonty/pages/2", kept));
        let mut c = next(c);
        c.set_carried([kept].into());
        c.delete("a").unwrap();
        c.delete(".commonty/pages/1").unwrap();
        assert_eq!(files_alone(&dir), Some([1, 1]), "a deleted one is no loss");

        // told ahead of its upload it is still here alone
        tell(&mut c);
        assert_eq!(files_alone(&dir), Some([1, 1]));
        // uploaded, and one more saved since: that one
        let mut c = next(c);
        upload(&mut c);
        c.put("later", &[4; 5000]).unwrap();
        c.save().unwrap();
        tell(&mut c);
        assert_eq!(files_alone(&dir), Some([1, 0]));
        assert!(c.told_of(".commonty/pages/2", kept));
        let mut c = next(c);
        upload(&mut c);
        tell(&mut c);
        assert_eq!(files_alone(&dir), Some([0, 0]));
        drop(c);
    }
}

// what an app from before wrote says only that there is something
#[test]
fn an_earlier_apps_note_is_not_known_until_all_is_sent() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = tmp.path().join("device");
    let stores: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    let (mut c, _) = Client::init(&dir, "device").unwrap();
    attach(&mut c, &stores);
    c.sync().unwrap();
    c.put("a", &[1; 5000]).unwrap();
    c.save().unwrap();
    std::fs::write(dir.join("unsent"), b"1").unwrap();
    let mut c = reopened(c, &dir, &stores);
    c.put("b", &[2; 5000]).unwrap();
    assert_eq!(files_alone(&dir), None);
    upload(&mut c);
    tell(&mut c);
    assert_eq!(files_alone(&dir), Some([0, 0]));
}

// a sync tells the boxes too
#[test]
fn after_a_sync_nothing_is_here_alone() {
    let tmp = tempfile::TempDir::new().unwrap();
    let dir = tmp.path().join("device");
    let stores: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    let (mut c, _) = Client::init(&dir, "device").unwrap();
    attach(&mut c, &stores);
    c.upload_elsewhere = false;
    let v = c.put("a", &[1; 5000]).unwrap();
    c.save().unwrap();
    assert_eq!((files_alone(&dir), c.told_of("a", v)), (Some([1, 0]), false));
    c.sync().unwrap();
    assert_eq!((files_alone(&dir), c.told_of("a", v)), (Some([0; 2]), true));
}
