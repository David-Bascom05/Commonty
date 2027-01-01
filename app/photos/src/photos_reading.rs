//! Reading the library once in a sitting, whoever asks first: the window, a
//! sync, or a link whose maker never opened Photos here.
use crate::photos::{library_of, Store};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_photos_store::Shared;
use std::sync::{Arc, Mutex};

/// Whether the library was read in this sitting, and no reading failed since;
/// and the turn of who reads: a second one waits for what the first reads.
#[derive(Default)]
struct Read {
    done: bool,
    turn: Arc<Mutex<()>>,
}
impl OfSitting for Read {
    const APP: &'static str = "photos";
}
fn turn(device: &Device) -> Result<Arc<Mutex<()>>, String> {
    device.this_sitting().and_then(|s| s.memory(|r: &mut Read| r.turn.clone())).ok_or("locked".into())
}
pub(crate) fn read_now(device: &Device) -> Result<(), String> {
    let turn = turn(device)?;
    let _one = turn.lock().unwrap_or_else(|e| e.into_inner());
    read_whole(device)
}
fn read_whole(device: &Device) -> Result<(), String> {
    let s = device.this_sitting().ok_or("locked")?;
    let done = library_of(device).and_then(|lib| lib.refresh(&Store(device)).map(|_| ()));
    s.memory(|r: &mut Read| r.done = done.is_ok());
    done
}

/// The library with what other devices wrote in it, also where the person
/// never opened Photos: what a link shows (photos_links.rs). Later changes
/// are read as each sync brings them (`synced`).
pub(crate) fn library_now(device: &Device) -> Result<Arc<Shared>, String> {
    let turn = turn(device)?;
    let _one = turn.lock().unwrap_or_else(|e| e.into_inner());
    if !device.this_sitting().and_then(|s| s.memory(|r: &mut Read| r.done)).ok_or("locked")? {
        read_whole(device)?;
    }
    library_of(device)
}
