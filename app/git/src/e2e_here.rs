//! A repository kept on this device (docs/design/git.md, Kept on this device),
//! on a device whose box goes away
use crate::e2e_first::pushed_as;
use crate::git::GitExt;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::signin::{write_bound, Bound};
use commonty_app_device::testing::{again, with_slow_box, Slow, PIN};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

// what Git tells the shared piece, and nothing else of `crate::register`: that
// has every push wait for the users service, which these tests do not have
struct KeptOnly;
impl commonty_app_device::hooks::Service for KeptOnly {
    fn forget(&self, _: &Device, _: u64) {}
    fn kept_files(&self, d: &Device, id: &str) -> Result<Option<Vec<String>>, String> { commonty_app_device::hooks::Service::kept_files(&crate::Git, d, id) }
}

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn ask(d: &Device, a: Value) -> Result<Value, String> { d.git_in(None, crate::git::action(a).unwrap()) }
fn here(d: &Device, what: &str, id: &str) -> Value {
    d.here(&json!({ "do": what, "things": [{ "app": "git", "id": id, "title": id }] })).unwrap()
}
// all it has now is here; asked again only once it has looked
fn whole(d: &Device, id: &str) -> bool {
    let now = here(d, "list", "");
    if now["busy"] == true { return false; }
    d.here_soon();
    let files = crate::git_here::kept_files(d, id).unwrap().unwrap().len();
    now["things"].as_array().unwrap().iter().any(|t| t["id"] == id && t["files"] == files && t["have"] == t["bytes"])
}
fn home(tmp: &Path) -> (Device, Arc<Slow>) {
    commonty_app_device::hooks::register("git", &KeptOnly);
    let dir = tmp.join("one");
    std::fs::create_dir_all(&dir).unwrap();
    write_bound(&dir, &Bound { username: "maria".into(), account: hex::encode([7; 32]), joining: false, guest: false }).unwrap();
    let (d, slow) = with_slow_box(&dir);
    // nothing stays only because it was opened
    d.set_setting("cacheMb", &json!(0)).unwrap();
    (d, slow)
}
// the copies the pages read, cleared away, and what storage holds only for having read it
fn clear(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.join("git"));
    let cache = dir.join("commonty/cache");
    for f in std::fs::read_dir(cache).unwrap().flatten() { std::fs::remove_file(f.path()).unwrap(); }
}

#[test]
fn a_kept_repository_opens_with_no_box_once_its_copy_was_cleared_away() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, slow) = home(tmp.path());
    let dir = tmp.path().join("one");
    pushed_as(&d, &tmp.path().join("a"), "here-garden", 1, 2, 300_000);
    pushed_as(&d, &tmp.path().join("b"), "here-shed", 1, 1, 300_000);
    here(&d, "keep", "here-garden");
    until("the repository is here", || whole(&d, "here-garden"));
    slow.off(true);
    clear(&dir);
    let read = |d: &Device| ask(d, json!({ "do": "blob", "repo": "here-garden", "path": "assets/0-1.bin" })).map(|b| b["size"].clone());
    assert_eq!(read(&d).unwrap(), 300_000);
    assert!(ask(&d, json!({ "do": "blob", "repo": "here-shed", "path": "assets/0-0.bin" })).is_err(), "one not kept: the box is really away");
    d.lock(Why::Asked);
    drop(d);
    let _ = std::fs::remove_dir_all(dir.join("git"));
    let d = again(&dir);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(read(&d).unwrap(), 300_000, "after a restart");
}

#[test]
fn a_later_push_is_kept_too_and_no_other_name_is_a_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, _slow) = home(tmp.path());
    pushed_as(&d, &tmp.path().join("a"), "here-barn", 1, 1, 100_000);
    let files = |id: &str| crate::git_here::kept_files(&d, id).unwrap();
    here(&d, "keep", "here-barn");
    until("the first push", || whole(&d, "here-barn"));
    let before = files("here-barn").unwrap().len();
    d.with_client_mut(|c| c.put("git/here-barn/packs/later", b"x").map(drop).map_err(|e| e.to_string())).unwrap();
    until("what came later", || whole(&d, "here-barn") && files("here-barn").unwrap().len() == before + 1);
    for bad in ["", "..", "../photos", "here-barn/packs", "nothing", ".deleted", "~stars", "here"] { assert_eq!(files(bad), None, "{bad}"); }
}
