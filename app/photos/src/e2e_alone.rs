//! What tests need of the library's records: a library in a folder of its own,
//! with no device; and a device's records, reached past Photos
use commonty_app_device::device::Device;
use commonty_records_store::app::{Kept, Table};
use crate::prelude::*;
use commonty_photos_store::facts::Facts;
use commonty_photos_store::Photos;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// its records are open once, as a device has them, whoever opens the library
thread_local! { static OPEN: RefCell<HashMap<PathBuf, Facts>> = RefCell::default(); }

pub fn library(dir: &Path) -> Photos { beside(dir, dir) }

/// Another device's, all of `of`'s records heard
pub fn beside(dir: &Path, of: &Path) -> Photos {
    let facts = OPEN.with_borrow_mut(|o| o.entry(of.into()).or_insert_with(|| Facts::alone(&of.join("records")).unwrap()).clone());
    Photos::open(dir, [1; 32], [2; 32], facts).unwrap()
}

/// The disk is full for the device's records until this is dropped: its
/// journal, open as it is, is the device that has no room
#[cfg(target_os = "linux")]
pub struct Full { journal: i32, kept: i32 }
#[cfg(target_os = "linux")]
unsafe extern "C" { fn dup(fd: i32) -> i32; fn dup2(from: i32, to: i32) -> i32; fn close(fd: i32) -> i32; }
#[cfg(target_os = "linux")]
impl Full {
    pub fn of(d: &Device) -> Full {
        use std::os::fd::IntoRawFd;
        let under = d.storage_dir().join("records").canonicalize().unwrap();
        // the one written to: it is open to be read, too
        let written = |f: &std::fs::DirEntry| std::fs::symlink_metadata(f.path()).is_ok_and(|m| std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o200 != 0);
        let journal = std::fs::read_dir("/proc/self/fd").unwrap().filter_map(|f| f.ok()).filter(written).find(|f| std::fs::read_link(f.path()).is_ok_and(|to| to.starts_with(&under) && to.file_name().is_some_and(|n| n.to_string_lossy().starts_with("journal"))));
        let journal = journal.expect("the journal is open").file_name().to_str().unwrap().parse().unwrap();
        let full = std::fs::File::options().write(true).open("/dev/full").unwrap().into_raw_fd();
        // SAFETY: both are open, and nobody else closes the one kept
        unsafe { let kept = dup(journal); assert!(kept >= 0 && dup2(full, journal) == journal); close(full); Full { journal, kept } }
    }
}
#[cfg(target_os = "linux")]
impl Drop for Full { fn drop(&mut self) { unsafe { dup2(self.kept, self.journal); close(self.kept); } } }

/// What the records hold of a photo's edits, written over where `new` says so
pub fn edits(d: &Device, id: &str, new: Option<&str>) -> Vec<String> {
    let (table, field) = (Table::new("photos.entries", 1), Kept::new("edits"));
    let id = hex::decode(&id[..32]).unwrap().try_into().unwrap();
    let was = d.records("photos").unwrap().edit(&table, |e| { let was = e.kept(id, field); if let Some(new) = new { e.put(id, field, new); } was }).unwrap();
    crate::photos::read_again(d);
    was
}

/// Every photo in the timeline
pub fn ids(d: &Device) -> Vec<String> {
    let ask = |v: serde_json::Value| d.photos(&v).unwrap();
    let months = ask(serde_json::json!({ "do": "summary" }));
    months.as_array().unwrap().iter().flat_map(|m| ask(serde_json::json!({ "do": "month", "month": m["month"] })).as_array().unwrap().clone()).map(|e| e["id"].as_str().unwrap().to_string()).collect()
}
/// All of them deleted for good, as a person does it
pub fn delete_all(d: &Device) {
    let all = ids(d);
    for id in &all { d.photos(&serde_json::json!({ "do": "trash", "id": id })).unwrap(); }
    assert_eq!(d.photos(&serde_json::json!({ "do": "emptyTrash" })).unwrap()["gone"], all.len());
}
