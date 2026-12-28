//! Pages kept on this device (docs/design/pages.md, On each device), on a
//! device whose box goes away
use crate::attach::PageFilesExt;
use crate::{Docs, PagesExt};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{again, until_whole, with_slow_box, Slow, PIN};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn page(d: &Device, inside: Option<&str>) -> String {
    d.pages(&json!({ "do": "add_page", "section": "private", "parent": inside })).unwrap()["id"].as_str().unwrap().to_string()
}
// a block that names `path`
fn names(d: &Device, page: &str, path: &str) {
    d.pages(&json!({ "do": "edit", "page": page, "edits": [{ "do": "add_block", "after": null, "new": "n", "type": "file" }, { "do": "set_prop", "block": "n", "key": "name", "value": path }] })).unwrap();
}
fn bytes(n: u8) -> Vec<u8> { (0..200_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8 ^ n).collect() }
fn put(d: &Device, page: &str, n: u8) -> String {
    let f = d.page_file_add(page, "a.png", &mut bytes(n).as_slice()).unwrap()["name"].as_str().unwrap().to_string();
    names(d, page, &f);
    f
}
fn here(d: &Device, what: &str, id: &str) -> Value {
    d.here(&json!({ "do": what, "things": [{ "app": "pages", "id": id, "title": "Kept" }] })).unwrap()
}
// asked again only once it has looked
fn whole(d: &Device, id: &str, files: u64) -> bool {
    let now = here(d, "list", "");
    if now["busy"] == true { return false; }
    d.here_soon();
    now["things"].as_array().unwrap().iter().any(|t| t["id"] == id && t["files"] == files && t["have"] == t["bytes"])
}
fn clear(d: &Device) {
    let cache = d.read_copy().unwrap().dir().join("cache");
    for f in std::fs::read_dir(cache).into_iter().flatten().flatten() { std::fs::remove_file(f.path()).unwrap(); }
}

fn home() -> (tempfile::TempDir, Device, Arc<Slow>) {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = with_slow_box(&tmp.path().join("d"));
    // nothing stays only because it was opened
    d.set_setting("cacheMb", &json!(0)).unwrap();
    (tmp, d, slow)
}

#[test]
fn a_kept_page_has_its_pictures_with_no_box_and_those_of_the_pages_inside() {
    let (tmp, d, slow) = home();
    let (top, other) = (page(&d, None), page(&d, None));
    let inside = page(&d, Some(&top));
    let (a, elsewhere) = (put(&d, &top, 1), put(&d, &other, 2));
    here(&d, "keep", &top);
    until_whole(&d);
    until("the page's own", || whole(&d, &top, 1));
    let b = put(&d, &inside, 3);
    until_whole(&d);
    until("the one put in later, inside", || whole(&d, &top, 2));
    slow.off(true);
    clear(&d);
    assert!(d.page_file(&a).unwrap() == bytes(1) && d.page_file(&b).unwrap() == bytes(3));
    assert!(d.page_file(&elsewhere).is_err(), "one not kept: the box is really away");
    d.lock(Why::Asked);
    drop(d);
    let d = again(&tmp.path().join("d"));
    d.unlock(Some(PIN)).unwrap();
    assert!(d.page_file(&b).unwrap() == bytes(3), "after a restart");
    let read = d.pages(&json!({ "do": "read", "page": top })).unwrap();
    assert_eq!(read["blocks"][0]["name"], a, "and the words");
}

#[test]
fn a_deleted_page_is_let_go_of_and_all_pages_are_the_rest() {
    let (_tmp, d, _slow) = home();
    let (one, two) = (page(&d, None), page(&d, None));
    let (a, b) = (put(&d, &one, 1), put(&d, &two, 2));
    until_whole(&d);
    let files = |id: &str| crate::pages_here::kept_files(&d, id).unwrap();
    until("both are stored", || files("all").is_some_and(|f| f.len() == 2 && f.contains(&a) && f.contains(&b)));
    d.pages(&json!({ "do": "delete_page", "page": one })).unwrap();
    assert_eq!(files(&one), None);
    assert_eq!(files("all"), Some(vec![b]));
    for bad in ["", "../x", "nothing", &"0".repeat(32)] { assert_eq!(files(bad), None, "{bad}"); }
}

#[test]
fn a_block_that_names_another_apps_file_keeps_nothing() {
    let (_tmp, d, _slow) = home();
    let p = page(&d, None);
    d.with_client_mut(|c| c.put_on("Trip/plan.pdf", b"x", None).map(drop).map_err(|e| e.to_string())).unwrap();
    names(&d, &p, "Trip/plan.pdf");
    assert_eq!(crate::pages_here::kept_files(&d, &p).unwrap(), Some(vec![]));
}

#[test]
fn pages_not_read_yet_let_go_of_nothing() {
    let (_tmp, d, _slow) = home();
    let p = page(&d, None);
    d.this_sitting().unwrap().memory(|o: &mut Docs| o.0.as_mut().unwrap().pages.read_own_first(None)).unwrap();
    assert!(crate::pages_here::kept_files(&d, &p).is_err());
    assert!(crate::pages_here::kept_files(&d, "all").is_err());
}
