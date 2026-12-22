//! How this box is at the services it serves (docs/design/uptime.md): its own
//! check of the store with a piece that is nobody's, the requests it answers
//! counted in memory, and which other boxes it reached the way a device
//! would, up to where a login is needed. Kept in a small file for the box's
//! signed report; no names of owners or files, and no counts

use commonty_status::{files, movies, network, photos, Book, Error, ErrorOf, Kinds};
use commonty_storage::boxes::PieceStore;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;

/// less free room than this and no upload fits
pub const FULL_BELOW: u64 = 1 << 30;
/// a file older than this says nothing
pub const STALE_AFTER: u64 = 30 * 60;
/// the piece the check writes, reads back and removes
const PIECE: &str = "status-check";

#[derive(Default)]
struct Books {
    files: Book<files::Svc>,
    photos: Book<photos::Svc>,
    movies: Book<movies::Svc>,
    network: Book<network::Svc>,
}

#[derive(Default)]
pub struct Serving(Mutex<Books>);

/// What the store's check found
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Store {
    pub failed: bool,
    pub full: bool,
}

/// A piece written, read back and removed, and whether there is room for more.
/// A failing check is run once more before it is said
pub fn check(store: &dyn PieceStore, stamp: u64) -> Store {
    let once = || {
        let body = stamp.to_le_bytes();
        store.put(PIECE, &body)?;
        let same = store.get(PIECE)? == body;
        store.delete(PIECE)?;
        std::io::Result::Ok(same)
    };
    let failed = !matches!(once(), Ok(true)) && !matches!(once(), Ok(true));
    let full = matches!(store.space(), Ok((free, total)) if total > 0 && free < FULL_BELOW);
    Store { failed, full }
}

fn said<K: Kinds>(book: &mut Book<K>, found: &[ErrorOf<K>], now: u64) -> Value
where
    K::Op: serde::Serialize,
    K::Own: serde::Serialize,
{
    let beat = book.beat(found, now);
    let errors: Vec<_> = beat.errors.iter().map(|h| &h.error).collect();
    json!({ "service": K::SERVICE, "errors": errors })
}

impl Serving {
    /// One piece read (`put` false) or written for a member. `failed` is a
    /// fault of this box's: a refusal is not one. The pieces are sealed, so
    /// a read counts for every service that reads them
    pub fn note(&self, put: bool, failed: bool, now: u64) {
        let mut b = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if put {
            b.files.note(files::Op::Upload, failed, false, now);
            b.photos.note(photos::Op::Upload, failed, false, now);
        } else {
            b.files.note(files::Op::Download, failed, false, now);
            b.photos.note(photos::Op::View, failed, false, now);
            b.movies.note(movies::Op::Download, failed, false, now);
        }
    }

    /// The `serving` entry of the box's report. `reached`: each other box
    /// tried, and whether it answered
    pub fn report(&self, store: Store, reached: &[(String, bool)], now: u64) -> Value {
        let mut b = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut f = Vec::new();
        let mut p = Vec::new();
        let mut m = Vec::new();
        if store.failed {
            f.push(Error::Own(files::Own::CheckPieceFailed));
            p.push(Error::Own(photos::Own::CheckPieceFailed));
            m.push(Error::Own(movies::Own::CheckPieceFailed));
        }
        if store.full {
            f.push(Error::Own(files::Own::StorageFull));
            p.push(Error::Own(photos::Own::StorageFull));
        }
        json!({
            "at": now,
            "serving": [
                said(&mut b.files, &f, now),
                said(&mut b.photos, &p, now),
                said(&mut b.movies, &m, now),
                said(&mut b.network, &[], now),
            ],
            "reached": reached,
        })
    }
}

/// Written whole: a reader never sees half
pub fn save(path: &Path, report: &Value) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, report.to_string())?;
    std::fs::rename(&tmp, path)
}

/// The kept report if it is fresh, without its time; else nothing
pub fn read(path: &Path, now: u64) -> Option<Value> {
    let mut v: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let at = v.as_object_mut()?.remove("at")?.as_u64()?;
    (now.saturating_sub(at) <= STALE_AFTER).then_some(v)
}
