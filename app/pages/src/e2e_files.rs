//! Files put into a page, over a real device and two real storage clients
use crate::attach::{action, give, PageFilesExt};
use crate::tests::{open_with, sync_open, two_devices};
use crate::PagesExt;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{alone, PIN};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

fn page(d: &Device) -> String {
    d.pages(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string()
}
fn on_disk(app: &Path) -> usize { std::fs::read_dir(app.join("pages/files")).map_or(0, |f| f.count()) }
fn named(d: &Device, page: &str, f: &Value) -> Value {
    d.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "add_block", "after": null, "new": "n", "type": "file" }, { "do": "set_prop", "block": "n", "key": "name", "value": f["name"] }] })).unwrap();
    d.pages(&json!({ "do": "files", "page": page })).unwrap()["files"][0]["state"].clone()
}

// The client is out, as in a long sync: the file is taken at once all the same,
// opens from here, and is stored when the client is back
#[test]
fn a_file_is_taken_while_a_sync_has_the_client() {
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let page = page(&d);
    let (tell, out) = channel();
    let (back, done) = channel::<()>();
    let lender = d.clone();
    let lent = std::thread::spawn(move || lender.with_client_lent(|_| -> Result<(), String> { tell.send(()).unwrap(); let _ = done.recv(); Ok(()) }));
    out.recv().unwrap();
    // more than a piece, and a whole number of them
    let bytes: Vec<u8> = (0..2u32 << 20).map(|i| (i % 251) as u8).collect();
    let begun = Instant::now();
    let f = d.page_file_add(&page, "../plan: one.pdf", &mut bytes.as_slice()).unwrap();
    assert!(begun.elapsed() < Duration::from_secs(4), "it waited for the client");
    let name = f["name"].as_str().unwrap();
    assert!(name.ends_with("/plan one.pdf") && f["size"] == bytes.len(), "{f}");
    assert!(d.page_file(name).unwrap() == bytes);
    assert_eq!(named(&d, &page, &f), "here");
    back.send(()).unwrap();
    lent.join().unwrap().unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    while on_disk(&d.dir) > 0 {
        assert!(Instant::now() < until, "never stored");
        if let Some(r) = d.with_client_away(|c| give(c, &d.dir.join("pages"))) { r.unwrap(); }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut to = vec![];
    d.page_file_to(name, &mut to).unwrap();
    assert!(to == bytes && d.page_file(name).unwrap() == bytes);
}

struct Breaks(usize);
impl Read for Breaks {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.0 == 0 { return Err(std::io::Error::from(std::io::ErrorKind::StorageFull)); }
        let n = out.len().min(self.0);
        self.0 -= n;
        Ok(n)
    }
}

#[test]
fn a_file_that_cannot_be_kept_whole_is_not_there() {
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let page = page(&d);
    assert_eq!(d.page_file_add(&page, "a", &mut Breaks(3 << 20)).unwrap_err(), "this device's disk is full");
    assert_eq!(on_disk(&d.dir), 0);
    assert!(d.page_file_add(&"ab".repeat(16), "a", &mut &b"x"[..]).is_err(), "no such page");
    assert!(d.page_file("mail/drafts/1").is_err() && d.page_file(".commonty/pages-prefs").is_err(), "only a page's files");
    for a in [json!({ "do": "file_put", "page": page, "name": "a", "base64": "not base64!" }), json!({ "do": "file_show", "name": "Trip/a.png" })] {
        assert!(action(&d, &a).unwrap().is_err(), "{a}");
    }
}

// A picture, a film and a sound are shown in the page, with their type; anything
// else, and a picture too large for it, is only opened or saved
#[test]
fn a_page_shows_what_it_can() {
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let page = page(&d);
    let show = |name: &str, bytes: &[u8]| {
        let f = d.page_file_add(&page, name, &mut &*bytes).unwrap();
        action(&d, &json!({ "do": "file_show", "name": f["name"] })).unwrap().map(|r| r["mime"].as_str().unwrap().to_string())
    };
    for (name, mime) in [("a.PNG", "image/png"), ("b.mov", "video/mp4"), ("c.webm", "video/webm"), ("d.mp3", "audio/mpeg"), ("e.wav", "audio/wav")] {
        assert_eq!(show(name, b"x").unwrap(), mime);
    }
    for name in ["a.svg", "b.html", "c", "d.pdf"] { assert!(show(name, b"x").is_err(), "{name}"); }
    assert!(show("large.png", &vec![0; 21_000_000]).is_err());
    assert!(show("large.mp4", &vec![0; 21_000_000]).is_ok());
}

#[test]
fn a_dropped_file_is_taken_once() {
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    d.page_files_dropped(vec!["/a".into()]);
    assert_eq!(d.page_files_take_dropped().len(), 1);
    assert_eq!(d.page_files_take_dropped().len(), 0);
}

// What one device put in is whole on the other; a piece that is damaged here is
// not sent as the file, and stays for whoever can read it
#[test]
fn the_other_device_reads_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut a, mut b) = two_devices(tmp.path());
    let app = tmp.path().join("a");
    let mut open = Some(open_with(app.join("pages"), &mut a));
    let page = open.as_mut().unwrap().pages.handle(&json!({ "do": "add_page", "section": "private" })).unwrap()["id"].as_str().unwrap().to_string();
    let seal = commonty_storage::keys::DeviceKey::seal_public(&*a.device_key());
    let keep = |name: &str, bytes: &[u8]| {
        let path = crate::pages::file_path(&page, name).unwrap();
        crate::attach::keep(&app.join("pages"), &seal, &path, &mut &*bytes).unwrap();
        path
    };
    let (good, bad) = (keep("good", &[7; 3_000_000]), keep("bad", &[8; 3_000_000]));
    let file = app.join("pages/files").join(crate::pages::file_parts(&bad).unwrap().1);
    let whole = std::fs::read(&file).unwrap();
    std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();
    sync_open(&mut open, &app, &mut a);
    a.sync().unwrap();
    b.sync().unwrap();
    assert!(b.get(&good).unwrap() == [7; 3_000_000]);
    assert!(b.resolve(&bad).is_err() && file.exists());
    assert_eq!(on_disk(&app), 1);
}

// The folder of what is still to be sent, unreadable, is not one with nothing in it
#[test]
fn a_folder_that_cannot_be_read_is_said() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut a, _) = two_devices(tmp.path());
    let app = tmp.path().join("a/pages");
    give(&mut a, &app).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("files"), b"").unwrap();
    assert!(give(&mut a, &app).is_err());
}
